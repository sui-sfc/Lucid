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
        // アニソン・ロック・EDM の高速帯 (150..195 BPM) も自然に捉えられるよう中心を 132 BPM に置く
        let w = (-0.5 * ((bpm / 132.0).log2() / 0.95).powi(2)).exp();
        // 倍の周期にも山があるほど拍として確からしい
        let s = w * (ac(lag) + 0.5 * ac(lag * 2)) / ac0;
        scores.push(s);
        if s > best.1 {
            best = (lag, s);
        }
    }
    // オクターブ半分誤認の補正: 70..105 BPM が選ばれた場合でも、半分のラグ (140..210 BPM) に
    // 十分強い自己相関ピークがあれば (1・3拍キック / 2・4拍スネア型の高速アニソン等)、倍テンポを採用する
    let best_bpm = 60.0 * frame_rate / best.0 as f32;
    if (68.0..=105.0).contains(&best_bpm) {
        let half_center = best.0 / 2;
        if half_center >= min_lag {
            let lo = half_center.saturating_sub(2).max(min_lag);
            let hi = (half_center + 2).min(max_lag);
            let half_best = (lo..=hi).max_by(|&a, &b| ac(a).total_cmp(&ac(b))).unwrap_or(half_center);
            if ac(half_best) >= 0.58 * ac(best.0) {
                best = (half_best, scores[half_best - min_lag]);
            }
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

/// 拍子 (3/4 または 4/4) と小節頭 (ダウンビート) の位相を同時に推定する。
/// 低音＋オンセット強度に、拍間の和声変化 (コードチェンジは小節頭で起きやすい) を加えて判定する。
pub fn estimate_meter_and_phase_with_harmony(
    beat_frames: &[usize],
    low: &[f32],
    env: &[f32],
    chroma: Option<&[[f32; 12]]>,
) -> (u8, usize) {
    if beat_frames.len() < 12 {
        return (4, downbeat_phase(beat_frames, low, env));
    }
    // 拍間の和声変化 (前の拍と今の拍の平均クロマのコサイン距離)
    let harm_change: Vec<f32> = match chroma {
        Some(ch) if !ch.is_empty() => {
            let beat_chroma: Vec<[f32; 12]> = beat_frames
                .windows(2)
                .map(|w| {
                    let a = w[0].min(ch.len());
                    let b = w[1].min(ch.len()).max(a);
                    let mut acc = [0.0f32; 12];
                    for row in &ch[a..b] {
                        for k in 0..12 {
                            acc[k] += row[k];
                        }
                    }
                    acc
                })
                .collect();
            (0..beat_frames.len())
                .map(|i| {
                    if i == 0 || i >= beat_chroma.len() {
                        0.0
                    } else {
                        (1.0 - super::util::cosine(&beat_chroma[i - 1], &beat_chroma[i])).clamp(0.0, 1.0)
                    }
                })
                .collect()
        }
        _ => vec![0.0; beat_frames.len()],
    };
    let accents: Vec<f32> = beat_frames
        .iter()
        .enumerate()
        .map(|(i, &b)| low.get(b).copied().unwrap_or(0.0) + 1.2 * env.get(b).copied().unwrap_or(0.0) + 1.35 * harm_change[i])
        .collect();

    let eval = |m: usize| -> (usize, f32) {
        let mut sums = vec![0.0f32; m];
        let mut cnts = vec![0usize; m];
        for (i, &a) in accents.iter().enumerate() {
            sums[i % m] += a;
            cnts[i % m] += 1;
        }
        let means: Vec<f32> = sums.iter().zip(&cnts).map(|(&s, &c)| s / c.max(1) as f32).collect();
        let (best_i, best_v) = means
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, &v)| (i, v))
            .unwrap_or((0, 0.0));
        let other = (means.iter().sum::<f32>() - best_v) / (m - 1).max(1) as f32;
        let all = means.iter().sum::<f32>() / m as f32;
        let contrast = (best_v - other) / (all + 1e-6);
        (best_i, contrast)
    };

    let (p4, c4) = eval(4);
    let (p3, c3) = eval(3);
    // ポップス・アニソン・EDM の多くは 4/4 なので、3 拍子が明確に強いときだけ 3/4 を選ぶ
    if c3 > 0.14 && c3 > c4 * 1.28 {
        (3, p3)
    } else {
        (4, p4)
    }
}

/// 拍子 (3/4 または 4/4) と小節頭 (ダウンビート) の位相を同時に推定する (クロマなし互換ラッパー)。
pub fn estimate_meter_and_phase(beat_frames: &[usize], low: &[f32], env: &[f32]) -> (u8, usize) {
    estimate_meter_and_phase_with_harmony(beat_frames, low, env, None)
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
