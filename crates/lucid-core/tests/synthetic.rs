//! 合成した「曲」で解析結果を検証する。
//! 120 BPM・C メジャー、静かなイントロ → ヴァース → 大きなサビ、という構成。

use lucid_core::analysis::analyze;
use lucid_core::decode::{DecodedAudio, TrackMeta};
use lucid_core::score::Mode;

const SR: u32 = 44100;

fn tone(f: f32, t: f32) -> f32 {
    (std::f32::consts::TAU * f * t).sin()
}

/// (区間の長さ[小節], 音量, ドラムの有無, ハイハットの有無)
fn synth_song() -> Vec<f32> {
    let bpm = 120.0;
    let beat = 60.0 / bpm;
    let bar = beat * 4.0;
    // C, Am, F, G (各 1 小節)
    let progression: [[f32; 3]; 4] = [
        [261.63, 329.63, 392.00],
        [220.00, 261.63, 329.63],
        [174.61, 220.00, 261.63],
        [196.00, 246.94, 293.66],
    ];
    let parts = [(8, 0.15, false, false), (16, 0.35, true, false), (16, 0.9, true, true), (8, 0.35, true, false)];
    let mut out = Vec::new();
    let mut t0 = 0.0f32;
    let mut seed = 1u32;
    for (bars, vol, drums, hats) in parts {
        let n = (bars as f32 * bar * SR as f32) as usize;
        for i in 0..n {
            let t = i as f32 / SR as f32;
            let abs_t = t0 + t;
            let chord = progression[((abs_t / bar) as usize) % 4];
            let mut s: f32 = chord.iter().map(|&f| tone(f, abs_t) + 0.3 * tone(f * 2.0, abs_t)).sum::<f32>() * 0.12;
            let bt = abs_t % beat;
            if drums {
                s += 0.9 * (-bt * 30.0).exp() * tone(55.0 + 60.0 * (-bt * 40.0).exp(), bt);
            }
            if hats {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 9) as f32 / (1u32 << 23) as f32 * 2.0 - 1.0;
                let ht = abs_t % (beat / 2.0);
                s += 0.25 * (-ht * 80.0).exp() * noise;
            }
            out.push(s * vol);
        }
        t0 += n as f32 / SR as f32;
    }
    out
}

#[test]
fn analyzes_synthetic_song() {
    let samples = synth_song();
    let audio = DecodedAudio { sample_rate: SR, channels: 1, samples, meta: TrackMeta::default() };
    let m = analyze(&audio, |_| {});

    println!("bpm={} key={} sections={:?}", m.bpm, m.key.name(), m.sections.iter().map(|s| (s.start, s.kind)).collect::<Vec<_>>());
    // テンポ: 120 (倍・半分の取り違えは許さない)
    assert!((m.bpm - 120.0).abs() < 3.0, "bpm = {}", m.bpm);
    // キー: C メジャー (相対調の A マイナーとの取り違えは許容)
    let ok = (m.key.tonic == 0 && m.key.mode == Mode::Major) || (m.key.tonic == 9 && m.key.mode == Mode::Minor);
    assert!(ok, "key = {}", m.key.name());
    // ビートは ~0.5 秒間隔
    let gaps: Vec<f64> = m.beats.windows(2).map(|w| w[1].t - w[0].t).collect();
    let median = { let mut g = gaps.clone(); g.sort_by(|a, b| a.total_cmp(b)); g[g.len() / 2] };
    assert!((median - 0.5).abs() < 0.03, "beat gap = {median}");
    // サビ (32〜64 秒付近) が Climax と判定される
    let climax = m.sections.iter().find(|s| s.kind.is_peak()).expect("climax がない");
    assert!((climax.start - 48.0).abs() < 4.0, "climax start = {}", climax.start);
    // コードは C, Am, F, G のいずれか
    let names: Vec<String> = m.chords.iter().map(|c| c.name()).collect();
    let good = names.iter().filter(|n| ["C", "Am", "F", "G"].contains(&n.as_str())).count();
    assert!(good as f32 / names.len() as f32 > 0.7, "chords = {names:?}");

    // 深掘り解析 (HPSS・打楽器分類・拡張エンベロープ・サマリ)
    assert!(m.summary.percussiveness > 0.1, "percussiveness = {}", m.summary.percussiveness);
    assert!(m.summary.dynamic_range > 0.2, "dynamic_range = {}", m.summary.dynamic_range);
    assert!(m.onsets.iter().any(|o| o.kind == lucid_core::score::OnsetKind::Kick), "Kick が検出されるはず");
    assert_eq!(m.envelope.sub_bass.len(), m.envelope.energy.len());
    assert_eq!(m.envelope.tension.len(), m.envelope.energy.len());
    assert_eq!(m.envelope.noisiness.len(), m.envelope.energy.len());
    assert_eq!(m.envelope.vocal.len(), m.envelope.energy.len());
    assert_eq!(m.envelope.pitch.len(), m.envelope.energy.len());
}

