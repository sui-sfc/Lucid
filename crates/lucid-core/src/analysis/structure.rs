//! 曲構造 (セクション) の推定。
//!
//! 拍ごとの特徴ベクトル (クロマ + 音量 + 帯域 + 明るさ) で自己相似行列を作り、
//! 対角線に沿ってチェッカーボード型カーネルを滑らせた「新規性」(Foote 2000) の山を境界とする。
//! その後、似た区間に同じラベルを振り、盛り上がりから区間の役割 (サビ・溜め等) を推定する。
//! 繰り返し現れる山場を Chorus、サビとサビの間に一度だけ現れる区間を Bridge とし、
//! それぞれに推定の確からしさ (confidence) を付ける (要件定義書 4.4)。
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
            vec![Section { start: 0.0, end: duration, label: "A".into(), kind: SectionKind::Verse, energy: mean(&bf.energy), confidence: 0.3 }],
            vec![0.0; n],
        );
    }

    // 次元ごとに標準化し、さらに L2 正規化しておく (内積だけでコサイン類似度が取れる)
    let dims = bf.vectors[0].len();
    let mut z = bf.vectors.clone();
    for d in 0..dims {
        let m = z.iter().map(|v| v[d]).sum::<f32>() / n as f32;
        let sd = (z.iter().map(|v| (v[d] - m).powi(2)).sum::<f32>() / n as f32).sqrt().max(1e-6);
        z.iter_mut().for_each(|v| v[d] = (v[d] - m) / sd);
    }
    let mut z_unit = z.clone();
    for v in &mut z_unit {
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
        v.iter_mut().for_each(|x| *x /= norm);
    }
    let ssm = |i: usize, j: usize| -> f32 {
        z_unit[i].iter().zip(&z_unit[j]).map(|(a, b)| a * b).sum()
    };

    // マルチスケール・チェッカーボードカーネル (L=8 拍の鋭い境界 + L=16 拍の大局的セクション構造)
    let checkerboard = |l: isize| -> Vec<f32> {
        let sigma2 = 2.0 * (l as f32 / 2.0).powi(2);
        let side = (2 * l) as usize;
        let mut kern = vec![0.0f32; side * side];
        for a in -l..l {
            for b in -l..l {
                let sign = if (a < 0) == (b < 0) { 1.0 } else { -1.0 };
                let g = (-((a as f32 + 0.5).powi(2) + (b as f32 + 0.5).powi(2)) / sigma2).exp();
                kern[(a + l) as usize * side + (b + l) as usize] = sign * g;
            }
        }
        let mut nov = vec![0.0f32; n];
        for (c, nv) in nov.iter_mut().enumerate() {
            let mut s = 0.0;
            for a in -l..l {
                let i = c as isize + a;
                if i < 0 || i >= n as isize {
                    continue;
                }
                let row = (a + l) as usize * side;
                for b in -l..l {
                    let j = c as isize + b;
                    if j < 0 || j >= n as isize {
                        continue;
                    }
                    s += kern[row + (b + l) as usize] * ssm(i as usize, j as usize);
                }
            }
            *nv = s.max(0.0);
        }
        let scale = percentile(&nov, 0.98).max(1e-6);
        nov.iter_mut().for_each(|v| *v /= scale);
        nov
    };

    let nov_fine = checkerboard(8);
    let novelty: Vec<f32> = if n >= 40 {
        let nov_macro = checkerboard(16);
        nov_fine.iter().zip(&nov_macro).map(|(&a, &b)| 0.58 * a + 0.42 * b).collect()
    } else {
        nov_fine
    };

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

    // 区間ごとの平均ベクトルで似た区間をまとめ、ラベルを振る (ラスサビの半音/全音転調も同一サビとして認識)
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
        match reps.iter().position(|&r| section_sim(&seg_mean[r], m) > 0.6) {
            Some(k) => labels.push(k),
            None => {
                labels.push(reps.len());
                reps.push(i);
            }
        }
    }

    let energies: Vec<f32> = bounds.windows(2).map(|w| mean(&bf.energy[w[0]..w[1]])).collect();
    let kinds = classify(&energies);
    let (kinds, confidence) = find_repeats(kinds, &labels, &seg_mean, &energies);

    let sections = bounds
        .windows(2)
        .enumerate()
        .map(|(i, w)| Section {
            start: if i == 0 { 0.0 } else { times[w[0]] },
            end: if w[1] >= n { duration } else { times[w[1]] },
            label: label_name(labels[i]),
            kind: kinds[i],
            energy: energies[i],
            confidence: confidence[i],
        })
        .collect();
    let nv_max = percentile(&novelty, 0.98).max(1e-6);
    let norm_nov: Vec<f32> = novelty.into_iter().map(|v| (v / nv_max).clamp(0.0, 1.0)).collect();
    (sections, norm_nov)
}

