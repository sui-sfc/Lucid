//! 拍推定の精度比較: 従来の DSP 推定と Beat This! を、正解付きの音源で比べる。
//!
//! `cargo run --release --example beat_eval -- <音声> <正解.beats> [<音声> <正解.beats> ...]`
//! 正解は 1 行 1 拍の「時刻 [小節内の拍番号]」形式 (Ballroom / GTZAN / Hainsworth 等の .beats)。
//! 拍番号がある行の 1 を小節頭として小節頭の精度も出す。指標は MIR で標準の F 値 (許容 ±70ms)。

use lucid_core::analysis::analyze_with;
use lucid_core::decode::decode_file;
use std::path::Path;
use std::time::Instant;

fn f_measure(est: &[f64], refs: &[f64]) -> f64 {
    if est.is_empty() || refs.is_empty() {
        return 0.0;
    }
    let mut used = vec![false; est.len()];
    let mut hit = 0usize;
    for &r in refs {
        if let Some(i) = (0..est.len()).find(|&i| !used[i] && (est[i] - r).abs() <= 0.07) {
            used[i] = true;
            hit += 1;
        }
    }
    let (p, r) = (hit as f64 / est.len() as f64, hit as f64 / refs.len() as f64);
    if p + r == 0.0 { 0.0 } else { 2.0 * p * r / (p + r) }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    println!("| 曲 | 長さ | 拍F (DSP) | 拍F (AI) | 小節頭F (DSP) | 小節頭F (AI) | BPM 正解/DSP/AI | 解析秒 DSP/AI |");
    println!("|---|---|---|---|---|---|---|---|");
    for pair in args.chunks(2) {
        let audio = decode_file(Path::new(&pair[0]))?;
        let text = std::fs::read_to_string(&pair[1])?;
        let rows: Vec<(f64, Option<u32>)> = text
            .lines()
            .filter_map(|l| {
                let mut it = l.split_whitespace();
                let t = it.next()?.parse().ok()?;
                Some((t, it.next().and_then(|p| p.split('.').next_back()?.parse().ok())))
            })
            .collect();
        // 解析の外側 (5 秒以降) だけで比べる慣習は使わず全区間で比較する
        let ref_beats: Vec<f64> = rows.iter().map(|r| r.0).collect();
        let ref_down: Vec<f64> = rows.iter().filter(|r| r.1 == Some(1)).map(|r| r.0).collect();
        let mut ibi: Vec<f64> = ref_beats.windows(2).map(|w| w[1] - w[0]).collect();
        ibi.sort_by(|a, b| a.total_cmp(b));
        let ref_bpm = 60.0 / ibi[ibi.len() / 2];
        let mut cells = Vec::new();
        for ml in [false, true] {
            let t0 = Instant::now();
            let m = analyze_with(&audio, ml, |_| {});
            let secs = t0.elapsed().as_secs_f64();
            let beats: Vec<f64> = m.beats.iter().map(|b| b.t).collect();
            let down: Vec<f64> = m.beats.iter().filter(|b| b.downbeat).map(|b| b.t).collect();
            let fd = if ref_down.is_empty() { f64::NAN } else { f_measure(&down, &ref_down) };
            cells.push((f_measure(&beats, &ref_beats), fd, m.bpm, secs));
        }
        let name = Path::new(&pair[0]).file_stem().unwrap().to_string_lossy();
        let (d, a) = (cells[0], cells[1]);
        let fmt = |v: f64| if v.is_nan() { "-".to_string() } else { format!("{v:.3}") };
        println!(
            "| {name} | {:.0}s | {:.3} | {:.3} | {} | {} | {ref_bpm:.1}/{:.1}/{:.1} | {:.1}/{:.1} |",
            audio.duration(), d.0, a.0, fmt(d.1), fmt(a.1), d.2, a.2, d.3, a.3
        );
    }
    Ok(())
}
