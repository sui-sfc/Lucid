//! 音楽特徴量の抽出。曲全体を先に解析するので、リアルタイム解析ではできない
//! 「サビの手前で溜める」といった先読み演出が可能になる。

pub mod harmony;
pub mod onset;
pub mod stft;
pub mod structure;
pub mod tempo;
pub mod util;

use crate::decode::DecodedAudio;
use crate::score::{Beat, Envelope, MusicFeatures, Onset};
use util::{robust_normalize, mean_range};

/// 解析時のサンプルレート。曲の特徴量には 11kHz 以上の成分はほぼ不要なので、
/// 半分程度に落として計算量を減らす。
const TARGET_SR: f32 = 22050.0;
const N_FFT: usize = 2048;
const HOP: usize = 256;

pub fn analyze(audio: &DecodedAudio, mut progress: impl FnMut(&'static str)) -> MusicFeatures {
    progress("前処理");
    let (x, sr) = downsample(&audio.mono(), audio.sample_rate as f32);
    let duration = audio.duration();

    progress("スペクトル解析");
    let spec = stft::stft(&x, sr, N_FFT, HOP);
    let fr = spec.frame_rate();
    let ft = onset::frame_features(&spec);
    let ftime = |f: usize| f as f64 / fr as f64;

    // 音量・帯域はデシベルにしてから正規化すると、聴感に近い動きになる
    let db = |v: &[f32]| -> Vec<f32> { v.iter().map(|x| 20.0 * (x + 1e-6).log10()).collect() };
    let energy = robust_normalize(&db(&ft.rms));
    let low = robust_normalize(&db(&ft.low));
    let mid = robust_normalize(&db(&ft.mid));
    let high = robust_normalize(&db(&ft.high));
    let bright = robust_normalize(&ft.centroid);

    progress("オンセット検出");
    let onsets: Vec<Onset> = onset::pick_onsets(&ft.onset_env, fr)
        .into_iter()
        .map(|(f, s)| Onset { t: ftime(f), strength: s })
        .collect();

    progress("テンポ・ビート推定");
    let (bpm, tempo_confidence) = tempo::estimate_tempo(&ft.onset_env, fr);
    let mut beat_frames = tempo::track_beats(&ft.onset_env, fr, bpm);
    let rhythmic = beat_frames.len() >= 16 && tempo_confidence > 0.05;
    if !rhythmic {
        // リズムがはっきりしない曲 (アンビエント等) は 0.5 秒刻みの仮の格子で扱う
        let step = (0.5 * fr) as usize;
        beat_frames = (0..spec.frames).step_by(step.max(1)).collect();
    }
    let phase = tempo::downbeat_phase(&beat_frames, &low, &ft.onset_env);
    let beats: Vec<Beat> = beat_frames
        .iter()
        .enumerate()
        .map(|(i, &f)| Beat { t: ftime(f), strength: ft.onset_env[f], downbeat: rhythmic && i % 4 == phase })
        .collect();

    progress("キー・コード推定");
    let chroma = harmony::chroma(&spec);
    let key = harmony::estimate_key(&chroma);
    // 拍の区切り (先頭 0 と末尾を足す)
    let mut bounds: Vec<usize> = Vec::with_capacity(beat_frames.len() + 2);
    if beat_frames.first() != Some(&0) {
        bounds.push(0);
    }
    bounds.extend(&beat_frames);
    bounds.push(spec.frames);
    let bound_times: Vec<f64> = bounds.iter().map(|&f| ftime(f).min(duration)).collect();
    let chord_labels = harmony::estimate_chords(&chroma, &bounds);
    let chords = harmony::merge_chords(&chord_labels, &bound_times);

    progress("曲構造の推定");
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
            for s in [&energy, &low, &mid, &high, &bright] {
                v.push(2.0 * mean_range(s, a, b));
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
    let sections = structure::segment(
        &structure::BeatFeatures { vectors, energy: seg_energy },
        &bound_times,
        &is_down,
    );

    progress("エンベロープ生成");
    // 描画用には ~43fps で十分 (60fps 描画時は補間する)
    let step = 2;
    let q = |v: &[f32]| -> Vec<u8> {
        v.chunks(step).map(|c| (c.iter().cloned().fold(0.0, f32::max) * 255.0).round() as u8).collect()
    };
    let envelope = Envelope {
        fps: fr / step as f32,
        energy: q(&energy),
        low: q(&low),
        mid: q(&mid),
        high: q(&high),
        brightness: q(&bright),
        onset: q(&ft.onset_env),
    };

    MusicFeatures {
        duration,
        bpm: if rhythmic { bpm } else { 0.0 },
        tempo_confidence,
        key,
        beats,
        onsets,
        chords,
        sections,
        envelope,
    }
}

/// 簡易ダウンサンプル: 整数比で平均を取る (平均は粗いローパスを兼ねる)。
fn downsample(x: &[f32], sr: f32) -> (Vec<f32>, f32) {
    let factor = (sr / TARGET_SR).round().max(1.0) as usize;
    if factor == 1 {
        return (x.to_vec(), sr);
    }
    let y = x.chunks(factor).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    (y, sr / factor as f32)
}
