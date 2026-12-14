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
        Self { fft, window: crate::analysis::stft::hann(N), input, output, ranges, sr, bands: [0.0; BANDS] }
    }

    /// `frame` (再生位置のフレーム番号) を中心に解析し、`dt` 秒ぶん平滑化して返す。
    pub fn update(&mut self, samples: &[f32], channels: usize, frame: usize, dt: f32) -> &[f32; BANDS] {
        let ch = channels.max(1);
        let total = samples.len() / ch;
        let start = frame as isize - N as isize / 2;
        for i in 0..N {
            let f = start + i as isize;
            let v = if f >= 0 && (f as usize) < total {
                let base = f as usize * ch;
                samples[base..base + ch].iter().sum::<f32>() / ch as f32
            } else {
                0.0
            };
            self.input[i] = v * self.window[i];
        }
        let _ = self.fft.process(&mut self.input, &mut self.output);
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
