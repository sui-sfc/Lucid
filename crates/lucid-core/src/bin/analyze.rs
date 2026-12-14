//! 解析だけを行い、Visual Score の要約 (と JSON) を出力する CLI。
//! 解析アルゴリズムの調整や、ウィンドウを出せない環境での確認に使う。
//!
//! 使い方: lucid-analyze <音声ファイル> [--json 出力先.json] [--offline]

use lucid_core::{BuildOptions, Progress, build};
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.iter().find(|a| !a.starts_with("--")).map(PathBuf::from);
    let Some(path) = path else {
        eprintln!("使い方: lucid-analyze <音声ファイル> [--json out.json] [--offline]");
        std::process::exit(2);
    };
    let json_out = args.iter().position(|a| a == "--json").and_then(|i| args.get(i + 1)).map(PathBuf::from);
    let opts = BuildOptions { offline: args.iter().any(|a| a == "--offline") };

    let t0 = std::time::Instant::now();
    let (_, score) = build(&path, &opts, |p| {
        if let Progress::Analyzing(s) | Progress::Lyrics(s) = p {
            eprintln!("  … {s}");
        }
    })?;
    let m = &score.music;
    println!("曲名     : {:?} / {:?}", score.meta.title, score.meta.artist);
    println!("長さ     : {:.1} 秒 (解析 {:.2} 秒)", m.duration, t0.elapsed().as_secs_f32());
    println!("テンポ   : {:.1} BPM (信頼度 {:.2})", m.bpm, m.tempo_confidence);
    println!("キー     : {} (信頼度 {:.2})", m.key.name(), m.key.confidence);
    println!("ビート   : {} 個 / オンセット {} 個 / コード {} 個", m.beats.len(), m.onsets.len(), m.chords.len());
    println!("ムード   : 快さ {:+.2} 激しさ {:.2}", score.direction.mood.valence, score.direction.mood.arousal);
    println!("区間:");
    for s in &m.sections {
        println!("  {:>6.1}s - {:>6.1}s  {}  {:?}  energy {:.2}", s.start, s.end, s.label, s.kind, s.energy);
    }
    println!("演出キュー:");
    for c in &score.direction.cues {
        println!("  {:>6.1}s - {:>6.1}s  {:?} ({:.2})", c.start, c.end, c.kind, c.strength);
    }
    let chords: Vec<String> = m.chords.iter().take(16).map(|c| c.name()).collect();
    println!("コード(先頭16): {}", chords.join(" "));
    match &score.lyrics {
        Some(l) => {
            println!("歌詞     : {} 行 ({}) 感情 {} モチーフ {:?}", l.lines.len(), l.origin, l.emotion.label_ja(), l.motifs.iter().take(4).collect::<Vec<_>>());
            for line in &l.lines {
                println!(
                    "  {:>6.1}s {}  [{}{}] 情景 {:?} 動き {:?} 人称 {:?} 強さ {:.2}",
                    line.start,
                    line.text,
                    line.emotion.label_ja(),
                    if line.repeat >= 2 { format!(" ×{}", line.repeat) } else { String::new() },
                    line.motifs,
                    line.actions,
                    line.person,
                    line.intensity,
                );
            }
        }
        None => println!("歌詞     : なし (音のみで演出)"),
    }
    println!("ワイヤーの場面:");
    for w in &score.direction.wire {
        let src = w.line.map(|i| format!("歌詞{}行目", i + 1)).unwrap_or_else(|| "区間".into());
        println!("  {:>6.1}s - {:>6.1}s  {:<13} {:<6} {} 動き {:?}", w.start, w.end, format!("{:?}", w.shape), w.emotion.label_ja(), src, w.actions);
    }
    if let Some(out) = json_out {
        std::fs::write(&out, serde_json::to_string(&score)?)?;
        println!("JSON を書き出しました: {}", out.display());
    }
    Ok(())
}
