//! フレームごとの基本特徴量 (音量・帯域エネルギー・明るさ) とオンセット (音の立ち上がり) 検出。

use super::stft::Spectrogram;
use super::util::{moving_average, normalize_max};

pub struct FrameFeatures {
    pub rms: Vec<f32>,
    pub low: Vec<f32>,
    pub mid: Vec<f32>,
    pub high: Vec<f32>,
    /// スペクトル重心 (Hz)。音色の「明るさ」の指標
    pub centroid: Vec<f32>,
    /// スペクトルフラックスから作ったオンセット強度 (0..1)
    pub onset_env: Vec<f32>,
}

pub fn frame_features(spec: &Spectrogram) -> FrameFeatures {
    let (b_low, b_mid, b_high, b_top) = (
        spec.freq_bin(250.0),
        spec.freq_bin(2000.0),
        spec.freq_bin(8000.0),
        spec.bins,
    );
    let n = spec.frames;
    let mut rms = Vec::with_capacity(n);
    let mut low = Vec::with_capacity(n);
    let mut mid = Vec::with_capacity(n);
    let mut high = Vec::with_capacity(n);
    let mut centroid = Vec::with_capacity(n);
    let mut flux = Vec::with_capacity(n);

    let band = |m: &[f32], a: usize, b: usize| (m[a..b].iter().map(|v| v * v).sum::<f32>()).sqrt();
    let mut prev_log: Vec<f32> = vec![0.0; spec.bins];
    for i in 0..n {
        let m = spec.frame(i);
        let power: f32 = m.iter().map(|v| v * v).sum();
        rms.push(power.sqrt());
        low.push(band(m, 1, b_low));
        mid.push(band(m, b_low, b_mid));
        high.push(band(m, b_mid, b_high.min(b_top)));

        let (mut num, mut den) = (0.0, 1e-9);
        for (k, v) in m.iter().enumerate() {
            num += spec.bin_freq(k) * v;
            den += v;
        }
        centroid.push(num / den);

        // 対数圧縮した振幅の正の差分の合計 = スペクトルフラックス
        let mut s = 0.0;
        for (k, v) in m.iter().enumerate() {
            let l = (1.0 + 100.0 * v).ln();
            let d = l - prev_log[k];
            if d > 0.0 {
                s += d;
            }
            prev_log[k] = l;
        }
        flux.push(if i == 0 { 0.0 } else { s });
    }

    // 局所平均を引いて「周りより目立つ立ち上がり」だけを残す
    let win = (0.25 * spec.frame_rate()) as usize | 1;
    let avg = moving_average(&flux, win);
    let mut onset_env: Vec<f32> = flux.iter().zip(&avg).map(|(f, a)| (f - a).max(0.0)).collect();
    normalize_max(&mut onset_env);

    FrameFeatures { rms, low, mid, high, centroid, onset_env }
}

/// オンセット強度の極大を拾う。戻り値は (フレーム番号, 強さ)。
pub fn pick_onsets(env: &[f32], frame_rate: f32) -> Vec<(usize, f32)> {
    let w = ((0.03 * frame_rate) as usize).max(1);
    let mean_w = ((0.1 * frame_rate) as usize).max(1);
    let min_gap = (0.05 * frame_rate) as usize;
    let mut out: Vec<(usize, f32)> = Vec::new();
    for i in 0..env.len() {
        let v = env[i];
        let lo = i.saturating_sub(w);
        let hi = (i + w + 1).min(env.len());
        if env[lo..hi].iter().any(|&x| x > v) {
            continue;
        }
        let lo = i.saturating_sub(mean_w);
        let hi = (i + mean_w + 1).min(env.len());
        let mean = env[lo..hi].iter().sum::<f32>() / (hi - lo) as f32;
        if v < mean + 0.07 {
            continue;
        }
        if let Some(last) = out.last()
            && i - last.0 < min_gap
        {
            continue;
        }
        out.push((i, v));
    }
    out
}
