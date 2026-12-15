//! 曲構造 (セクション) の推定。
//!
//! 拍ごとの特徴ベクトル (クロマ + 音量 + 帯域 + 明るさ) で自己相似行列を作り、
//! 対角線に沿ってチェッカーボード型カーネルを滑らせた「新規性」(Foote 2000) の山を境界とする。
//! その後、似た区間に同じラベルを振り、盛り上がりから区間の役割 (サビ・溜め等) を推定する。
//!
//! 参考: J. Foote, "Automatic Audio Segmentation Using a Measure of Audio Novelty", ICME 2000.

use super::util::{cosine, mean, percentile};
use crate::score::{Section, SectionKind};

pub struct BeatFeatures {
    /// 拍ごとの特徴ベクトル
    pub vectors: Vec<Vec<f32>>,
    /// 拍ごとの音量 (0..1)
    pub energy: Vec<f32>,
}

/// 区切り位置 `times` (拍の時刻 + 曲尾) と拍ごとの特徴から区間と正規化済み新規性曲線を求める。
/// `downbeats[i]` が true の拍を境界の候補として優先する。
pub fn segment(bf: &BeatFeatures, times: &[f64], downbeats: &[bool]) -> (Vec<Section>, Vec<f32>) {
    let n = bf.vectors.len();
    let duration = *times.last().unwrap_or(&0.0);
    if n < 16 {
        return (
            vec![Section { start: 0.0, end: duration, label: "A".into(), kind: SectionKind::Verse, energy: mean(&bf.energy) }],
            vec![0.0; n],
        );
    }

    // 次元ごとに標準化してから自己相似行列を作る
    let dims = bf.vectors[0].len();
    let mut z = bf.vectors.clone();
    for d in 0..dims {
        let m = z.iter().map(|v| v[d]).sum::<f32>() / n as f32;
        let sd = (z.iter().map(|v| (v[d] - m).powi(2)).sum::<f32>() / n as f32).sqrt().max(1e-6);
        z.iter_mut().for_each(|v| v[d] = (v[d] - m) / sd);
    }
    let ssm = |i: usize, j: usize| cosine(&z[i], &z[j]);

    // ガウス窓付きチェッカーボードカーネルで新規性を計算
    let l: isize = 8;
    let mut novelty = vec![0.0f32; n];
    for (c, nv) in novelty.iter_mut().enumerate() {
        let mut s = 0.0;
        for a in -l..l {
            for b in -l..l {
                let (i, j) = (c as isize + a, c as isize + b);
                if i < 0 || j < 0 || i >= n as isize || j >= n as isize {
                    continue;
                }
                let sign = if (a < 0) == (b < 0) { 1.0 } else { -1.0 };
                let g = (-((a as f32 + 0.5).powi(2) + (b as f32 + 0.5).powi(2)) / (2.0 * (l as f32 / 2.0).powi(2))).exp();
                s += sign * g * ssm(i as usize, j as usize);
            }
        }
        *nv = s.max(0.0);
    }

    // 山を拾う: ±8 拍で最大、かつ全体の中央値より十分高いもの
    let thr = percentile(&novelty, 0.5) + 0.25 * (percentile(&novelty, 0.95) - percentile(&novelty, 0.5));
    let min_len = 8usize;
    let mut bounds = vec![0usize];
    for c in min_len..n.saturating_sub(min_len / 2) {
        let lo = c.saturating_sub(8);
        let hi = (c + 9).min(n);
        if novelty[c] < thr || novelty[lo..hi].iter().any(|&v| v > novelty[c]) {
            continue;
        }
        // 近くに小節頭があればそこへ寄せる
        let snapped = (c.saturating_sub(2)..=(c + 2).min(n - 1))
            .filter(|&i| downbeats.get(i).copied().unwrap_or(false))
            .min_by_key(|&i| i.abs_diff(c))
            .unwrap_or(c);
        if snapped - *bounds.last().unwrap() >= min_len {
            bounds.push(snapped);
        }
    }
    if n - *bounds.last().unwrap() < min_len / 2 && bounds.len() > 1 {
        bounds.pop();
    }
    bounds.push(n);

    // 区間ごとの平均ベクトルで似た区間をまとめ、ラベルを振る
    let seg_mean: Vec<Vec<f32>> = bounds
        .windows(2)
        .map(|w| {
            let mut m = vec![0.0; dims];
            for v in &z[w[0]..w[1]] {
                m.iter_mut().zip(v).for_each(|(a, b)| *a += b);
            }
            m.iter_mut().for_each(|a| *a /= (w[1] - w[0]) as f32);
            m
        })
        .collect();
    let mut reps: Vec<usize> = Vec::new();
    let mut labels = Vec::new();
    for (i, m) in seg_mean.iter().enumerate() {
        match reps.iter().position(|&r| cosine(&seg_mean[r], m) > 0.6) {
            Some(k) => labels.push(k),
            None => {
                labels.push(reps.len());
                reps.push(i);
            }
        }
    }

    let energies: Vec<f32> = bounds.windows(2).map(|w| mean(&bf.energy[w[0]..w[1]])).collect();
    let kinds = classify(&energies);

    let sections = bounds
        .windows(2)
        .enumerate()
        .map(|(i, w)| Section {
            start: if i == 0 { 0.0 } else { times[w[0]] },
            end: if w[1] >= n { duration } else { times[w[1]] },
            label: label_name(labels[i]),
            kind: kinds[i],
            energy: energies[i],
        })
        .collect();
    let nv_max = percentile(&novelty, 0.98).max(1e-6);
    let norm_nov: Vec<f32> = novelty.into_iter().map(|v| (v / nv_max).clamp(0.0, 1.0)).collect();
    (sections, norm_nov)
}

fn label_name(i: usize) -> String {
    char::from_u32('A' as u32 + (i as u32 % 26)).unwrap().to_string()
}

/// 区間の盛り上がりの並びから役割を推定する。
fn classify(e: &[f32]) -> Vec<SectionKind> {
    let n = e.len();
    let hi = percentile(e, 0.7);
    let lo = percentile(e, 0.3);
    let max = e.iter().cloned().fold(0.0, f32::max);
    let mut kinds: Vec<SectionKind> = e
        .iter()
        .map(|&v| if v >= hi && v >= 0.75 * max { SectionKind::Climax } else { SectionKind::Verse })
        .collect();
    let quiet = |v: f32| v < 0.5 * max;
    for i in 0..n {
        if kinds[i] == SectionKind::Climax {
            continue;
        }
        let prev = i.checked_sub(1).map(|p| e[p]);
        let next = e.get(i + 1).copied();
        let next_climax = i + 1 < n && kinds[i + 1] == SectionKind::Climax;
        if i == 0 && e[0] <= lo.max(0.6 * max) {
            kinds[i] = SectionKind::Intro;
        } else if i == n - 1 && n > 2 && e[i] <= lo.max(0.6 * max) {
            kinds[i] = SectionKind::Outro;
        } else if quiet(e[i]) && prev.is_some_and(|p| p > e[i] + 0.1 * max) && (next_climax || next.is_some_and(|x| x > e[i])) {
            // 盛り上がりの後に落ちる谷 = ブレイク (EDM の「ドロップ前の静けさ」もここ)
            kinds[i] = SectionKind::Break;
        } else if next_climax && next.is_some_and(|x| x > e[i]) {
            kinds[i] = SectionKind::Build;
        }
    }
    kinds
}
