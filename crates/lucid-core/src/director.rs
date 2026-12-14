//! 演出家: 解析結果 (音・歌詞) から「どう見せるか」を決める。
//!
//! | 入力 | 演出 |
//! |---|---|
//! | キー (五度圏上の位置) | 基本の色相。隣り合うキーは近い色になる |
//! | 長調 / 短調 | 鮮烈なネオン暖色 / ディープシアン・バイオレット寄り |
//! | 歌詞のムード (快さ) | 暖色 ↔ 寒色への寄せ |
//! | 歌詞のモチーフ | アクセント色 (雨なら青、炎なら橙、電脳ならネオンシアン…) |
//! | 区間の盛り上がり | 明るさ・鮮やかさ |
//! | サビ (Climax) | 補色寄りのネオンアクセントで場面転換 |
//! | コード + クオリティ | 主音からの五度圏距離と 7th/dim の緊張感で色相を揺らす |
//! | サビの手前 / 転調 | BuildUp (溜め)・Drop (一撃)・Modulation (視界の塗り替え) のキュー |
//! | 歌詞の行 (モチーフ > 感情) | ワイヤーの形 ([`WireShape`]) |
//! | 歌詞の無い区間 | 区間の役割に応じたワイヤーの形 |

use crate::color::{mix_hue, oklch};
use crate::decode::TrackMeta;
use crate::lyrics::lexicon::{Action, Emotion, Motif};
use crate::lyrics::{EventKind, LyricsAnalysis};
use crate::score::*;

pub fn direct(meta: &TrackMeta, music: MusicFeatures, lyrics: Option<LyricsAnalysis>) -> VisualScore {
    let mood = overall_mood(&music, lyrics.as_ref());
    let base_hue = key_hue(&music.key, mood);
    let accent_motif = lyrics.as_ref().and_then(|l| l.motifs.first()).map(|(m, _)| *m);

    // 転調があればその後の区間の色相を半音差に応じて大きくシフトさせる
    let palettes = music
        .sections
        .iter()
        .map(|s| {
            let mod_shift: f32 = music
                .modulations
                .iter()
                .filter(|m| m.t <= s.start + 0.25)
                .map(|m| (m.semitones as f32) * 32.0)
                .sum();
            let h = (base_hue + mod_shift).rem_euclid(360.0);
            PaletteCue { t: s.start, colors: section_palette(h, music.key.mode, s, accent_motif) }
        })
        .collect();

    let fifths = |pc: u8| (pc as i32 * 7).rem_euclid(12);
    let chord_hue = music
        .chords
        .iter()
        .map(|c| {
            // 五度圏上での主音との距離 (-6..6) + コードの緊張度による色相バイアス
            let d = (fifths(c.root) - fifths(music.key.tonic) + 18).rem_euclid(12) - 6;
            let qual = match c.quality {
                ChordQuality::Major => 0.0,
                ChordQuality::Minor => -0.12,
                ChordQuality::Maj7 => 0.08,
                ChordQuality::Min7 => -0.16,
                ChordQuality::Dom7 => 0.18,
                ChordQuality::Sus4 => 0.14,
                ChordQuality::Dim => -0.28,
            };
            d as f32 * 0.085 + qual
        })
        .collect();

    let cues = make_cues(&music);
    let wire = wire_scenes(&music, lyrics.as_ref());
    VisualScore {
        version: SCORE_VERSION,
        meta: meta.clone(),
        music,
        lyrics,
        direction: Direction { mood, palettes, cues, chord_hue, wire },
    }
}

fn overall_mood(music: &MusicFeatures, lyrics: Option<&LyricsAnalysis>) -> Mood {
    let energy = music.envelope.energy.iter().map(|&v| v as f32).sum::<f32>() / music.envelope.energy.len().max(1) as f32 / 255.0;
    let tempo = if music.bpm > 0.0 { ((music.bpm - 70.0) / 100.0).clamp(0.0, 1.0) } else { 0.2 };
    let perc = music.summary.percussiveness;
    let music_mood = Mood {
        valence: if music.key.mode == Mode::Major { 0.3 } else { -0.3 },
        arousal: (0.48 * energy + 0.34 * tempo + 0.18 * perc).clamp(0.0, 1.0),
    };
    match lyrics {
        // 歌詞があるときは、明るさは歌詞寄り・激しさは音寄りに混ぜる
        Some(l) => Mood {
            valence: 0.35 * music_mood.valence + 0.65 * l.mood.valence,
            arousal: 0.75 * music_mood.arousal + 0.25 * l.mood.arousal,
        },
        None => music_mood,
    }
}

