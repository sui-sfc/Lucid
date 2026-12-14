//! 演出家: 解析結果 (音・歌詞) から「どう見せるか」を決める。
//!
//! ここでの対応付けはあくまで一つの解釈で、テーマごとに差し替えてよい部分。
//!
//! | 入力 | 演出 |
//! |---|---|
//! | キー (五度圏上の位置) | 基本の色相。隣り合うキーは近い色になる |
//! | 長調 / 短調 | 暖かく明るい / 青寄りで落ち着いた |
//! | 歌詞のムード (快さ) | 暖色 ↔ 寒色への寄せ |
//! | 歌詞のモチーフ | アクセント色 (雨なら青、炎なら橙…) |
//! | 区間の盛り上がり | 明るさ・鮮やかさ |
//! | サビ (Climax) | 補色寄りのアクセントで場面転換 |
//! | コード | 主音からの五度圏の距離で色相を少し揺らす |
//! | サビの手前 | BuildUp (溜め) と Drop (一撃) のキュー |

use crate::color::{mix_hue, oklch};
use crate::decode::TrackMeta;
use crate::lyrics::LyricsAnalysis;
use crate::lyrics::lexicon::Motif;
use crate::score::*;

pub fn direct(meta: &TrackMeta, music: MusicFeatures, lyrics: Option<LyricsAnalysis>) -> VisualScore {
    let mood = overall_mood(&music, lyrics.as_ref());
    let base_hue = key_hue(&music.key, mood);
    let accent_motif = lyrics.as_ref().and_then(|l| l.motifs.first()).map(|(m, _)| *m);

    let palettes = music
        .sections
        .iter()
        .map(|s| PaletteCue { t: s.start, colors: section_palette(base_hue, music.key.mode, s, accent_motif) })
        .collect();

    let fifths = |pc: u8| (pc as i32 * 7).rem_euclid(12);
    let chord_hue = music
        .chords
        .iter()
        .map(|c| {
            // 五度圏上での主音との距離 (-6..6)
            let d = (fifths(c.root) - fifths(music.key.tonic) + 18).rem_euclid(12) - 6;
            let minor = if c.quality == ChordQuality::Minor { -0.12 } else { 0.0 };
            d as f32 * 0.09 + minor
        })
        .collect();

    let cues = make_cues(&music);
    VisualScore {
        version: SCORE_VERSION,
        meta: meta.clone(),
        music,
        lyrics,
        direction: Direction { mood, palettes, cues, chord_hue },
    }
}

fn overall_mood(music: &MusicFeatures, lyrics: Option<&LyricsAnalysis>) -> Mood {
    let energy = music.envelope.energy.iter().map(|&v| v as f32).sum::<f32>() / music.envelope.energy.len().max(1) as f32 / 255.0;
    let tempo = if music.bpm > 0.0 { ((music.bpm - 70.0) / 100.0).clamp(0.0, 1.0) } else { 0.2 };
    let music_mood = Mood {
        valence: if music.key.mode == Mode::Major { 0.3 } else { -0.3 },
        arousal: (0.6 * energy + 0.4 * tempo).clamp(0.0, 1.0),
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

/// キーを五度圏に並べて色相環に割り当てる (C = 赤寄り、G = 橙…)。
fn key_hue(key: &Key, mood: Mood) -> f32 {
    let pos = (key.tonic as f32 * 7.0) % 12.0;
    let mut h = 20.0 + pos * 30.0;
    if key.mode == Mode::Minor {
        h = mix_hue(h, 250.0, 0.35);
    }
    // ムードの快さで暖色 (40°) / 寒色 (255°) へ寄せる
    if mood.valence >= 0.0 {
        mix_hue(h, 40.0, 0.3 * mood.valence)
    } else {
        mix_hue(h, 255.0, -0.3 * mood.valence)
    }
}

/// モチーフごとの象徴色 (OKLCH の色相と鮮やかさ)。
pub fn motif_hue(m: Motif) -> (f32, f32) {
    match m {
        Motif::Rain | Motif::Tears => (240.0, 0.10),
        Motif::Sea => (215.0, 0.13),
        Motif::Snow => (220.0, 0.05),
        Motif::Fire => (45.0, 0.19),
        Motif::Sun => (75.0, 0.16),
        Motif::Flower | Motif::Heart => (355.0, 0.15),
        Motif::Night | Motif::Moon => (285.0, 0.09),
        Motif::Star | Motif::Dream => (300.0, 0.12),
        Motif::City => (330.0, 0.18),
        Motif::Wind => (180.0, 0.10),
    }
}

fn section_palette(base: f32, mode: Mode, s: &Section, motif: Option<Motif>) -> [[f32; 3]; 3] {
    let e = s.energy.clamp(0.0, 1.0);
    let (light, chroma) = if mode == Mode::Major { (0.74, 0.15) } else { (0.66, 0.12) };
    let (mut l, mut c, mut accent_shift) = (light * (0.8 + 0.3 * e), chroma * (0.6 + 0.7 * e), 40.0);
    match s.kind {
        SectionKind::Climax => {
            c *= 1.25;
            accent_shift = 160.0;
        }
        SectionKind::Break | SectionKind::Intro | SectionKind::Outro => {
            c *= 0.6;
            l *= 0.9;
        }
        SectionKind::Build => accent_shift = 90.0,
        SectionKind::Verse => {}
    }
    // 同じラベルの区間は同じ色に、ラベルが違えば少し色相をずらす
    let label_shift = (s.label.bytes().next().unwrap_or(b'A') - b'A') as f32 * 18.0;
    let h = (base + label_shift) % 360.0;
    let mut accent_h = (h + accent_shift) % 360.0;
    let mut accent_c = (c * 1.1).min(0.22);
    if let Some(m) = motif {
        let (mh, mc) = motif_hue(m);
        accent_h = mix_hue(accent_h, mh, 0.55);
        accent_c = 0.5 * (accent_c + mc);
    }
    [
        oklch(0.13 + 0.07 * e, 0.035 + 0.03 * e, h),
        oklch(l.min(0.92), c.min(0.24), h),
        oklch((l + 0.08).min(0.95), accent_c, accent_h),
    ]
}

fn make_cues(m: &MusicFeatures) -> Vec<Cue> {
    let bar = if m.bpm > 0.0 { 4.0 * 60.0 / m.bpm as f64 } else { 2.0 };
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
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    cues
}
