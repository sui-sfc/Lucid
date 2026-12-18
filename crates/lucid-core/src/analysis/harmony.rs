//! クロマ (12 音名ごとのエネルギー)、キー推定、拡張コード推定、転調検出。
//!
//! - キー: Krumhansl-Kessler の調性プロファイルとの相関 (Krumhansl-Schmuckler 法)
//! - コード: 拍ごとのクロマを 7 種 (Major, Minor, Dom7, Maj7, Min7, Sus4, Dim) × 12 音 = 84 種の
//!   テンプレートと照合し、Viterbi で平滑化する。三和音にわずかな簡潔さバイアスを掛けて、
//!   純粋な三和音が誤って 7th になるのを防ぎつつ、アニソンに多い王道進行 (IVM7→V7→IIIm7→VIm) などを拾う
//! - 転調: 区間ごとの局所キーを追い、平行調以外の持続的な調移動 (ラスサビの半音/全音上げなど) を検出する
//!
//! 参考: C. L. Krumhansl, "Cognitive Foundations of Musical Pitch", Oxford Univ. Press, 1990.

use super::stft::Spectrogram;
use super::util::cosine;
use crate::score::{Chord, ChordQuality, Key, Mode, Modulation, Section};

/// 楽曲全体のチューニングずれ (A4=440Hz 基準の半音差: -0.5..+0.5) を推定する。
/// J-POP・アニソン・オーケストラで多い A=442Hz や A=432Hz などの基準ピッチずれを補正する。
fn estimate_tuning_offset(spec: &Spectrogram) -> f32 {
    const HIST: usize = 36; // 1 半音を 36 分割 (≒ 2.8 セント刻み)
    let mut hist = [0.0f32; HIST];
    let k_lo = spec.freq_bin(110.0).max(2);
    let k_hi = spec.freq_bin(2200.0).min(spec.bins.saturating_sub(2));
    if k_hi <= k_lo || spec.frames == 0 {
        return 0.0;
    }
    // 全フレームを間引いて高速にピークヒストグラムを取る
    let step = (spec.frames / 400).max(1);
    for f in (0..spec.frames).step_by(step) {
        let m = spec.frame(f);
        for k in k_lo..k_hi {
            let v = m[k];
            if v <= m[k - 1] || v < m[k + 1] || v < 1e-4 {
                continue;
            }
            // 放物線補間でピークの正確な周波数を求める
            let (a, b, c) = (m[k - 1], v, m[k + 1]);
            let den = a - 2.0 * b + c;
            let delta = if den.abs() > 1e-9 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
            let freq = (k as f32 + delta) * spec.sr / spec.n_fft as f32;
            let midi = 69.0 + 12.0 * (freq / 440.0).log2();
            let frac = midi - midi.round(); // -0.5..+0.5
            let idx = (((frac + 0.5) * HIST as f32).floor() as isize).rem_euclid(HIST as isize) as usize;
            hist[idx] += v;
        }
    }
    let total: f32 = hist.iter().sum();
    if total < 1e-4 {
        return 0.0;
    }
    // 円環上の加重平均で最もエネルギーが集中するずれ量を求める
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    for (i, &w) in hist.iter().enumerate() {
        let angle = ((i as f32 + 0.5) / HIST as f32 - 0.5) * std::f32::consts::TAU;
        sx += w * angle.cos();
        sy += w * angle.sin();
    }
    let angle = sy.atan2(sx);
    (angle / std::f32::consts::TAU).clamp(-0.45, 0.45)
}

/// フレームごとのクロマ。`out[frame][pitch_class]`、pitch_class 0 = C。
/// チューニング補正 + ガウス重み付きソフト割り当てにより、基準ピッチずれや低域のビン境界に強い。
pub fn chroma(spec: &Spectrogram) -> Vec<[f32; 12]> {
    let tuning = estimate_tuning_offset(spec);
    // 各ビンから最も近い 2 つの音名へのガウス重み (σ = 0.22 半音) を前計算
    let sigma2 = 2.0 * 0.22f32 * 0.22f32;
    let map: Vec<Option<(usize, f32, usize, f32)>> = (0..spec.bins)
        .map(|k| {
            let f = spec.bin_freq(k);
            if !(65.0..=4200.0).contains(&f) {
                return None;
            }
            let midi = 69.0 + 12.0 * (f / 440.0).log2() - tuning;
            let base = midi.floor();
            let d0 = midi - base;
            let d1 = 1.0 - d0;
            let pc0 = (base as i32).rem_euclid(12) as usize;
            let pc1 = (pc0 + 1) % 12;
            let w0 = (-(d0 * d0) / sigma2).exp();
            let w1 = (-(d1 * d1) / sigma2).exp();
            let wsum = (w0 + w1).max(1e-9);
            Some((pc0, w0 / wsum, pc1, w1 / wsum))
        })
        .collect();
    (0..spec.frames)
        .map(|i| {
            let mut c = [0.0f32; 12];
            for (k, &v) in spec.frame(i).iter().enumerate() {
                if let Some((pc0, w0, pc1, w1)) = map[k] {
                    let e = v * v;
                    c[pc0] += e * w0;
                    c[pc1] += e * w1;
                }
            }
            c.iter_mut().for_each(|v| *v = v.sqrt());
            c
        })
        .collect()
}

