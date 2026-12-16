//! 解析だけを行い、Visual Score の要約 (と JSON) を出力する CLI。
//! 解析アルゴリズムの調整や、ウィンドウを出せない環境での確認に使う。
//!
//! 使い方: lucid-analyze <音声ファイル> [--json 出力先.json] [--offline]
//!         [--no-llm] [--llm-model 名前] [--llm-endpoint URL]
//!
//! ローカル LLM サーバー (Ollama など) が動いていれば、歌詞の解析に自動で使う。

use lucid_core::{BuildOptions, Progress, build};
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let takes_value = ["--json", "--llm-model", "--llm-endpoint", "--llm-api-key"];
    let path = args
        .iter()
        .enumerate()
        .find(|(i, a)| !a.starts_with("--") && (*i == 0 || !takes_value.contains(&args[i - 1].as_str())))
        .map(|(_, a)| PathBuf::from(a));
    let Some(path) = path else {
        eprintln!("使い方: lucid-analyze <音声ファイル> [--json out.json] [--offline] [--no-llm] [--llm-model 名前] [--llm-endpoint URL] [--llm-api-key KEY]");
        std::process::exit(2);
    };
    let json_out = value("--json").map(PathBuf::from);
    let llm = (!args.iter().any(|a| a == "--no-llm")).then(|| lucid_core::lyrics::llm::LlmConfig {
        model: value("--llm-model"),
        endpoint: value("--llm-endpoint"),
        api_key: value("--llm-api-key"),
        ..Default::default()
    });
    let opts = BuildOptions { offline: args.iter().any(|a| a == "--offline"), llm };

    let t0 = std::time::Instant::now();
    let (_, score) = build(&path, &opts, |p| {
        match p {
            Progress::Analyzing(s) | Progress::Lyrics(s) => eprintln!("  … {s}"),
            Progress::Llm(done, total) => eprintln!("  … LLM で歌詞を解析中 {done}/{total}"),
            _ => {}
        }
    })?;
    let m = &score.music;
    let kicks = m.onsets.iter().filter(|o| o.kind == lucid_core::score::OnsetKind::Kick).count();
    let snares = m.onsets.iter().filter(|o| o.kind == lucid_core::score::OnsetKind::Snare).count();
    let hats = m.onsets.iter().filter(|o| o.kind == lucid_core::score::OnsetKind::HiHat).count();
    println!("曲名     : {:?} / {:?}", score.meta.title, score.meta.artist);
    println!("長さ     : {:.1} 秒 (解析 {:.2} 秒)", m.duration, t0.elapsed().as_secs_f32());
    println!("テンポ   : {:.1} BPM ({}/4 拍子, 信頼度 {:.2})", m.bpm, m.beats_per_bar.max(1), m.tempo_confidence);
    println!("キー     : {} (信頼度 {:.2})", m.key.name(), m.key.confidence);
    println!("ビート   : {} 個 / オンセット {} 個 (Kick {kicks} · Snare {snares} · HiHat {hats}) / コード {} 個", m.beats.len(), m.onsets.len(), m.chords.len());
    println!(
        "音響特徴 : 打撃度 {:.2} · 裏拍 {:.2} · ダイナミクス {:.2} · 和声複雑度 {:.2} · ボーカル {:.2} · ノイズ感 {:.2}",
        m.summary.percussiveness,
        m.summary.syncopation,
        m.summary.dynamic_range,
        m.summary.harmonic_complexity,
        m.summary.vocal_presence,
        m.summary.noisiness,
    );
    if !m.summary.progressions.is_empty() {
        println!("定番進行 : {}", m.summary.progressions.join(" / "));
    }
    if !m.modulations.is_empty() {
        println!("転調     :");
        for md in &m.modulations {
            println!("  {:>6.1}s  {} → {} ({:+} 半音)", md.t, md.from.name(), md.to.name(), md.semitones);
        }
    }
    println!("ムード   : 快さ {:+.2} 激しさ {:.2}", score.direction.mood.valence, score.direction.mood.arousal);
    println!("区間:");
    for s in &m.sections {
        println!("  {:>6.1}s - {:>6.1}s  {}  {:?}  energy {:.2}", s.start, s.end, s.label, s.kind, s.energy);
    }
    println!("シーン (Scene Layer):");
    for e in &score.direction.scenes {
        println!(
            "  {:>6.1}s - {:>6.1}s  {:<4} {:?}  感情 {} · 抽象 {:.2} · 遷移 {:?} {:.1}s · 確度 {:.2}",
            e.start,
            e.end,
            e.scene.label_ja(),
            e.source,
            e.emotion.dominant(),
            e.abstract_mix,
            e.transition.kind,
            e.transition.duration,
            e.confidence
        );
    }
    println!("演出キュー:");
    for c in &score.direction.cues {
        println!("  {:>6.1}s - {:>6.1}s  {:?} ({:.2})", c.start, c.end, c.kind, c.strength);
    }
    let chords: Vec<String> = m.chords.iter().take(16).map(|c| c.name()).collect();
    println!("コード(先頭16): {}", chords.join(" "));
    match &score.lyrics {
        Some(l) => {
            println!(
                "歌詞     : {} 行 ({}) 解析 {} 感情 {} モチーフ {:?}",
                l.lines.len(),
                l.origin,
                l.analyzer,
                l.emotion.label_ja(),
                l.motifs.iter().take(4).collect::<Vec<_>>()
            );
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
                if !line.sketch.is_empty() {
                    let parts: Vec<String> = line
                        .sketch
                        .iter()
                        .map(|p| format!("{}×{} ({:+.1},{:+.1}) {:.1} {}", p.display_name(), p.count, p.x, p.y, p.size, p.motion.name()))
                        .collect();
                    println!("          絵コンテ: {}", parts.join(" / "));
                }
            }
        }
        None => println!("歌詞     : なし (音のみで演出)"),
    }
    println!("ワイヤーの場面:");
    for w in &score.direction.wire {
        let src = w.line.map(|i| format!("歌詞{}行目", i + 1)).unwrap_or_else(|| "区間".into());
        let shape = if w.sketch.is_empty() { format!("{:?}", w.shape) } else { format!("絵コンテ({})", w.sketch.len()) };
        println!("  {:>6.1}s - {:>6.1}s  {:<13} {:<6} {} 動き {:?}", w.start, w.end, shape, w.emotion.label_ja(), src, w.actions);
    }
    if let Some(out) = json_out {
        std::fs::write(&out, serde_json::to_string(&score)?)?;
        println!("JSON を書き出しました: {}", out.display());
    }
    Ok(())
}
