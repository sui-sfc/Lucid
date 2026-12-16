//! 再生中のリアルタイムスペクトル。
//!
//! Visual Score は曲の大きな流れを表すが、細かい揺れ (ハイハットの粒立ちなど) は
//! 再生位置の PCM をその場で FFT して得る。PCM はメモリ上にあるので、
//! 音声出力をキャプチャする必要はなく、表示と音のずれも起きない。

use realfft::{RealFftPlanner, RealToComplex};
use std::sync::Arc;

pub const BANDS: usize = 64;
const N: usize = 2048;

pub struct RealtimeSpectrum {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    input: Vec<f32>,
    output: Vec<realfft::num_complex::Complex<f32>>,
    /// バンドごとの FFT ビン範囲
    ranges: Vec<(usize, usize)>,
    sr: f32,
    pub bands: [f32; BANDS],
    /// 前回の FFT 振幅 (スペクトルフラックス用)
    prev_mag: Vec<f32>,
    /// 解析窓の音の特徴 (要件定義書 4.1)
    pub features: RealtimeFeatures,
}

/// 再生位置の音から毎フレーム求める特徴量。値はすべて 0..1 付近に正規化している。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RealtimeFeatures {
    /// 実効値 (RMS)
    pub rms: f32,
    /// ピークの絶対値 (ゆっくり減衰するピークホールド)
    pub peak: f32,
    /// スペクトルの増加量 (音の立ち上がりの強さ)
    pub flux: f32,
    /// 左右の広がり (0 = モノラル, 1 = 左右が無相関以上)
    pub stereo_width: f32,
}