/// 2 つの区間平均ベクトルの類似度。先頭 12 次元がクロマ (音名) であるため、
/// ±2 半音の転調 (ラスサビの半音/全音上げ) でも同一セクションとして捉えられるよう円環シフトの最大値を取る。
fn section_sim(a: &[f32], b: &[f32]) -> f32 {
    if a.len() < 12 || b.len() < 12 {
        return cosine(a, b);
    }
    let base = cosine(a, b);
    let na = a.iter().map(|v| v * v).sum::<f32>().sqrt();
    let nb = b.iter().map(|v| v * v).sum::<f32>().sqrt();
    let denom = na * nb;
    if denom < 1e-9 {
        return base;
    }
    let tail_dot: f32 = a[12..].iter().zip(&b[12..]).map(|(x, y)| x * y).sum();
    let mut best = base;
    for shift in [-2isize, -1, 1, 2] {
        let mut chroma_dot = 0.0f32;
        for (k, &ak) in a.iter().enumerate().take(12) {
            let j = (k as isize + shift).rem_euclid(12) as usize;
            chroma_dot += ak * b[j];
        }
        // 転調一致はわずかなペナルティ (0.04) を掛けて、無転調一致を優先する
        let sim = (chroma_dot + tail_dot) / denom - 0.04;
        if sim > best {
            best = sim;
        }
    }
    best
}

fn label_name(i: usize) -> String {
    char::from_u32('A' as u32 + (i as u32 % 26)).unwrap().to_string()
}

