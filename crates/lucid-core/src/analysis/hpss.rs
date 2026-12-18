//! Harmonic-Percussive Source Separation (HPSS) と深掘りスペクトル特徴量。
//!
//! スペクトログラムを時間方向 (持続音 = ハーモニック) と周波数方向 (瞬間音 = パーカッシブ) の
//! メディアンフィルタで分離し (Fitzgerald 2010)、次の特徴量を取り出す:
//! - ハーモニック専用スペクトログラム: ドラムの干渉を除いた高精度なクロマ・コード・キー推定用
//! - パーカッシブ強度 / キック・スネア・ハイハット帯域の打撃エンベロープ
//! - ボーカル・主旋律帯域の存在感 (`vocal`) と旋律の高さ (`pitch`)
//! - スペクトル平坦度 (`noisiness`): 歪みギター・シンセノイズ・クラップ・ハイハット等のノイズ感
//!
//! 9 要素ソーティングネットワーク + 間引き窓を使うことで、4 分の曲でも数十 ms で処理できる。

use super::stft::Spectrogram;
use super::util::{moving_average, normalize_max};
use crate::score::OnsetKind;

/// HPSS による分離結果と拡張フレーム特徴量。
pub struct DeepFrameFeatures {
    /// ハーモニック成分のみのスペクトログラム (クロマ推定に渡す)
    pub harmonic_spec: Spectrogram,
    /// パーカッシブ成分のエネルギー (0..1 に正規化前の生値)
    pub percussive_rms: Vec<f32>,
    /// ハーモニック成分のエネルギー (生値)
    pub harmonic_rms: Vec<f32>,
    /// サブベース (20..100 Hz)
    pub sub_bass: Vec<f32>,
    /// キック打撃強度 (35..150 Hz のパーカッシブ立ち上がり, 0..1)
    pub kick_env: Vec<f32>,
    /// スネア/クラップ打撃強度 (200..2500 Hz のパーカッシブ立ち上がり, 0..1)
    pub snare_env: Vec<f32>,
    /// ハイハット/シンバル打撃強度 (4500..10000 Hz のパーカッシブ立ち上がり, 0..1)
    pub hihat_env: Vec<f32>,
    /// パーカッシブ由来の総合オンセット強度 (0..1)
    pub perc_onset: Vec<f32>,
    /// ボーカル・主旋律帯域 (300..3400 Hz) のハーモニック存在感 (生値)
    pub vocal: Vec<f32>,
    /// スペクトル平坦度 (0 = 純音・和音, 1 = ホワイトノイズ・歪み)
    pub noisiness: Vec<f32>,
    /// 主旋律の推定ピッチ高さ (0..1, 150..1200 Hz を対数マップ)
    pub pitch: Vec<f32>,
}

/// 9 要素の中央値 (ソーティングネットワーク、分岐最小)。
#[inline]
fn median9(mut v: [f32; 9]) -> f32 {
    macro_rules! swap {
        ($a:expr, $b:expr) => {
            if v[$a] > v[$b] {
                v.swap($a, $b);
            }
        };
    }
    swap!(1, 2);
    swap!(4, 5);
    swap!(7, 8);
    swap!(0, 1);
    swap!(3, 4);
    swap!(6, 7);
    swap!(1, 2);
    swap!(4, 5);
    swap!(7, 8);
    swap!(0, 3);
    swap!(5, 8);
    swap!(4, 7);
    swap!(3, 6);
    swap!(1, 4);
    swap!(2, 5);
    swap!(4, 7);
    swap!(4, 2);
    swap!(6, 4);
    swap!(4, 2);
    v[4]
}