impl RealtimeSpectrum {
    pub fn new(sr: f32) -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(N);
        let input = fft.make_input_vec();
        let output = fft.make_output_vec();
        // 30Hz〜16kHz を対数間隔で 64 分割
        let (f0, f1) = (30.0f32, 16000.0f32.min(sr / 2.0));
        let bin = |f: f32| ((f * N as f32 / sr) as usize).clamp(1, N / 2);
        let ranges = (0..BANDS)
            .map(|i| {
                let a = f0 * (f1 / f0).powf(i as f32 / BANDS as f32);
                let b = f0 * (f1 / f0).powf((i + 1) as f32 / BANDS as f32);
                let (a, b) = (bin(a), bin(b));
                (a, b.max(a + 1))
            })
            .collect();
        Self {
            fft,
            window: crate::analysis::stft::hann(N),
            input,
            output,
            ranges,
            sr,
            bands: [0.0; BANDS],
            prev_mag: vec![0.0; N / 2 + 1],
            features: RealtimeFeatures::default(),
        }
    }

    /// `frame` (再生位置のフレーム番号) を中心に解析し、`dt` 秒ぶん平滑化して返す。
    pub fn update(&mut self, samples: &[f32], channels: usize, frame: usize, dt: f32) -> &[f32; BANDS] {
        let ch = channels.max(1);
        let total = samples.len() / ch;
        let start = frame as isize - N as isize / 2;
        let (mut sum_sq, mut peak) = (0.0f32, 0.0f32);
        // 左右の和 (M) と差 (S) のエネルギー
        let (mut mid_e, mut side_e) = (0.0f32, 0.0f32);
        for i in 0..N {
            let f = start + i as isize;
            let v = if f >= 0 && (f as usize) < total {
                let base = f as usize * ch;
                let fr = &samples[base..base + ch];
                if ch >= 2 {
                    let (m, s) = ((fr[0] + fr[1]) * 0.5, (fr[0] - fr[1]) * 0.5);
                    mid_e += m * m;
                    side_e += s * s;
                }
                fr.iter().sum::<f32>() / ch as f32
            } else {
                0.0
            };
            sum_sq += v * v;
            peak = peak.max(v.abs());
            self.input[i] = v * self.window[i];
        }
        let _ = self.fft.process(&mut self.input, &mut self.output);

        // 正の変化だけを足したスペクトルフラックス (Bello et al. 2005)
        let mut flux = 0.0f32;
        for (c, prev) in self.output.iter().zip(self.prev_mag.iter_mut()) {
            let m = (1.0 + 100.0 * c.norm() / N as f32).ln();
            flux += (m - *prev).max(0.0);
            *prev = m;
        }
        let ft = &mut self.features;
        let smooth = |cur: &mut f32, v: f32, tau: f32| *cur += (v - *cur) * (1.0 - (-dt / tau).exp());
        smooth(&mut ft.rms, (sum_sq / N as f32).sqrt(), 0.05);
        ft.peak = if peak > ft.peak { peak } else { ft.peak * (-dt / 0.4).exp() };
        smooth(&mut ft.flux, (flux / (N / 2) as f32 * 8.0).min(1.0), 0.03);
        let width = if mid_e + side_e > 1e-9 { (2.0 * side_e / (mid_e + side_e)).min(1.0) } else { 0.0 };
        smooth(&mut ft.stereo_width, width, 0.25);
        // 立ち上がりは速く、減衰はゆっくり (ピークホールド風)
        let attack = 1.0 - (-dt / 0.015).exp();
        let release = 1.0 - (-dt / 0.18).exp();
        for (i, &(a, b)) in self.ranges.iter().enumerate() {
            let m = self.output[a..b].iter().map(|c| c.norm()).fold(0.0f32, f32::max) * 2.0 / N as f32;
            // 高域ほど弱いので傾きを補正してから dB → 0..1
            let tilt = 1.0 + 3.0 * i as f32 / BANDS as f32;
            let v = ((20.0 * (m * tilt + 1e-7).log10() + 60.0) / 55.0).clamp(0.0, 1.0);
            let k = if v > self.bands[i] { attack } else { release };
            self.bands[i] += (v - self.bands[i]) * k;
        }
        &self.bands
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(sr: f32, secs: f32, freq: f32, right_phase: f32) -> Vec<f32> {
        let n = (sr * secs) as usize;
        let mut v = Vec::with_capacity(n * 2);
        for i in 0..n {
            let t = i as f32 / sr;
            v.push((t * freq * std::f32::consts::TAU).sin() * 0.5);
            v.push((t * freq * std::f32::consts::TAU + right_phase).sin() * 0.5);
        }
        v
    }

    #[test]
    fn mono_signal_has_no_width_and_stereo_signal_does() {
        let sr = 44_100.0;
        let mono = sine(sr, 1.0, 440.0, 0.0);
        let mut s = RealtimeSpectrum::new(sr);
        for k in 0..30 {
            s.update(&mono, 2, 10_000 + k * 700, 1.0 / 60.0);
        }
        assert!(s.features.stereo_width < 0.05, "{:?}", s.features);
        assert!((s.features.peak - 0.5).abs() < 0.05);
        assert!((s.features.rms - 0.5 / 2f32.sqrt()).abs() < 0.05);

        // 右だけ逆相: 左右の差が大きい
        let wide = sine(sr, 1.0, 440.0, std::f32::consts::PI);
        let mut s = RealtimeSpectrum::new(sr);
        for k in 0..50 {
            s.update(&wide, 2, 4_000 + k * 700, 1.0 / 30.0);
        }
        assert!(s.features.stereo_width > 0.9, "{:?}", s.features);
    }

    #[test]
    fn flux_rises_at_an_onset() {
        let sr = 44_100.0;
        let mut audio = vec![0.0f32; 44_100 * 2];
        // 0.5 秒から音が鳴り始める
        for i in 22_050..44_100 {
            let t = i as f32 / sr;
            let v = (t * 880.0 * std::f32::consts::TAU).sin() * 0.6;
            audio[i * 2] = v;
            audio[i * 2 + 1] = v;
        }
        let mut s = RealtimeSpectrum::new(sr);
        s.update(&audio, 2, 10_000, 1.0 / 60.0);
        let quiet = s.features.flux;
        s.update(&audio, 2, 22_050, 1.0 / 60.0);
        assert!(s.features.flux > quiet + 0.05, "quiet {quiet} onset {:?}", s.features);
    }
}