/// 似た響きのまとまり (同じラベル) を使って、山場をサビ (Chorus) と一度きりの山場 (Climax) に分け、
/// サビとサビの間に一度だけ現れる区間を Bridge にする。あわせて各区間の確からしさを返す。
///
/// 確からしさは、山場は「盛り上がりの差」と「繰り返しの似かた」、Bridge は「他の区間との違い」、
/// そのほかは盛り上がりがしきい値からどれだけ離れているかから求める (いずれも 0..1 の目安)。
fn find_repeats(mut kinds: Vec<SectionKind>, labels: &[usize], seg_mean: &[Vec<f32>], e: &[f32]) -> (Vec<SectionKind>, Vec<f32>) {
    let n = kinds.len();
    let max = e.iter().cloned().fold(1e-6, f32::max);
    let hi = percentile(e, 0.7);
    // 同じラベルのほかの区間との似かた (いなければ None)
    let repeat_sim = |i: usize| -> Option<f32> {
        (0..n).filter(|&j| j != i && labels[j] == labels[i]).map(|j| section_sim(&seg_mean[i], &seg_mean[j])).reduce(f32::max)
    };
    // 0.6 (同じラベルにする下限) .. 1.0 を 0..1 に
    let sim01 = |c: f32| ((c - 0.6) / 0.4).clamp(0.0, 1.0);
    let energy_margin = |v: f32| ((v - hi).abs() / (0.35 * max)).clamp(0.0, 1.0);

    let mut conf = vec![0.5f32; n];
    for i in 0..n {
        if !kinds[i].is_peak() {
            continue;
        }
        let rep = repeat_sim(i);
        // 同じ響きの区間も盛り上がっていればサビ (最後のサビだけ少し強い、なども同じまとまりに入る)
        let repeated_peak = (0..n).any(|j| j != i && labels[j] == labels[i] && e[j] >= 0.6 * max);
        if repeated_peak {
            kinds[i] = SectionKind::Chorus;
        }
        let e_conf = (0.5 + 0.5 * energy_margin(e[i])).min(1.0);
        conf[i] = match rep {
            Some(c) if repeated_peak => 0.4 * e_conf + 0.6 * sim01(c),
            // 繰り返しのない山場: 盛り上がりだけが根拠
            _ => 0.75 * e_conf,
        };
    }
    // 盛り上がった同じ響きの区間で、山場と判定されていないものもサビとする (2 回目以降のサビが少し静かな曲)
    for i in 0..n {
        if matches!(kinds[i], SectionKind::Verse | SectionKind::Build)
            && e[i] >= 0.6 * max
            && (0..n).any(|j| j != i && labels[j] == labels[i] && kinds[j] == SectionKind::Chorus)
        {
            kinds[i] = SectionKind::Chorus;
            conf[i] = 0.5 * sim01(repeat_sim(i).unwrap_or(0.6)) + 0.2;
        }
    }

    let choruses: Vec<usize> = (0..n).filter(|&i| kinds[i] == SectionKind::Chorus).collect();
    for i in 0..n {
        if kinds[i].is_peak() {
            continue;
        }
        let between = choruses.first().is_some_and(|&a| a < i) && choruses.last().is_some_and(|&b| b > i);
        let unique = repeat_sim(i).is_none();
        if between && unique && matches!(kinds[i], SectionKind::Verse | SectionKind::Build | SectionKind::Break) {
            kinds[i] = SectionKind::Bridge;
            // ほかのどの区間とも似ていないほど確か
            let nearest = (0..n).filter(|&j| j != i).map(|j| section_sim(&seg_mean[i], &seg_mean[j])).fold(-1.0f32, f32::max);
            conf[i] = (1.0 - sim01(nearest)).clamp(0.0, 1.0) * 0.8 + 0.1;
            continue;
        }
        conf[i] = match kinds[i] {
            SectionKind::Intro | SectionKind::Outro => 0.8,
            // 次の山場との盛り上がりの差が大きいほど確か
            SectionKind::Build => 0.4 + 0.5 * e.get(i + 1).map_or(0.0, |x| ((x - e[i]) / (0.3 * max)).clamp(0.0, 1.0)),
            SectionKind::Break => 0.4 + 0.5 * energy_margin(e[i]),
            _ => 0.5 + 0.4 * energy_margin(e[i]),
        };
    }
    (kinds, conf)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(k: usize) -> Vec<f32> {
        let mut v = vec![0.0; 6];
        v[k] = 1.0;
        v
    }

    /// Intro → A → サビ → A → サビ → C メロ → サビ: 繰り返す山場が Chorus、間に一度だけの区間が Bridge になる。
    #[test]
    fn finds_chorus_and_bridge() {
        let labels = [0, 1, 2, 1, 2, 3, 2];
        let seg_mean: Vec<Vec<f32>> = labels.iter().map(|&l| unit(l)).collect();
        let e = [0.2, 0.5, 0.95, 0.5, 0.92, 0.45, 1.0];
        let (kinds, conf) = find_repeats(classify(&e), &labels, &seg_mean, &e);
        assert_eq!(kinds[0], SectionKind::Intro);
        for i in [2, 4, 6] {
            assert_eq!(kinds[i], SectionKind::Chorus, "{kinds:?}");
            assert!(conf[i] >= SECTION_MIN, "{conf:?}");
        }
        assert_eq!(kinds[5], SectionKind::Bridge, "{kinds:?}");
        assert!(conf[5] >= SECTION_MIN, "{conf:?}");
    }

    /// 山場が一度きりなら Chorus にせず、確からしさも繰り返しのあるサビより低い。
    #[test]
    fn single_peak_stays_climax() {
        let labels = [0, 1, 2, 3];
        let seg_mean: Vec<Vec<f32>> = labels.iter().map(|&l| unit(l)).collect();
        let e = [0.3, 0.5, 1.0, 0.3];
        let (kinds, conf) = find_repeats(classify(&e), &labels, &seg_mean, &e);
        assert_eq!(kinds[2], SectionKind::Climax, "{kinds:?}");
        assert!(kinds.iter().all(|k| *k != SectionKind::Bridge && *k != SectionKind::Chorus));
        assert!(conf[2] <= 0.75);
    }

    #[test]
    fn modulated_chorus_matches_original_via_section_sim() {
        // 12 次元クロマ + 4 次元音色。+2 半音転調したサビでも同一ラベルになることを確認
        let mut a = vec![0.0f32; 16];
        a[0] = 1.0; // C
        a[4] = 0.8; // E
        a[7] = 0.8; // G
        a[12] = 0.9;
        a[13] = 0.7;
        let mut b = vec![0.0f32; 16];
        b[2] = 1.0; // D (+2 半音)
        b[6] = 0.8; // F#
        b[9] = 0.8; // A
        b[12] = 0.9;
        b[13] = 0.7;
        assert!(cosine(&a, &b) < 0.6, "単純コサインは低いはず");
        assert!(section_sim(&a, &b) > 0.9, "転調不変類似度は高いはず: {}", section_sim(&a, &b));
    }

    const SECTION_MIN: f32 = crate::score::SECTION_CONFIDENCE_MIN;
}
