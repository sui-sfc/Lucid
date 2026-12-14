//! 解析で共通に使う小さな数値処理。

/// 幅 `w` (奇数推奨) の中心移動平均。端は範囲内の平均。
pub fn moving_average(x: &[f32], w: usize) -> Vec<f32> {
    let half = w / 2;
    let mut prefix = vec![0.0f64; x.len() + 1];
    for (i, v) in x.iter().enumerate() {
        prefix[i + 1] = prefix[i] + *v as f64;
    }
    (0..x.len())
        .map(|i| {
            let lo = i.saturating_sub(half);
            let hi = (i + half + 1).min(x.len());
            ((prefix[hi] - prefix[lo]) / (hi - lo) as f64) as f32
        })
        .collect()
}

pub fn normalize_max(x: &mut [f32]) {
    let m = x.iter().cloned().fold(0.0f32, f32::max);
    if m > 0.0 {
        x.iter_mut().for_each(|v| *v /= m);
    }
}

/// 値の p パーセンタイル (0..1)。
pub fn percentile(x: &[f32], p: f32) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    let mut v: Vec<f32> = x.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f32 * p.clamp(0.0, 1.0)) as usize]
}

/// 外れ値に強い 0..1 正規化: 下位 5% を 0、上位 2% を 1 に合わせる。
pub fn robust_normalize(x: &[f32]) -> Vec<f32> {
    let lo = percentile(x, 0.05);
    let hi = percentile(x, 0.98).max(lo + 1e-9);
    x.iter().map(|v| ((v - lo) / (hi - lo)).clamp(0.0, 1.0)).collect()
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let (mut d, mut na, mut nb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        d += x * y;
        na += x * x;
        nb += y * y;
    }
    d / (na.sqrt() * nb.sqrt() + 1e-9)
}

pub fn mean(x: &[f32]) -> f32 {
    if x.is_empty() { 0.0 } else { x.iter().sum::<f32>() / x.len() as f32 }
}

/// 区間 [a, b) の平均 (範囲外は切り詰め)。
pub fn mean_range(x: &[f32], a: usize, b: usize) -> f32 {
    let b = b.min(x.len());
    if a >= b { 0.0 } else { mean(&x[a..b]) }
}