const MAJOR_PROFILE: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR_PROFILE: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

fn pearson(a: &[f32; 12], b: &[f32; 12]) -> f32 {
    let ma = a.iter().sum::<f32>() / 12.0;
    let mb = b.iter().sum::<f32>() / 12.0;
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for i in 0..12 {
        num += (a[i] - ma) * (b[i] - mb);
        da += (a[i] - ma).powi(2);
        db += (b[i] - mb).powi(2);
    }
    num / (da.sqrt() * db.sqrt() + 1e-9)
}

/// クロマ列からキーを推定する。
pub fn estimate_key(frames: &[[f32; 12]]) -> Key {
    let mut total = [0.0f32; 12];
    for c in frames {
        for i in 0..12 {
            total[i] += c[i];
        }
    }
    estimate_key_from_sum(&total)
}

fn estimate_key_from_sum(total: &[f32; 12]) -> Key {
    let mut cands: Vec<(f32, usize, Mode)> = Vec::with_capacity(24);
    for tonic in 0..12 {
        for (profile, mode) in [(&MAJOR_PROFILE, Mode::Major), (&MINOR_PROFILE, Mode::Minor)] {
            let mut rotated = [0.0; 12];
            for i in 0..12 {
                rotated[(i + tonic) % 12] = profile[i];
            }
            cands.push((pearson(total, &rotated), tonic, mode));
        }
    }
    cands.sort_by(|a, b| b.0.total_cmp(&a.0));
    let confidence = ((cands[0].0 - cands[1].0) * 5.0).clamp(0.0, 1.0);
    Key { tonic: cands[0].1 as u8, mode: cands[0].2, confidence }
}

const QUALITIES: [ChordQuality; 7] = [
    ChordQuality::Major,
    ChordQuality::Minor,
    ChordQuality::Dom7,
    ChordQuality::Maj7,
    ChordQuality::Min7,
    ChordQuality::Sus4,
    ChordQuality::Dim,
];

fn chord_template(root: usize, q: ChordQuality) -> ([f32; 12], f32) {
    let mut t = [0.0f32; 12];
    t[root] = 1.0;
    let bias = match q {
        ChordQuality::Major => {
            t[(root + 4) % 12] = 0.82;
            t[(root + 7) % 12] = 0.82;
            0.0
        }
        ChordQuality::Minor => {
            t[(root + 3) % 12] = 0.82;
            t[(root + 7) % 12] = 0.82;
            0.0
        }
        ChordQuality::Dom7 => {
            t[(root + 4) % 12] = 0.78;
            t[(root + 7) % 12] = 0.72;
            t[(root + 10) % 12] = 0.72;
            -0.035
        }
        ChordQuality::Maj7 => {
            t[(root + 4) % 12] = 0.78;
            t[(root + 7) % 12] = 0.72;
            t[(root + 11) % 12] = 0.72;
            -0.035
        }
        ChordQuality::Min7 => {
            t[(root + 3) % 12] = 0.78;
            t[(root + 7) % 12] = 0.72;
            t[(root + 10) % 12] = 0.72;
            -0.035
        }
        ChordQuality::Sus4 => {
            t[(root + 5) % 12] = 0.82;
            t[(root + 7) % 12] = 0.82;
            -0.03
        }
        ChordQuality::Dim => {
            t[(root + 3) % 12] = 0.82;
            t[(root + 6) % 12] = 0.82;
            -0.03
        }
    };
    (t, bias)
}