/// キーを五度圏に並べて色相環に割り当てる (C = サイバーシアン/ピンク寄り、G = 橙…)。
fn key_hue(key: &Key, mood: Mood) -> f32 {
    let pos = (key.tonic as f32 * 7.0) % 12.0;
    let mut h = 200.0 + pos * 30.0;
    if key.mode == Mode::Minor {
        h = mix_hue(h, 285.0, 0.35);
    }
    // ムードの快さでネオン暖色 (345°/45°) / クールシアン (215°) へ寄せる
    if mood.valence >= 0.0 {
        mix_hue(h, 35.0, 0.28 * mood.valence)
    } else {
        mix_hue(h, 245.0, -0.32 * mood.valence)
    }
}

/// モチーフごとの象徴色 (OKLCH の色相と鮮やかさ)。
pub fn motif_hue(m: Motif) -> (f32, f32) {
    match m {
        Motif::Rain | Motif::Tears => (235.0, 0.16),
        Motif::Sea => (210.0, 0.19),
        Motif::Snow => (215.0, 0.10),
        Motif::Fire => (40.0, 0.24),
        Motif::Sun => (72.0, 0.21),
        Motif::Flower | Motif::Heart => (350.0, 0.22),
        Motif::Night | Motif::Moon => (285.0, 0.16),
        Motif::Star | Motif::Dream => (305.0, 0.19),
        Motif::City => (330.0, 0.24),
        Motif::Wind => (185.0, 0.18),
        Motif::Blade => (195.0, 0.24),
        Motif::Cyber => (172.0, 0.25),
        Motif::World => (295.0, 0.22),
        Motif::Mirror => (205.0, 0.15),
    }
}

fn section_palette(base: f32, mode: Mode, s: &Section, motif: Option<Motif>) -> [[f32; 3]; 3] {
    let e = s.energy.clamp(0.0, 1.0);
    // 深い黒に映える高コントラストなネオン調の OKLCH パレット
    let (light, chroma) = if mode == Mode::Major { (0.76, 0.19) } else { (0.70, 0.17) };
    let (mut l, mut c, mut accent_shift) = (light * (0.82 + 0.26 * e), chroma * (0.68 + 0.62 * e), 135.0);
    match s.kind {
        SectionKind::Climax => {
            c *= 1.28;
            l = (l + 0.05).min(0.92);
            accent_shift = 165.0;
        }
        SectionKind::Break | SectionKind::Intro | SectionKind::Outro => {
            c *= 0.68;
            l *= 0.90;
            accent_shift = 55.0;
        }
        SectionKind::Build => accent_shift = 110.0,
        SectionKind::Verse => {}
    }
    // 同じラベルの区間は同じ色に、ラベルが違えば色相をずらす
    let label_shift = (s.label.bytes().next().unwrap_or(b'A') - b'A') as f32 * 22.0;
    let h = (base + label_shift).rem_euclid(360.0);
    let mut accent_h = (h + accent_shift).rem_euclid(360.0);
    let mut accent_c = (c * 1.15).min(0.27);
    if let Some(m) = motif {
        let (mh, mc) = motif_hue(m);
        accent_h = mix_hue(accent_h, mh, 0.52);
        accent_c = 0.5 * (accent_c + mc);
    }
    [
        oklch(0.08 + 0.055 * e, 0.04 + 0.035 * e, h),
        oklch(l.min(0.93), c.min(0.27), h),
        oklch((l + 0.07).min(0.96), accent_c.min(0.28), accent_h),
    ]
}

