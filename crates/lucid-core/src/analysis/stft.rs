//! 短時間フーリエ変換 (STFT)。以降のすべての特徴量の土台になる。

use realfft::RealFftPlanner;

/// 振幅スペクトログラム。`mag[frame * bins + bin]` の行優先で格納する。
pub struct Spectrogram {
    pub sr: f32,
    pub n_fft: usize,
    pub hop: usize,
    pub frames: usize,
    pub bins: usize,
    pub mag: Vec<f32>,
}

impl Spectrogram {
    pub fn frame(&self, i: usize) -> &[f32] {
        &self.mag[i * self.bins..(i + 1) * self.bins]
    }
    /// 1 秒あたりのフレーム数
    pub fn frame_rate(&self) -> f32 {
        self.sr / self.hop as f32
    }
    pub fn bin_freq(&self, k: usize) -> f32 {
        k as f32 * self.sr / self.n_fft as f32
    }
    /// 周波数 (Hz) に対応するビン番号
    pub fn freq_bin(&self, hz: f32) -> usize {
        ((hz * self.n_fft as f32 / self.sr).round() as usize).min(self.bins - 1)
    }
}

pub fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
        .collect()
}

/// フレーム i の中心が時刻 i*hop/sr に来るよう、両端をゼロ埋めして変換する。
pub fn stft(x: &[f32], sr: f32, n_fft: usize, hop: usize) -> Spectrogram {
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n_fft);
    let win = hann(n_fft);
    let bins = n_fft / 2 + 1;
    let frames = x.len() / hop + 1;
    let mut mag = Vec::with_capacity(frames * bins);

    let mut input = fft.make_input_vec();
    let mut output = fft.make_output_vec();
    let half = (n_fft / 2) as isize;
    for f in 0..frames {
        let start = (f * hop) as isize - half;
        for (i, v) in input.iter_mut().enumerate() {
            let idx = start + i as isize;
            *v = if idx >= 0 && (idx as usize) < x.len() { x[idx as usize] * win[i] } else { 0.0 };
        }
        fft.process(&mut input, &mut output).expect("FFT の長さが一致しない");
        mag.extend(output.iter().map(|c| c.norm()));
    }
    Spectrogram { sr, n_fft, hop, frames, bins, mag }
}