/// スペクトログラムを HPSS 分離し、打楽器・旋律・ノイズ感の特徴量を抽出する。
pub fn analyze_deep(spec: &Spectrogram) -> DeepFrameFeatures {
    let n = spec.frames;
    let bins = spec.bins;
    let max_bin = spec.freq_bin(9500.0).min(bins);

    // ステップ 2 で ±8 フレーム (約 0.19 秒) / ±8 ビン (約 170 Hz) をカバーする
    let mut harm_mag = vec![0.0f32; n * bins];
    let mut perc_mag = vec![0.0f32; n * bins];

    for f in 0..n {
        let row = f * bins;
        let cur = spec.frame(f);
        // 時間方向の 9 行オフセットを行ループ外で前計算
        let mut t_rows = [0usize; 9];
        for (j, slot) in t_rows.iter_mut().enumerate() {
            let off = (j as isize - 4) * 2;
            let fi = (f as isize + off).clamp(0, (n - 1) as isize) as usize;
            *slot = fi * bins;
        }
        let interior_lo = 8.min(max_bin);
        let interior_hi = max_bin.saturating_sub(8).max(interior_lo);
        let process_bin = |k: usize, fv: [f32; 9], harm_out: &mut [f32], perc_out: &mut [f32]| {
            let tv = [
                spec.mag[t_rows[0] + k],
                spec.mag[t_rows[1] + k],
                spec.mag[t_rows[2] + k],
                spec.mag[t_rows[3] + k],
                spec.mag[t_rows[4] + k],
                spec.mag[t_rows[5] + k],
                spec.mag[t_rows[6] + k],
                spec.mag[t_rows[7] + k],
                spec.mag[t_rows[8] + k],
            ];
            let h = median9(tv);
            let p = median9(fv);
            let h2 = h * h;
            let p2 = p * p;
            let inv_den = 1.0 / (h2 + p2 + 1e-12);
            let m = cur[k];
            harm_out[k] = m * (h2 * inv_den);
            perc_out[k] = m * (p2 * inv_den);
        };
        let harm_row = &mut harm_mag[row..row + bins];
        let perc_row = &mut perc_mag[row..row + bins];
        // 周波数端 (左)
        for k in 0..interior_lo {
            let mut fv = [0.0f32; 9];
            for (j, slot) in fv.iter_mut().enumerate() {
                let ki = (k as isize + (j as isize - 4) * 2).clamp(0, (max_bin - 1) as isize) as usize;
                *slot = cur[ki];
            }
            process_bin(k, fv, harm_row, perc_row);
        }
        // 中央帯域 (クランプ分岐なし)
        for k in interior_lo..interior_hi {
            let fv = [cur[k - 8], cur[k - 6], cur[k - 4], cur[k - 2], cur[k], cur[k + 2], cur[k + 4], cur[k + 6], cur[k + 8]];
            process_bin(k, fv, harm_row, perc_row);
        }
        // 周波数端 (右)
        for k in interior_hi..max_bin {
            let mut fv = [0.0f32; 9];
            for (j, slot) in fv.iter_mut().enumerate() {
                let ki = (k as isize + (j as isize - 4) * 2).clamp(0, (max_bin - 1) as isize) as usize;
                *slot = cur[ki];
            }
            process_bin(k, fv, harm_row, perc_row);
        }
        // 高域端 (9.5kHz 以上) はそのままパーカッシブ寄りとして扱う
        for k in max_bin..bins {
            let m = cur[k];
            harm_row[k] = m * 0.25;
            perc_row[k] = m * 0.75;
        }
    }

    let b_sub_lo = spec.freq_bin(20.0).max(1);
    let b_sub_hi = spec.freq_bin(100.0).max(b_sub_lo + 1);
    let b_kick_lo = spec.freq_bin(35.0).max(1);
    let b_kick_hi = spec.freq_bin(150.0).max(b_kick_lo + 1);
    let b_snare_lo = spec.freq_bin(200.0);
    let b_snare_hi = spec.freq_bin(2500.0).max(b_snare_lo + 1);
    let b_hat_lo = spec.freq_bin(4500.0);
    let b_hat_hi = spec.freq_bin(10000.0).min(bins).max(b_hat_lo + 1);
    let b_voc_lo = spec.freq_bin(300.0);
    let b_voc_hi = spec.freq_bin(3400.0).max(b_voc_lo + 1);
    let b_flat_lo = spec.freq_bin(200.0);
    let b_flat_hi = spec.freq_bin(8000.0).min(bins).max(b_flat_lo + 1);
    let b_pitch_lo = spec.freq_bin(150.0).max(1);
    let b_pitch_hi = spec.freq_bin(1200.0).min(bins / 3).max(b_pitch_lo + 1);

    let mut percussive_rms = Vec::with_capacity(n);
    let mut harmonic_rms = Vec::with_capacity(n);
    let mut sub_bass = Vec::with_capacity(n);
    let mut kick_flux = Vec::with_capacity(n);
    let mut snare_flux = Vec::with_capacity(n);
    let mut hihat_flux = Vec::with_capacity(n);
    let mut perc_flux = Vec::with_capacity(n);
    let mut vocal = Vec::with_capacity(n);
    let mut noisiness = Vec::with_capacity(n);
    let mut pitch = Vec::with_capacity(n);

    let band_rms = |m: &[f32], a: usize, b: usize| -> f32 {
        m[a..b].iter().map(|v| v * v).sum::<f32>().sqrt()
    };

    let mut prev_perc = vec![0.0f32; bins];
    let mut smooth_pitch = 0.5f32;
    let log_lo = 150.0f32.ln();
    let log_span = (1200.0f32.ln() - log_lo).max(1e-6);

    for f in 0..n {
        let row = f * bins;
        let h = &harm_mag[row..row + bins];
        let p = &perc_mag[row..row + bins];
        let full = spec.frame(f);

        let h_rms = band_rms(h, 1, bins);
        let p_rms = band_rms(p, 1, bins);
        harmonic_rms.push(h_rms);
        percussive_rms.push(p_rms);
        sub_bass.push(band_rms(full, b_sub_lo, b_sub_hi));

        // ボーカル帯域のハーモニック集中度
        let voc_e = band_rms(h, b_voc_lo, b_voc_hi);
        let voc_ratio = voc_e / (h_rms + 1e-6);
        vocal.push(voc_e * (0.4 + 0.6 * voc_ratio));

        // スペクトル平坦度 (Wiener entropy): 幾何平均 / 算術平均
        let flat_slice = &full[b_flat_lo..b_flat_hi];
        let count = flat_slice.len().max(1) as f32;
        let mut log_sum = 0.0f32;
        let mut lin_sum = 0.0f32;
        for &v in flat_slice {
            let x = v + 1e-6;
            log_sum += x.ln();
            lin_sum += x;
        }
        let geom = (log_sum / count).exp();
        let arith = (lin_sum / count).max(1e-6);
        // 聴感に近づけるため sqrt でコントラストを広げる
        noisiness.push((geom / arith).clamp(0.0, 1.0).sqrt());

        // 主旋律のピッチ高さ (簡易 Harmonic Product Spectrum: h[k] * h[2k] * h[3k])
        let mut best_k = b_pitch_lo;
        let mut best_score = 0.0f32;
        for k in b_pitch_lo..b_pitch_hi {
            let h1 = h[k];
            let h2 = h.get(k * 2).copied().unwrap_or(0.0);
            let h3 = h.get(k * 3).copied().unwrap_or(0.0);
            let s = h1 * (0.5 + h2) * (0.5 + h3);
            if s > best_score {
                best_score = s;
                best_k = k;
            }
        }
        if best_score > 1e-4 {
            let hz = spec.bin_freq(best_k).clamp(150.0, 1200.0);
            let target = ((hz.ln() - log_lo) / log_span).clamp(0.0, 1.0);
            smooth_pitch = smooth_pitch * 0.78 + target * 0.22;
        } else {
            smooth_pitch = smooth_pitch * 0.96 + 0.5 * 0.04;
        }
        pitch.push(smooth_pitch);

        // パーカッシブの帯域別スペクトルフラックス
        let (mut kf, mut sf, mut hf, mut tf) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for (k, &v) in p.iter().enumerate() {
            let l = (1.0 + 100.0 * v).ln();
            let d = (l - prev_perc[k]).max(0.0);
            prev_perc[k] = l;
            if f == 0 || d <= 0.0 {
                continue;
            }
            tf += d;
            if k >= b_kick_lo && k < b_kick_hi {
                kf += d;
            } else if k >= b_snare_lo && k < b_snare_hi {
                sf += d;
            } else if k >= b_hat_lo && k < b_hat_hi {
                hf += d;
            }
        }
        kick_flux.push(kf);
        snare_flux.push(sf);
        hihat_flux.push(hf);
        perc_flux.push(tf);
    }

    let win = (0.25 * spec.frame_rate()) as usize | 1;
    let flux_env = |flux: &[f32]| -> Vec<f32> {
        let avg = moving_average(flux, win);
        let mut env: Vec<f32> = flux.iter().zip(&avg).map(|(f, a)| (f - a).max(0.0)).collect();
        normalize_max(&mut env);
        env
    };

    let kick_env = flux_env(&kick_flux);
    let snare_env = flux_env(&snare_flux);
    let hihat_env = flux_env(&hihat_flux);
    let perc_onset = flux_env(&perc_flux);

    let harmonic_spec = Spectrogram {
        sr: spec.sr,
        n_fft: spec.n_fft,
        hop: spec.hop,
        frames: n,
        bins,
        mag: harm_mag,
    };

    DeepFrameFeatures {
        harmonic_spec,
        percussive_rms,
        harmonic_rms,
        sub_bass,
        kick_env,
        snare_env,
        hihat_env,
        perc_onset,
        vocal,
        noisiness,
        pitch,
    }
}

/// オンセットのフレーム位置から打撃の種類 (Kick / Snare / HiHat / Tonal) を分類する。
pub fn classify_onset(frame: usize, kick: &[f32], snare: &[f32], hihat: &[f32]) -> OnsetKind {
    let peak = |v: &[f32]| -> f32 {
        let lo = frame.saturating_sub(1);
        let hi = (frame + 2).min(v.len());
        v[lo..hi].iter().cloned().fold(0.0f32, f32::max)
    };
    let k = peak(kick);
    let s = peak(snare);
    let h = peak(hihat);
    let best = k.max(s).max(h);
    if best < 0.12 {
        OnsetKind::Tonal
    } else if k >= s * 0.95 && k >= h {
        OnsetKind::Kick
    } else if s >= h * 0.9 {
        OnsetKind::Snare
    } else {
        OnsetKind::HiHat
    }
}