fn make_cues(m: &MusicFeatures) -> Vec<Cue> {
    let bpb = m.beats_per_bar.max(1) as f64;
    let bar = if m.bpm > 0.0 { bpb * 60.0 / m.bpm as f64 } else { 2.0 };
    let mut cues = Vec::new();
    for (i, s) in m.sections.iter().enumerate() {
        let prev = i.checked_sub(1).map(|p| &m.sections[p]);
        match s.kind {
            SectionKind::Climax if prev.is_none_or(|p| p.kind != SectionKind::Climax) => {
                let jump = prev.map(|p| s.energy - p.energy).unwrap_or(0.3).max(0.0);
                let strength = (0.4 + 1.5 * jump).clamp(0.3, 1.0);
                if let Some(p) = prev {
                    // 直前の区間の後半 (最大 4 小節) を溜めに使う
                    let start = (s.start - 4.0 * bar).max(p.start + 0.5 * (s.start - p.start));
                    cues.push(Cue { start, end: s.start, kind: CueKind::BuildUp, strength });
                }
                cues.push(Cue { start: s.start, end: s.start + bar.min(2.0), kind: CueKind::Drop, strength });
            }
            SectionKind::Break => {
                cues.push(Cue { start: s.start, end: s.end, kind: CueKind::Breakdown, strength: 1.0 - s.energy });
            }
            _ => {}
        }
    }
    // 転調キュー: ラスサビ上げ等の瞬間に鮮やかなフラッシュとグリッチを起こす
    for md in &m.modulations {
        let strength = (0.6 + 0.4 * md.to.confidence).clamp(0.5, 1.0);
        cues.push(Cue {
            start: md.t,
            end: (md.t + bar.min(2.4)).min(m.duration),
            kind: CueKind::Modulation,
            strength,
        });
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    cues
}

/// 歌詞のモチーフ → ワイヤーの形。
pub fn motif_shape(m: Motif) -> WireShape {
    match m {
        Motif::Rain => WireShape::Rain,
        Motif::Snow => WireShape::Snowflake,
        Motif::Star => WireShape::Star,
        Motif::Moon => WireShape::Moon,
        Motif::Sun => WireShape::Sun,
        Motif::Sea => WireShape::Waves,
        Motif::Fire => WireShape::Flame,
        Motif::Flower => WireShape::Flower,
        Motif::Wind => WireShape::Wind,
        Motif::Heart => WireShape::Heart,
        Motif::Tears => WireShape::Tear,
        Motif::Night => WireShape::Constellation,
        Motif::City => WireShape::City,
        Motif::Dream => WireShape::Knot,
        Motif::Blade => WireShape::Blade,
        Motif::Cyber => WireShape::Cyber,
        Motif::World => WireShape::Clockwork,
        Motif::Mirror => WireShape::Prism,
    }
}

/// 感情 → ワイヤーの形 (モチーフの無い行用)。
pub fn emotion_shape(e: Emotion) -> Option<WireShape> {
    Some(match e {
        Emotion::Joy => WireShape::Burst,
        Emotion::Sadness => WireShape::Curtain,
        Emotion::Anger => WireShape::Spikes,
        Emotion::Fear => WireShape::Cage,
        Emotion::Love => WireShape::Heart,
        Emotion::Calm => WireShape::Torus,
        Emotion::Hope => WireShape::Helix,
        Emotion::Neutral => return None,
    })
}

/// 曲の区間 → ワイヤーの形 (歌詞の無い部分用)。
fn section_shape(s: &Section) -> (WireShape, Vec<Action>) {
    match s.kind {
        SectionKind::Intro | SectionKind::Outro => (WireShape::Cyber, vec![]),
        SectionKind::Build => (WireShape::Tunnel, vec![Action::Rise]),
        SectionKind::Climax => (WireShape::Burst, vec![Action::Spin, Action::Shout]),
        SectionKind::Break => (WireShape::Waves, vec![Action::Sway]),
        SectionKind::Verse => match s.label.as_str() {
            "A" => (WireShape::Helix, vec![]),
            "B" => (WireShape::Clockwork, vec![Action::Spin]),
            _ => (WireShape::Prism, vec![]),
        },
    }
}

fn hash(s: &str) -> u32 {
    s.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

/// 曲全体をワイヤーの場面で隙間なく埋める。
/// 歌詞の行がある所は行から、無い所 (前奏・間奏) は曲の区間から場面を作る。
fn wire_scenes(m: &MusicFeatures, lyrics: Option<&LyricsAnalysis>) -> Vec<WireScene> {
    let section_at = |t: f64| m.sections.iter().find(|s| t >= s.start && t < s.end).or(m.sections.last());
    let song_motif = lyrics.and_then(|l| l.motifs.first()).map(|x| x.0);
    let song_emotion = lyrics.map(|l| l.emotion).unwrap_or_default();

    // 歌詞の行の場面
    let mut lyric: Vec<WireScene> = Vec::new();
    if let Some(l) = lyrics {
        for (i, line) in l.lines.iter().enumerate() {
            let sec = section_at(line.start);
            let shape = line
                .motifs
                .first()
                .map(|&m| motif_shape(m))
                .or_else(|| emotion_shape(line.emotion))
                .or_else(|| song_motif.map(motif_shape))
                .or_else(|| sec.map(|s| section_shape(s).0))
                .unwrap_or(WireShape::Cyber);
            let climax = sec.is_some_and(|s| s.kind == SectionKind::Climax);
            let energy = sec.map(|s| s.energy).unwrap_or(0.5);
            let intensity = (0.55 * line.intensity + 0.35 * energy + if climax { 0.2 } else { 0.0 }).clamp(0.0, 1.0);
            let events = line
                .events
                .iter()
                .filter_map(|e| match e.kind {
                    EventKind::Action(a) => Some((e.t, a)),
                    _ => None,
                })
                .collect();
            lyric.push(WireScene {
                start: line.start,
                end: line.end,
                shape,
                emotion: if line.emotion == Emotion::Neutral { song_emotion } else { line.emotion },
                actions: line.actions.clone(),
                person: line.person,
                intensity,
                seed: hash(&line.text),
                line: Some(i),
                events,
                sketch: line.sketch.clone(),
            });
        }
    }

    // 隙間を区間の場面で埋める。1 秒未満の隙間は前の行を延ばして、細切れの場面を作らない
    let mut out: Vec<WireScene> = Vec::new();
    let mut cursor = 0.0;
    let fill = |out: &mut Vec<WireScene>, from: f64, to: f64| {
        for s in m.sections.iter().filter(|s| s.end > from && s.start < to) {
            let (a, b) = (s.start.max(from), s.end.min(to));
            if b - a < 0.05 {
                continue;
            }
            let (shape, actions) = section_shape(s);
            out.push(WireScene {
                start: a,
                end: b,
                shape,
                emotion: song_emotion,
                actions,
                person: None,
                intensity: (0.3 + 0.7 * s.energy).clamp(0.0, 1.0),
                seed: hash(&s.label).wrapping_add(s.start as u32),
                line: None,
                events: vec![],
                sketch: vec![],
            });
        }
    };
    for sc in lyric {
        if sc.start - cursor >= 1.0 {
            fill(&mut out, cursor, sc.start);
        } else if let Some(prev) = out.last_mut() {
            prev.end = sc.start;
        }
        cursor = sc.end;
        out.push(sc);
    }
    if m.duration - cursor >= 1.0 {
        fill(&mut out, cursor, m.duration);
    } else if let Some(prev) = out.last_mut() {
        prev.end = m.duration;
    }
    // 0.8 秒未満の場面は短すぎて形が描き切れないので、前の場面に吸収させる
    let mut merged: Vec<WireScene> = Vec::with_capacity(out.len());
    for sc in out {
        match merged.last_mut() {
            Some(prev) if sc.end - sc.start < 0.8 && sc.line.is_none() => prev.end = sc.end,
            Some(prev) if prev.end - prev.start < 0.8 && prev.line.is_none() => {
                let start = prev.start;
                *prev = WireScene { start, ..sc };
            }
            _ => merged.push(sc),
        }
    }
    let mut out = merged;
    if out.is_empty() {
        out.push(WireScene {
            start: 0.0,
            end: m.duration,
            shape: WireShape::Cyber,
            emotion: song_emotion,
            actions: vec![],
            person: None,
            intensity: 0.5,
            seed: 1,
            line: None,
            events: vec![],
            sketch: vec![],
        });
    }
    out
}