#[test]
fn detects_last_chorus_modulation() {
    // 120 BPM: 前半 16 小節は C メジャー、後半 16 小節は D メジャー (+2 半音転調、ラスサビ想定)
    let bpm = 120.0;
    let beat = 60.0 / bpm;
    let bar = beat * 4.0;
    let prog_c: [[f32; 3]; 4] = [
        [261.63, 329.63, 392.00], // C
        [174.61, 220.00, 261.63], // F
        [196.00, 246.94, 293.66], // G
        [261.63, 329.63, 392.00], // C
    ];
    let shift = 2.0f32.powf(2.0 / 12.0); // +2 半音 (D メジャー)
    let prog_d: [[f32; 3]; 4] = prog_c.map(|c| c.map(|f| f * shift));
    let mut out = Vec::new();
    let mut t0 = 0.0f32;
    for (prog, vol) in [(prog_c, 0.35f32), (prog_d, 0.85f32)] {
        let n = (16.0 * bar * SR as f32) as usize;
        for i in 0..n {
            let abs_t = t0 + i as f32 / SR as f32;
            let chord = prog[((abs_t / bar) as usize) % 4];
            let mut s: f32 = chord.iter().map(|&f| tone(f, abs_t) + 0.3 * tone(f * 2.0, abs_t)).sum::<f32>() * 0.14;
            let bt = abs_t % beat;
            s += 0.8 * (-bt * 30.0).exp() * tone(55.0 + 60.0 * (-bt * 40.0).exp(), bt);
            out.push(s * vol);
        }
        t0 += n as f32 / SR as f32;
    }
    let audio = DecodedAudio { sample_rate: SR, channels: 1, samples: out, meta: TrackMeta::default() };
    let m = analyze(&audio, |_| {});
    assert!(
        m.modulations.iter().any(|md| md.semitones == 2),
        "modulations = {:?}",
        m.modulations
    );
}

#[test]
fn analyzes_fast_anime_op_royal_road() {
    // 174 BPM 高速アニソン OP: 王道進行 (FM7 -> G7 -> Em7 -> Am)
    let bpm = 174.0;
    let beat = 60.0 / bpm;
    let bar = beat * 4.0;
    let prog: [&[f32]; 4] = [
        &[174.61, 220.00, 261.63, 329.63], // FM7
        &[196.00, 246.94, 293.66, 349.23], // G7
        &[164.81, 196.00, 246.94, 293.66], // Em7
        &[220.00, 261.63, 329.63],         // Am
    ];
    let bars = 16;
    let n = (bars as f32 * bar * SR as f32) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SR as f32;
        let chord = prog[((t / bar) as usize) % 4];
        let mut s: f32 = chord.iter().map(|&f| tone(f, t) + 0.25 * tone(f * 2.0, t)).sum::<f32>() * 0.11;
        let bt = t % beat;
        let beat_in_bar = ((t / beat) as usize) % 4;
        // 1・3 拍キック (強め)、2・4 拍軽め
        let amp = if beat_in_bar == 0 { 1.0 } else if beat_in_bar == 2 { 0.75 } else { 0.45 };
        s += amp * 0.75 * (-bt * 35.0).exp() * tone(58.0 + 55.0 * (-bt * 45.0).exp(), bt);
        out.push(s * 0.8);
    }
    let audio = DecodedAudio { sample_rate: SR, channels: 1, samples: out, meta: TrackMeta::default() };
    let m = analyze(&audio, |_| {});
    // 高速アニソンテンポ (174 BPM 付近)。全拍にキックがあり 1・3 拍が強いこの合成音は 87 BPM の
    // ハーフタイムとも聞けるので、学習済みモデル (Beat This!) はそちらを選ぶ。どちらも許す
    let ok = |b: f32| (m.bpm - b).abs() < b * 0.026;
    assert!(ok(174.0) || (cfg!(feature = "ml") && ok(87.0)), "bpm = {}", m.bpm);
    assert_eq!(m.beats_per_bar, 4, "beats_per_bar = {}", m.beats_per_bar);
    assert!(
        m.summary.progressions.iter().any(|p| p.contains("王道進行")),
        "progressions = {:?}, chords = {:?}",
        m.summary.progressions,
        m.chords.iter().map(|c| c.name()).collect::<Vec<_>>()
    );
}

