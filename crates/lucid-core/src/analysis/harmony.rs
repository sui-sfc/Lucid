//! クロマ (12 音名ごとのエネルギー)、キー推定、コード推定。
//!
//! - キー: Krumhansl-Kessler の調性プロファイルとの相関 (Krumhansl-Schmuckler 法)
//! - コード: 拍ごとのクロマを長三和音・短三和音のテンプレートと照合し、
//!   頻繁に切り替わらないよう Viterbi で平滑化する
//!
//! 参考: C. L. Krumhansl, "Cognitive Foundations of Musical Pitch", Oxford Univ. Press, 1990.

use super::stft::Spectrogram;
use super::util::cosine;
use crate::score::{Chord, ChordQuality, Key, Mode};

/// フレームごとのクロマ。`out[frame][pitch_class]`、pitch_class 0 = C。
pub fn chroma(spec: &Spectrogram) -> Vec<[f32; 12]> {
    // ビン → 音名の対応表を先に作っておく (65Hz〜4.2kHz の範囲だけを使う)
    let map: Vec<Option<usize>> = (0..spec.bins)
        .map(|k| {
            let f = spec.bin_freq(k);
            if !(65.0..=4200.0).contains(&f) {
                return None;
            }
            let midi = 69.0 + 12.0 * (f / 440.0).log2();
            Some((midi.round() as i32).rem_euclid(12) as usize)
        })
        .collect();
    (0..spec.frames)
        .map(|i| {
            let mut c = [0.0f32; 12];
            for (k, v) in spec.frame(i).iter().enumerate() {
                if let Some(pc) = map[k] {
                    c[pc] += v * v;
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

/// 曲全体のクロマからキーを推定する。
pub fn estimate_key(frames: &[[f32; 12]]) -> Key {
    let mut total = [0.0f32; 12];
    for c in frames {
        for i in 0..12 {
            total[i] += c[i];
        }
    }
    let mut cands: Vec<(f32, usize, Mode)> = Vec::with_capacity(24);
    for tonic in 0..12 {
        for (profile, mode) in [(&MAJOR_PROFILE, Mode::Major), (&MINOR_PROFILE, Mode::Minor)] {
            let mut rotated = [0.0; 12];
            for i in 0..12 {
                rotated[(i + tonic) % 12] = profile[i];
            }
            cands.push((pearson(&total, &rotated), tonic, mode));
        }
    }
    cands.sort_by(|a, b| b.0.total_cmp(&a.0));
    let confidence = ((cands[0].0 - cands[1].0) * 5.0).clamp(0.0, 1.0);
    Key { tonic: cands[0].1 as u8, mode: cands[0].2, confidence }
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

    // 状態 0..24 = 12 音 × (長, 短)、24 = コードなし
    let template = |s: usize| -> [f32; 12] {
        let mut t = [0.0; 12];
        let root = s % 12;
        let third = if s < 12 { 4 } else { 3 };
        t[root] = 1.0;
        t[(root + third) % 12] = 0.8;
        t[(root + 7) % 12] = 0.8;
        t
    };
    let templates: Vec<[f32; 12]> = (0..24).map(template).collect();
    let emit = |seg: usize, s: usize| -> f32 {
        if s == 24 {
            return if energies[seg] < quiet { 1.0 } else { 0.3 };
        }
        cosine(&segs[seg], &templates[s])
    };

    let switch_penalty = 0.15;
    let ns = 25;
    let mut score: Vec<f32> = (0..ns).map(|s| emit(0, s)).collect();
    let mut back = vec![vec![0usize; ns]; segs.len()];
    #[allow(clippy::needless_range_loop)] // t は emit と back の両方の添字なので範囲ループの方が読みやすい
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
            let (prev, v) = if stay >= best_val - switch_penalty { (s, stay) } else { (best_prev, best_val - switch_penalty) };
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
        .map(|s| match s {
            24 => None,
            s if s < 12 => Some((s as u8, ChordQuality::Major)),
            s => Some(((s - 12) as u8, ChordQuality::Minor)),
        })
        .collect()
}

/// 区間ごとのコードを、同じコードが続く部分をまとめた [`Chord`] の列にする。
pub fn merge_chords(labels: &[Option<(u8, ChordQuality)>], times: &[f64]) -> Vec<Chord> {
    let mut out: Vec<Chord> = Vec::new();
    for (i, l) in labels.iter().enumerate() {
        let Some((root, quality)) = *l else { continue };
        let (start, end) = (times[i], times[i + 1]);
        match out.last_mut() {
            Some(c) if c.root == root && c.quality == quality && (c.end - start).abs() < 1e-6 => c.end = end,
            _ => out.push(Chord { start, end, root, quality }),
        }
    }
    out
}
