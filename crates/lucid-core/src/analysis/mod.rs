//! 音楽特徴量の抽出。曲全体を先に解析するので、リアルタイム解析ではできない
//! 「サビの手前で溜める」「転調の瞬間に世界を塗り替える」といった先読み演出が可能になる。

pub mod harmony;
pub mod hpss;
#[cfg(feature = "ml")]
pub mod ml_beats;
pub mod onset;
pub mod stft;
pub mod structure;
pub mod tempo;
pub mod util;

use crate::decode::DecodedAudio;
use crate::score::{Beat, Envelope, MusicFeatures, MusicSummary, Onset};
use std::collections::HashSet;
use util::{mean, mean_range, moving_average, normalize_max, percentile, robust_normalize};

/// 解析時のサンプルレート。曲の特徴量には 11kHz 以上の成分はほぼ不要なので、
/// 半分程度に落として計算量を減らす。
const TARGET_SR: f32 = 22050.0;
const N_FFT: usize = 2048;
const HOP: usize = 256;

pub fn analyze(audio: &DecodedAudio, progress: impl FnMut(&'static str)) -> MusicFeatures {
    analyze_with(audio, cfg!(feature = "ml"), progress)
}

/// `use_ml` が真なら拍・小節頭を学習済みモデル (Beat This!) で推定する。偽なら従来の DSP 推定。
/// 比較用 (`examples/beat_eval.rs`) に公開している。
pub fn analyze_with(audio: &DecodedAudio, use_ml: bool, mut progress: impl FnMut(&'static str)) -> MusicFeatures {
    progress("前処理");
    let (x, sr) = downsample(&audio.mono(), audio.sample_rate as f32);
    let duration = audio.duration();

    progress("スペクトル解析");
    let spec = stft::stft(&x, sr, N_FFT, HOP);
    let fr = spec.frame_rate();
    let ft = onset::frame_features(&spec);
    let ftime = |f: usize| f as f64 / fr as f64;

    progress("音源分離 (HPSS) ・音色解析");
    let deep = hpss::analyze_deep(&spec);

    // 音量・帯域はデシベルにしてから正規化すると、聴感に近い動きになる
    let db = |v: &[f32]| -> Vec<f32> { v.iter().map(|x| 20.0 * (x + 1e-6).log10()).collect() };
    let rms_db = db(&ft.rms);
    let energy = robust_normalize(&rms_db);
    let low = robust_normalize(&db(&ft.low));
    let mid = robust_normalize(&db(&ft.mid));
    let high = robust_normalize(&db(&ft.high));
    let bright = robust_normalize(&ft.centroid);
    let sub_bass = robust_normalize(&db(&deep.sub_bass));
    let percussive = robust_normalize(&db(&deep.percussive_rms));
    let vocal = robust_normalize(&db(&deep.vocal));
    let noisiness = robust_normalize(&deep.noisiness);

    // パーカッシブ由来の立ち上がりとフル帯域フラックスを合わせて、ドラムに強いオンセット強度を作る
    let mut onset_env: Vec<f32> = ft
        .onset_env
        .iter()
        .zip(&deep.perc_onset)
        .map(|(&f, &p)| 0.4 * f + 0.6 * p)
        .collect();
    normalize_max(&mut onset_env);

    progress("オンセット検出・打楽器分類");
    let raw_onsets = onset::pick_onsets(&onset_env, fr);
    let onsets: Vec<Onset> = raw_onsets
        .iter()
        .map(|&(f, s)| Onset {
            t: ftime(f),
            strength: s,
            kind: hpss::classify_onset(f, &deep.kick_env, &deep.snare_env, &deep.hihat_env),
        })
        .collect();

    progress("テンポ・ビート推定");
    // HPSS でドラムを除いたハーモニックスペクトログラムからクロマを先に取り、小節頭推定にも活かす
    let chroma = harmony::chroma(&deep.harmonic_spec);
    let ml = if use_ml { ml_track(&x, sr, fr, spec.frames) } else { None };
    let (mut bpm, mut tempo_confidence) = tempo::estimate_tempo(&onset_env, fr);
    let mut beat_frames = match &ml {
        Some(m) => {
            (bpm, tempo_confidence) = (m.bpm, m.confidence);
            m.beat_frames.clone()
        }
        None => tempo::track_beats(&onset_env, fr, bpm),
    };
    let rhythmic = beat_frames.len() >= 16 && tempo_confidence > 0.05;
    if !rhythmic {
        // リズムがはっきりしない曲 (アンビエント等) は 0.5 秒刻みの仮の格子で扱う
        let step = (0.5 * fr) as usize;
        beat_frames = (0..spec.frames).step_by(step.max(1)).collect();
    }
    let (beats_per_bar, phase) = match &ml {
        Some(m) => (m.beats_per_bar, 0),
        None if rhythmic => tempo::estimate_meter_and_phase_with_harmony(&beat_frames, &low, &onset_env, Some(&chroma)),
        None => (4, 0),
    };
    let meter = beats_per_bar.max(1) as usize;
    let beats: Vec<Beat> = beat_frames
        .iter()
        .enumerate()
        .map(|(i, &f)| {
            // モデルは小節頭を拍ごとに直接出すので、変拍子や途中の 2 拍足しにも追従できる
            let downbeat = match &ml {
                Some(m) => m.downbeat.get(i).copied().unwrap_or(false),
                None => rhythmic && i % meter == phase,
            };
            Beat { t: ftime(f), strength: onset_env[f], downbeat }
        })
        .collect();

    progress("キー・拡張コード推定");
    let key = harmony::estimate_key(&chroma);
    // 拍の区切り (先頭 0 と末尾を足す)
    let mut bounds: Vec<usize> = Vec::with_capacity(beat_frames.len() + 2);
    if beat_frames.first() != Some(&0) {
        bounds.push(0);
    }
    bounds.extend(&beat_frames);
    bounds.push(spec.frames);
    let bound_times: Vec<f64> = bounds.iter().map(|&f| ftime(f).min(duration)).collect();
    // コードは拍より細かく変わることがあるので、拍間隔が 0.45 秒を超える (遅い曲・ハーフタイム) ときは
    // 拍の中間も区切りに加える。隣り合う同じコードは merge_chords でまとまる
    let mut chord_bounds = Vec::with_capacity(bounds.len() * 2);
    for w in bounds.windows(2) {
        chord_bounds.push(w[0]);
        if (w[1] - w[0]) as f32 > 0.45 * fr {
            chord_bounds.push((w[0] + w[1]) / 2);
        }
    }
    chord_bounds.push(spec.frames);
    let chord_times: Vec<f64> = chord_bounds.iter().map(|&f| ftime(f).min(duration)).collect();
    let chord_labels = harmony::estimate_chords(&chroma, &chord_bounds);
    let chords = harmony::merge_chords(&chord_labels, &chord_times, key);

    progress("曲構造・転調の推定");
    let vectors: Vec<Vec<f32>> = bounds
        .windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1].max(w[0] + 1));
            let mut c = [0.0f32; 12];
            for f in &chroma[a..b.min(chroma.len())] {
                c.iter_mut().zip(f).for_each(|(x, y)| *x += y);
            }
            let norm = c.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
            let mut v: Vec<f32> = c.iter().map(|x| x / norm).collect();
            for s in [&energy, &low, &mid, &high, &bright, &percussive, &vocal] {
                v.push(1.8 * mean_range(s, a, b));
            }
            v
        })
        .collect();
    let seg_energy: Vec<f32> = bounds.windows(2).map(|w| mean_range(&energy, w[0], w[1].max(w[0] + 1))).collect();
    let mut is_down: Vec<bool> = Vec::with_capacity(vectors.len());
    if beat_frames.first() != Some(&0) {
        is_down.push(false);
    }
    is_down.extend(beats.iter().map(|b| b.downbeat));
    let (sections, beat_novelty) = structure::segment(
        &structure::BeatFeatures { vectors, energy: seg_energy },
        &bound_times,
        &is_down,
    );
    let modulations = harmony::detect_modulations(&chroma, fr, &sections);

    // 拍単位の新規性曲線をフレーム単位へ展開して滑らかにする
    let mut novelty_frames = vec![0.0f32; spec.frames];
    for (bi, w) in bounds.windows(2).enumerate() {
        let nv = beat_novelty.get(bi).copied().unwrap_or(0.0);
        let a = w[0].min(spec.frames);
        let b = w[1].min(spec.frames);
        for slot in &mut novelty_frames[a..b] {
            *slot = nv;
        }
    }
    let novelty_frames = moving_average(&novelty_frames, (0.6 * fr) as usize | 1);

    progress("緊張度・進行パターン算出");
    // フレーム単位の緊張度: 和声緊張度 + エネルギー上昇勾配 + 高域ノイズ感
    let smooth_e = moving_average(&energy, (2.0 * fr) as usize | 1);
    let mut chord_cursor = 0usize;
    let mut tension = Vec::with_capacity(spec.frames);
    for f in 0..spec.frames {
        let t = ftime(f);
        while chord_cursor + 1 < chords.len() && chords[chord_cursor].end <= t {
            chord_cursor += 1;
        }
        let harm_t = chords
            .get(chord_cursor)
            .filter(|c| t >= c.start && t <= c.end)
            .map(|c| c.tension)
            .unwrap_or(0.25);
        let prev_i = f.saturating_sub((1.5 * fr) as usize);
        let slope = (smooth_e[f] - smooth_e[prev_i]).max(0.0) * 2.2;
        let val = (0.45 * harm_t + 0.30 * slope + 0.25 * noisiness[f] * energy[f]).clamp(0.0, 1.0);
        tension.push(val);
    }

    // 曲全体の統計サマリ
    let total_h: f32 = deep.harmonic_rms.iter().sum();
    let total_p: f32 = deep.percussive_rms.iter().sum();
    let percussiveness = (total_p / (total_h + total_p + 1e-6) * 1.4).clamp(0.0, 1.0);
    let syncopation = compute_syncopation(&beats, &onsets, rhythmic);
    let dynamic_range = ((percentile(&rms_db, 0.95) - percentile(&rms_db, 0.15)) / 24.0).clamp(0.0, 1.0);
    let unique_chords: HashSet<(u8, _)> = chords.iter().map(|c| (c.root, c.quality)).collect();
    let change_rate = if duration > 1.0 { chords.len() as f32 / (duration as f32 / 2.0) } else { 0.0 };
    let harmonic_complexity = (0.6 * (unique_chords.len() as f32 / 14.0).min(1.0) + 0.4 * change_rate.min(1.0)).clamp(0.0, 1.0);
    let vocal_presence = mean(&vocal).clamp(0.0, 1.0);
    let noisiness_mean = mean(&deep.noisiness).clamp(0.0, 1.0);
    let progressions = harmony::detect_progressions(&chords, key);

    let summary = MusicSummary {
        percussiveness,
        syncopation,
        dynamic_range,
        harmonic_complexity,
        vocal_presence,
        noisiness: noisiness_mean,
        progressions,
    };

    progress("エンベロープ生成");
    // 描画用には ~43fps で十分 (60fps 描画時は補間する)
    let step = 2;
    let q = |v: &[f32]| -> Vec<u8> {
        v.chunks(step)
            .map(|c| (c.iter().cloned().fold(0.0, f32::max).clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect()
    };
    let envelope = Envelope {
        fps: fr / step as f32,
        energy: q(&energy),
        low: q(&low),
        mid: q(&mid),
        high: q(&high),
        brightness: q(&bright),
        onset: q(&onset_env),
        sub_bass: q(&sub_bass),
        percussive: q(&percussive),
        vocal: q(&vocal),
        noisiness: q(&noisiness),
        tension: q(&tension),
        pitch: q(&deep.pitch),
        snare: q(&deep.snare_env),
        novelty: q(&novelty_frames),
    };

    MusicFeatures {
        duration,
        bpm: if rhythmic { bpm } else { 0.0 },
        tempo_confidence,
        beats_per_bar,
        key,
        beats,
        onsets,
        chords,
        sections,
        envelope,
        modulations,
        summary,
    }
}

/// モデルの拍をフレーム番号の格子に載せたもの。
struct MlGrid {
    beat_frames: Vec<usize>,
    downbeat: Vec<bool>,
    bpm: f32,
    confidence: f32,
    beats_per_bar: u8,
}

#[cfg(feature = "ml")]
fn ml_track(x: &[f32], sr: f32, fr: f32, frames: usize) -> Option<MlGrid> {
    let m = ml_beats::track(x, sr.round() as u32)?;
    let to_frame = |t: f64| ((t * fr as f64).round() as usize).min(frames.saturating_sub(1));
    let mut beat_frames: Vec<usize> = m.beats.iter().map(|&t| to_frame(t)).collect();
    beat_frames.dedup();
    let down: HashSet<usize> = m.downbeats.iter().map(|&t| to_frame(t)).collect();
    let downbeat: Vec<bool> = beat_frames.iter().map(|f| down.contains(f)).collect();
    let mut ibi: Vec<f32> = beat_frames.windows(2).map(|w| (w[1] - w[0]) as f32 / fr).collect();
    if ibi.len() < 8 {
        return None;
    }
    ibi.sort_by(|a, b| a.total_cmp(b));
    let median = ibi[ibi.len() / 2];
    // 拍間隔が中央値から ±8% に収まる割合 = テンポの安定度
    let steady = ibi.iter().filter(|&&d| (d / median - 1.0).abs() < 0.08).count() as f32 / ibi.len() as f32;
    // 小節頭どうしの拍数で最も多いものを拍子とする
    let mut counts = [0usize; 8];
    let mut last: Option<usize> = None;
    for (i, &d) in downbeat.iter().enumerate() {
        if d {
            if let Some(p) = last {
                counts[(i - p).min(7)] += 1;
            }
            last = Some(i);
        }
    }
    let beats_per_bar = (2..=7).max_by_key(|&n| counts[n]).filter(|&n| counts[n] > 0).unwrap_or(4) as u8;
    Some(MlGrid { beat_frames, downbeat, bpm: 60.0 / median, confidence: steady.max(0.1), beats_per_bar })
}

#[cfg(not(feature = "ml"))]
fn ml_track(_: &[f32], _: f32, _: f32, _: usize) -> Option<MlGrid> {
    None
}

/// 拍の格子に対するオンセットの裏拍率 (シンコペーション度 0..1) を推定する。
fn compute_syncopation(beats: &[Beat], onsets: &[Onset], rhythmic: bool) -> f32 {
    if !rhythmic || beats.len() < 4 || onsets.is_empty() {
        return 0.0;
    }
    let mut on_w = 0.0f32;
    let mut off_w = 0.0f32;
    let mut bi = 0usize;
    for o in onsets {
        while bi + 1 < beats.len() && beats[bi + 1].t <= o.t {
            bi += 1;
        }
        if bi + 1 >= beats.len() {
            break;
        }
        let span = (beats[bi + 1].t - beats[bi].t).max(1e-3);
        let ph = ((o.t - beats[bi].t) / span).clamp(0.0, 1.0);
        // 拍頭付近 (±18%) なら表拍、中間付近 (0.28..0.72) なら裏拍・シンコペーション
        if !(0.18..=0.82).contains(&ph) {
            on_w += o.strength;
        } else if (0.28..=0.72).contains(&ph) {
            off_w += o.strength;
        }
    }
    (off_w / (on_w + off_w + 1e-6)).clamp(0.0, 1.0)
}

/// アンチエイリアシング付きダウンサンプル: ハニング窓付き sinc ローパス FIR で折り返し雑音を抑えて間引く。
fn downsample(x: &[f32], sr: f32) -> (Vec<f32>, f32) {
    let factor = (sr / TARGET_SR).round().max(1.0) as usize;
    if factor == 1 || x.is_empty() {
        return (x.to_vec(), sr);
    }
    // カットオフ = 新しいナイキスト周波数の 0.90 倍
    let half = (factor * 4).clamp(4, 16) as isize;
    let fc = 0.45 / factor as f32;
    let mut kern = Vec::with_capacity((2 * half + 1) as usize);
    let mut ksum = 0.0f32;
    for i in -half..=half {
        let t = i as f32;
        let sinc = if i == 0 {
            2.0 * fc
        } else {
            (std::f32::consts::TAU * fc * t).sin() / (std::f32::consts::PI * t)
        };
        let win = 0.5 * (1.0 + (std::f32::consts::PI * t / (half as f32 + 1.0)).cos());
        let w = sinc * win;
        kern.push(w);
        ksum += w;
    }
    for w in &mut kern {
        *w /= ksum;
    }
    let out_len = x.len().div_ceil(factor);
    let mut y = Vec::with_capacity(out_len);
    let n = x.len() as isize;
    for oi in 0..out_len {
        let center = (oi * factor) as isize;
        let mut acc = 0.0f32;
        for (j, &w) in kern.iter().enumerate() {
            let idx = (center + j as isize - half).clamp(0, n - 1) as usize;
            acc += x[idx] * w;
        }
        y.push(acc);
    }
    (y, sr / factor as f32)
}
