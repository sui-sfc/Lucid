//! テンポ推定とビートトラッキング。
//!
//! - テンポ: オンセット強度の自己相関を、120 BPM 付近を好む重み (対数正規) で評価する
//! - ビート: Ellis (2007) の動的計画法。「オンセットに乗ること」と「間隔が一定であること」の
//!   バランスを最大化するビート列を求める
//!
//! 参考: D. P. W. Ellis, "Beat Tracking by Dynamic Programming", J. New Music Research, 2007.

/// オンセット強度から BPM を推定する。戻り値は (BPM, 信頼度 0..1)。
pub fn estimate_tempo(env: &[f32], frame_rate: f32) -> (f32, f32) {
    let min_lag = (60.0 / 220.0 * frame_rate).floor() as usize;
    let max_lag = (60.0 / 50.0 * frame_rate).ceil() as usize;
    if env.len() < max_lag * 4 {
        return (120.0, 0.0);
    }
    let m = super::util::mean(env);
    let x: Vec<f32> = env.iter().map(|v| v - m).collect();
    let ac = |lag: usize| -> f32 {
        if lag >= x.len() {
            return 0.0;
        }
        x[..x.len() - lag].iter().zip(&x[lag..]).map(|(a, b)| a * b).sum::<f32>() / (x.len() - lag) as f32
    };
    let ac0 = ac(0).max(1e-9);

    let mut best = (min_lag, f32::MIN);
    let mut scores = Vec::new();
    for lag in min_lag..=max_lag {
        let bpm = 60.0 * frame_rate / lag as f32;
        let w = (-0.5 * ((bpm / 120.0).log2() / 0.9).powi(2)).exp();
        // 倍の周期にも山があるほど拍として確からしい
        let s = w * (ac(lag) + 0.5 * ac(lag * 2)) / ac0;
        scores.push(s);
        if s > best.1 {
            best = (lag, s);
        }
    }
    // 放物線補間で周期を小数精度にする
    let i = best.0 - min_lag;
    let mut lag = best.0 as f32;
    if i > 0 && i + 1 < scores.len() {
        let (a, b, c) = (scores[i - 1], scores[i], scores[i + 1]);
        let den = a - 2.0 * b + c;
        if den.abs() > 1e-9 {
            lag += (0.5 * (a - c) / den).clamp(-0.5, 0.5);
        }
    }
    let mean_s = super::util::mean(&scores).max(1e-9);
    let confidence = ((best.1 / mean_s - 1.0) / 3.0).clamp(0.0, 1.0);
    (60.0 * frame_rate / lag, confidence)
}

/// 動的計画法によるビートトラッキング。戻り値はビートのフレーム番号。
pub fn track_beats(env: &[f32], frame_rate: f32, bpm: f32) -> Vec<usize> {
    let n = env.len();
    let period = 60.0 * frame_rate / bpm;
    if n < (period * 4.0) as usize {
        return Vec::new();
    }
    // 標準偏差で割って、曲の音量にかかわらず同じ tightness が効くようにする
    let sd = {
        let m = super::util::mean(env);
        (env.iter().map(|v| (v - m).powi(2)).sum::<f32>() / n as f32).sqrt().max(1e-9)
    };
    let local: Vec<f32> = env.iter().map(|v| v / sd).collect();
    let tightness = 100.0;

    let mut score = local.clone();
    let mut back = vec![usize::MAX; n];
    let lo = (period / 2.0).round() as usize;
    let hi = (period * 2.0).round() as usize;
    for t in lo..n {
        let mut best = (f32::MIN, usize::MAX);
        for d in lo.max(1)..=hi.min(t) {
            let tau = t - d;
            let pen = -tightness * ((d as f32 / period).ln()).powi(2);
            let s = score[tau] + pen;
            if s > best.0 {
                best = (s, tau);
            }
        }
        if best.1 != usize::MAX && best.0 > 0.0 {
            score[t] = local[t] + best.0;
            back[t] = best.1;
        }
    }

    // 最後の 1 周期の中で、十分高いスコアを持つ最後の位置から遡る
    let tail_start = n.saturating_sub(period as usize + 1);
    let tail_max = score[tail_start..].iter().cloned().fold(f32::MIN, f32::max);
    let mut t = (tail_start..n).rev().find(|&i| score[i] >= 0.5 * tail_max).unwrap_or(n - 1);
    let mut beats = vec![t];
    while back[t] != usize::MAX {
        t = back[t];
        beats.push(t);
    }
    beats.reverse();
    // 曲頭・曲尾の無音部分に置かれた弱いビートは落とす
    let thr = 0.1 * super::util::mean(&beats.iter().map(|&b| env[b]).collect::<Vec<_>>());
    let first = beats.iter().position(|&b| env[b] > thr).unwrap_or(0);
    let last = beats.iter().rposition(|&b| env[b] > thr).unwrap_or(beats.len() - 1);
    beats[first..=last].to_vec()
}

/// 4/4 拍子を仮定して小節頭 (ダウンビート) の位相を決める。
/// 低音とオンセットが最も強く出る位相を小節頭とみなす。
pub fn downbeat_phase(beat_frames: &[usize], low: &[f32], env: &[f32]) -> usize {
    let mut acc = [0.0f32; 4];
    for (i, &b) in beat_frames.iter().enumerate() {
        acc[i % 4] += low.get(b).copied().unwrap_or(0.0) + env.get(b).copied().unwrap_or(0.0);
    }
    (0..4).max_by(|&a, &b| acc[a].total_cmp(&acc[b])).unwrap_or(0)
}