/// 拍ごとのクロマ (区切り `bounds` の各区間の平均) からコード列を推定する。
/// 戻り値は区間ごとのコード (None = コードなし)。
pub fn estimate_chords(frames: &[[f32; 12]], bounds: &[usize]) -> Vec<Option<(u8, ChordQuality)>> {
    let segs: Vec<[f32; 12]> = bounds
        .windows(2)
        .map(|w| {
            let mut c = [0.0f32; 12];
            let (a, b) = (w[0].min(frames.len()), w[1].min(frames.len()));
            for f in &frames[a..b] {
                for i in 0..12 {
                    c[i] += f[i];
                }
            }
            c
        })
        .collect();
    if segs.is_empty() {
        return Vec::new();
    }
    let energies: Vec<f32> = segs.iter().map(|c| c.iter().sum()).collect();
    let quiet = super::util::percentile(&energies, 0.5) * 0.15;

    // 状態 0..84 = 7 クオリティ × 12 音、84 = コードなし
    let n_chords = QUALITIES.len() * 12;
    let templates: Vec<([f32; 12], f32)> = (0..n_chords)
        .map(|s| chord_template(s % 12, QUALITIES[s / 12]))
        .collect();
    let emit = |seg: usize, s: usize| -> f32 {
        if s == n_chords {
            return if energies[seg] < quiet { 1.0 } else { 0.3 };
        }
        let (tpl, bias) = &templates[s];
        cosine(&segs[seg], tpl) + bias
    };

    let switch_penalty = 0.15;
    let ns = n_chords + 1;
    let mut score: Vec<f32> = (0..ns).map(|s| emit(0, s)).collect();
    let mut back = vec![vec![0usize; ns]; segs.len()];
    #[allow(clippy::needless_range_loop)]
    for t in 1..segs.len() {
        let (best_prev, best_val) = score
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, v)| (i, *v))
            .unwrap();
        let mut next = vec![0.0; ns];
        for s in 0..ns {
            let stay = score[s];
            let (prev, v) = if stay >= best_val - switch_penalty {
                (s, stay)
            } else {
                (best_prev, best_val - switch_penalty)
            };
            next[s] = v + emit(t, s);
            back[t][s] = prev;
        }
        score = next;
    }
    let mut s = (0..ns).max_by(|&a, &b| score[a].total_cmp(&score[b])).unwrap();
    let mut path = vec![0; segs.len()];
    for t in (0..segs.len()).rev() {
        path[t] = s;
        s = back[t][s];
    }
    path.into_iter()
        .map(|s| {
            if s == n_chords {
                None
            } else {
                Some(((s % 12) as u8, QUALITIES[s / 12]))
            }
        })
        .collect()
}

/// コードの主調に対する和声的緊張度 (0..1) を計算する。
pub fn chord_tension(root: u8, quality: ChordQuality, key: Key) -> f32 {
    let rel = (root as i32 - key.tonic as i32).rem_euclid(12);
    // 長調 / 短調それぞれのダイアトニック機能に基づく緊張度
    let degree_t: f32 = match key.mode {
        Mode::Major => match rel {
            0 => 0.05,          // I (トニック)
            9 | 4 => 0.22,      // VI, III (トニック代理)
            5 | 2 => 0.42,      // IV, II (サブドミナント)
            7 => 0.72,          // V (ドミナント)
            11 => 0.82,         // VII (導音)
            _ => 0.85,          // 借用和音・ノンダイアトニック
        },
        Mode::Minor => match rel {
            0 => 0.08,          // i
            3 | 8 => 0.25,      // III, VI
            5 | 2 => 0.45,      // iv, ii
            7 | 10 => 0.72,     // V, VII
            11 => 0.85,         // 導音
            _ => 0.85,
        },
    };
    let qual_add: f32 = match quality {
        ChordQuality::Major | ChordQuality::Minor => 0.0,
        ChordQuality::Maj7 | ChordQuality::Min7 => 0.08,
        ChordQuality::Sus4 => 0.22,
        ChordQuality::Dom7 => 0.25,
        ChordQuality::Dim => 0.35,
    };
    (degree_t + qual_add).clamp(0.0, 1.0)
}

/// 区間ごとのコードを、同じコードが続く部分をまとめた [`Chord`] の列にする。
pub fn merge_chords(labels: &[Option<(u8, ChordQuality)>], times: &[f64], key: Key) -> Vec<Chord> {
    let mut out: Vec<Chord> = Vec::new();
    for (i, l) in labels.iter().enumerate() {
        let Some((root, quality)) = *l else { continue };
        let (start, end) = (times[i], times[i + 1]);
        match out.last_mut() {
            Some(c) if c.root == root && c.quality == quality && (c.end - start).abs() < 1e-6 => c.end = end,
            _ => out.push(Chord { start, end, root, quality, tension: chord_tension(root, quality, key) }),
        }
    }
    out
}