#[test]
fn analyzes_waltz_triple_meter() {
    // 108 BPM 3/4 拍子ワルツ (1 拍目が強い低音、2・3 拍目が軽い和音)
    let bpm = 108.0;
    let beat = 60.0 / bpm;
    let bar = beat * 3.0;
    let bars = 16;
    let n = (bars as f32 * bar * SR as f32) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SR as f32;
        let bt = t % beat;
        let beat_in_bar = ((t / beat) as usize) % 3;
        let s = if beat_in_bar == 0 {
            0.9 * (-bt * 16.0).exp() * (tone(65.41, t) + 0.5 * tone(130.81, t))
        } else {
            0.3 * (-bt * 24.0).exp() * (tone(261.63, t) + tone(329.63, t) + tone(392.00, t)) * 0.35
        };
        out.push(s);
    }
    let audio = DecodedAudio { sample_rate: SR, channels: 1, samples: out, meta: TrackMeta::default() };
    let m = analyze(&audio, |_| {});
    assert_eq!(m.beats_per_bar, 3, "bpm = {}, beats_per_bar = {}", m.bpm, m.beats_per_bar);
}

#[test]
fn analyzes_detuned_a442_song() {
    // A4 = 442Hz (+0.45% ≒ +8 セント) の楽曲でもキー・コードが正確に推定されることを確認
    let ratio = 442.0 / 440.0;
    let bpm = 120.0;
    let beat = 60.0 / bpm;
    let bar = beat * 4.0;
    let progression: [[f32; 3]; 4] = [
        [261.63 * ratio, 329.63 * ratio, 392.00 * ratio], // C
        [220.00 * ratio, 261.63 * ratio, 329.63 * ratio], // Am
        [174.61 * ratio, 220.00 * ratio, 261.63 * ratio], // F
        [196.00 * ratio, 246.94 * ratio, 293.66 * ratio], // G
    ];
    let n = (16.0 * bar * SR as f32) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SR as f32;
        let chord = progression[((t / bar) as usize) % 4];
        let mut s: f32 = chord.iter().map(|&f| tone(f, t) + 0.3 * tone(f * 2.0, t)).sum::<f32>() * 0.14;
        let bt = t % beat;
        s += 0.7 * (-bt * 30.0).exp() * tone(55.0 + 50.0 * (-bt * 40.0).exp(), bt);
        out.push(s * 0.7);
    }
    let audio = DecodedAudio { sample_rate: SR, channels: 1, samples: out, meta: TrackMeta::default() };
    let m = analyze(&audio, |_| {});
    let ok = (m.key.tonic == 0 && m.key.mode == Mode::Major) || (m.key.tonic == 9 && m.key.mode == Mode::Minor);
    assert!(ok, "A=442Hz key = {}", m.key.name());
    let names: Vec<String> = m.chords.iter().map(|c| c.name()).collect();
    let good = names.iter().filter(|n| ["C", "Am", "F", "G"].contains(&n.as_str())).count();
    assert!(good as f32 / names.len().max(1) as f32 > 0.7, "A=442Hz chords = {names:?}");
}