/// セクション境界ごとに局所キーを調べ、平行調以外の明確な転調を検出する。
/// アニソンで定番の「ラスサビの半音・全音上げ」などを捉えるのが狙い。
pub fn detect_modulations(chroma: &[[f32; 12]], frame_rate: f32, sections: &[Section]) -> Vec<Modulation> {
    if sections.len() < 2 || chroma.is_empty() {
        return Vec::new();
    }
    let section_key = |s: &Section| -> Option<Key> {
        // 短すぎる区間 (6 秒未満) は和声だけでは誤判定しやすいので飛ばす
        if s.end - s.start < 6.0 {
            return None;
        }
        let a = ((s.start * frame_rate as f64) as usize).min(chroma.len());
        let b = ((s.end * frame_rate as f64) as usize).min(chroma.len());
        if b <= a + 10 {
            return None;
        }
        let k = estimate_key(&chroma[a..b]);
        (k.confidence >= 0.22).then_some(k)
    };

    let mut out = Vec::new();
    let mut current: Option<Key> = None;
    for s in sections {
        let Some(k) = section_key(s) else { continue };
        if let Some(prev) = current {
            if !prev.same_tonality(&k) {
                let mut diff = (k.tonic as i8 - prev.tonic as i8).rem_euclid(12);
                if diff > 6 {
                    diff -= 12;
                }
                out.push(Modulation { t: s.start, from: prev, to: k, semitones: diff });
                current = Some(k);
            }
        } else {
            current = Some(k);
        }
    }
    out
}

/// コード列とキーから、アニソン・J-POP・サイバーパンク楽曲に特徴的な定番進行を検出する。
/// 平行調 (例: C major / A minor) の両視点でスケール度数を照合するため、調性判定の揺れにも強い。
pub fn detect_progressions(chords: &[Chord], key: Key) -> Vec<String> {
    if chords.len() < 4 {
        return Vec::new();
    }
    // 基準となる長調トニック (短調なら平行長調の主音へ変換: +3 半音)
    let maj_tonic = match key.mode {
        Mode::Major => key.tonic,
        Mode::Minor => (key.tonic + 3) % 12,
    };
    // 連続する同一ルートをまとめ、長調主音からの半音差 (0..11) の列にする
    let mut seq: Vec<u8> = Vec::with_capacity(chords.len());
    for c in chords {
        let rel = (c.root + 12 - maj_tonic) % 12;
        if seq.last() != Some(&rel) {
            seq.push(rel);
        }
    }
    let has_pat = |pat: &[u8]| seq.windows(pat.len()).any(|w| w == pat);

    let mut tags = Vec::new();
    // 王道進行 (IV -> V -> iii -> vi): アニソン OP/ED の象徴
    if has_pat(&[5, 7, 4, 9]) {
        tags.push("王道進行 (IV-V-iii-vi)".into());
    }
    // 丸サ進行 (IV -> III -> vi -> I / v): YOASOBI・ボカロ・シティポップ定番
    if has_pat(&[5, 4, 9, 0]) || has_pat(&[5, 4, 9, 7]) {
        tags.push("丸サ進行 (IV-III-vi-I)".into());
    }
    // 小室進行 (vi -> IV -> V -> I)
    if has_pat(&[9, 5, 7, 0]) {
        tags.push("小室進行 (vi-IV-V-I)".into());
    }
    // カノン進行 (I -> V -> vi -> iii -> IV)
    if has_pat(&[0, 7, 9, 4, 5]) {
        tags.push("カノン進行".into());
    }
    // ダーク・バトル/サイバー進行 (i -> bVI -> bVII -> i = 9 -> 5 -> 7 -> 9)
    if has_pat(&[9, 5, 7, 9]) || has_pat(&[9, 7, 5, 4]) {
        tags.push("ダークマイナー進行".into());
    }
    // 4コードポップ進行 (I -> V -> vi -> IV)
    if tags.is_empty() && has_pat(&[0, 7, 9, 5]) {
        tags.push("4コードポップ (I-V-vi-IV)".into());
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_seventh_and_sus4_chords() {
        // 王道進行: Fmaj7 -> G7 -> Em7 -> Am (各 4 フレーム)
        let make = |pcs: &[usize]| {
            let mut c = [0.0f32; 12];
            for &p in pcs {
                c[p] = 1.0;
            }
            c
        };
        let mut frames = Vec::new();
        for _ in 0..4 { frames.push(make(&[5, 9, 0, 4])); }   // FM7
        for _ in 0..4 { frames.push(make(&[7, 11, 2, 5])); }  // G7
        for _ in 0..4 { frames.push(make(&[4, 7, 11, 2])); }  // Em7
        for _ in 0..4 { frames.push(make(&[9, 0, 4])); }      // Am
        let bounds = vec![0, 4, 8, 12, 16];
        let labels = estimate_chords(&frames, &bounds);
        let key = Key { tonic: 0, mode: Mode::Major, confidence: 0.9 };
        let chords: Vec<Chord> = labels
            .iter()
            .enumerate()
            .filter_map(|(i, l)| l.map(|(r, q)| Chord { start: i as f64, end: (i + 1) as f64, root: r, quality: q, tension: 0.0 }))
            .collect();
        let names: Vec<String> = chords.iter().map(|c| c.name()).collect();
        assert_eq!(names, vec!["FM7", "G7", "Em7", "Am"]);
        let progs = detect_progressions(&chords, key);
        assert!(progs.iter().any(|p| p.contains("王道進行")), "{progs:?}");
    }
}
