//! スキャン都市の HUD (文字と枠)。値はすべて曲の解析結果と再生位置から決まる。

use super::CityFrame;
use lucid_core::VisualScore;
use lucid_core::score::SectionKind;

/// HUD に出す値 (曲の実際の値)。
pub struct HudInput<'a> {
    pub score: &'a VisualScore,
    pub t: f64,
    pub title: &'a str,
    /// 今の音量 (0..1)
    pub level: f32,
    /// 画面左の余白 (Stage のナビゲーションが出ている間は右へずらす)
    pub left: f32,
    /// 左上が空いているか (解析 HUD を出していないとき)
    pub top_left_free: bool,
    /// 見せる量 (0..1)
    pub alpha: f32,
}

fn kind_label(k: SectionKind) -> &'static str {
    match k {
        SectionKind::Intro => "INTRO",
        SectionKind::Verse => "VERSE",
        SectionKind::Build => "BUILD",
        SectionKind::Climax => "CLIMAX",
        SectionKind::Chorus => "CHORUS",
        SectionKind::Bridge => "BRIDGE",
        SectionKind::Break => "BREAK",
        SectionKind::Outro => "OUTRO",
    }
}

/// スキャン都市の HUD (文字と枠)。値はすべて曲の解析結果と再生位置から。
pub fn hud(f: &CityFrame, inp: &HudInput, size: (f32, f32)) -> (Vec<crate::render::text::HudLabel>, Vec<crate::render::UiRect>) {
    use crate::render::UiRect;
    use crate::render::text::HudLabel;
    let (w, h) = size;
    let k = (h / 1080.0).clamp(0.7, 2.2);
    let a = (inp.alpha.clamp(0.0, 1.0) * 255.0) as u8;
    let fa = |x: f32| (x * a as f32) as u8;
    let white = [222u8, 236, 246, fa(0.85)];
    let dim = [170u8, 190, 205, fa(0.6)];
    let accent = [255u8, 138, 58, fa(0.95)];
    let m = 30.0 * k;
    let left = inp.left.max(m);
    let mut labels = Vec::new();
    let mut lab = |text: String, x: f32, y: f32, size: f32, color: [u8; 4], right: bool| labels.push(HudLabel { text, x, y, size, color, right });
    let music = &inp.score.music;
    let t = inp.t.max(0.0);

    // 左上: 区間とセクション進行リスト (DONE / SCAN / PEND)
    if inp.top_left_free {
        lab(format!("SCAN // {} {}", kind_label(f.section_kind), f.section_label), left, m, 17.0 * k, accent, false);
        lab(
            format!("SEC-{:02}   PASS {:03}%", f.scan_index + 1, (f.scan_progress * 100.0).round() as u32),
            left,
            m + 24.0 * k,
            12.5 * k,
            white,
            false,
        );
        if !music.sections.is_empty() {
            let total_sec = music.sections.len();
            let start_i = f.scan_index.saturating_sub(1).min(total_sec.saturating_sub(4));
            let end_i = (start_i + 4).min(total_sec);
            let mut ry = m + 50.0 * k;
            for (idx, sec) in music.sections[start_i..end_i].iter().enumerate() {
                let si = start_i + idx;
                let (state, col) = if si < f.scan_index {
                    ("DONE", dim)
                } else if si == f.scan_index {
                    ("SCAN", accent)
                } else {
                    ("PEND", [150u8, 168, 182, fa(0.45)])
                };
                lab(format!("{:02} {:<6} {}", si + 1, kind_label(sec.kind), state), left, ry, 11.0 * k, col, false);
                ry += 14.5 * k;
            }
        }
    }
    // 右上: 経過時間・テンポ・小節
    let cs = ((t * 100.0) as u64) % 100;
    lab(format!("{:02}:{:02}.{:02}", (t as u64) / 60, (t as u64) % 60, cs), w - m, m - 4.0 * k, 28.0 * k, white, true);
    let bpm = if music.bpm > 0.0 { format!("{:.1} BPM", music.bpm) } else { "-- BPM".into() };
    lab(format!("{bpm}  ·  {}", music.key.name()), w - m, m + 32.0 * k, 12.5 * k, dim, true);
    lab(format!("BAR {:03}.{}", f.bar_beat.0, f.bar_beat.1), w - m, m + 50.0 * k, 12.5 * k, accent, true);

    // 左下: 解析値
    let chord = inp.score.chord_at(t).map(|(_, c)| c.name()).unwrap_or_else(|| "--".into());
    let n = (inp.level.clamp(0.0, 1.0) * 10.0).round() as usize;
    let meter = format!("{}{}", "▮".repeat(n), "▯".repeat(10 - n));
    let rows = [
        format!("KEY    {}", music.key.name()),
        format!("CHORD  {chord}"),
        format!("LEVEL  {meter}"),
        format!("SHOT   {}", f.shot.hud_label()),
        format!("LENS   {:03.0} MM", 12.0 / (f.fov * 0.5).tan()),
        format!("MODE   {} / {} / {}", f.render.hud_label(), f.shape.hud_label(), f.palette.hud_label()),
        format!("ALT    {:05.1} M", (f.cam_pos[1] * 10.0).max(0.0)),
    ];
    let lh = 17.0 * k;
    let base = h - m - lh * rows.len() as f32;
    for (i, r) in rows.into_iter().enumerate() {
        lab(r, left, base + lh * i as f32, 12.0 * k, if i == 3 { accent } else { white }, false);
    }

    // 右下: 曲名と進み
    let dur = music.duration.max(1.0);
    let title: String = inp.title.chars().take(36).collect::<String>().to_uppercase();
    lab(format!("SRC  {title}"), w - m, h - m - 30.0 * k, 12.0 * k, dim, true);
    lab(format!("{} / {}", mmss(t), mmss(dur)), w - m, h - m - 13.0 * k, 12.0 * k, white, true);

    let mut rects = Vec::new();
    let clip = [0.0, 0.0, w, h];
    let rgba = |c: [u8; 4]| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, c[3] as f32 / 255.0];
    // 画面の四隅の枠
    let fm = 16.0 * k;
    rects.push(UiRect {
        rect: [fm, fm, w - 2.0 * fm, h - 2.0 * fm],
        clip,
        fill: [0.0; 4],
        border: rgba([200, 220, 235, fa(0.35)]),
        params: [0.0, 1.2 * k, -1.0, 0.0],
    });
    // 進みのバー
    let bw = 220.0 * k;
    let (bx, by) = (w - m - bw, h - m + 6.0 * k);
    rects.push(UiRect { rect: [bx, by, bw, 2.0 * k], clip, fill: rgba([200, 220, 235, fa(0.25)]), border: [0.0; 4], params: [0.0; 4] });
    rects.push(UiRect { rect: [bx, by, bw * (t / dur).clamp(0.0, 1.0) as f32, 2.0 * k], clip, fill: rgba(accent), border: [0.0; 4], params: [0.0; 4] });

    // 右端: カメラ高度 (ALT) に連動してスクロールする縦ルーラー
    let ruler_x = w - fm - 6.0 * k;
    let ruler_top = h * 0.24;
    let ruler_bot = h * 0.72;
    let ruler_mid = (ruler_top + ruler_bot) * 0.5;
    let step = 14.0 * k;
    let alt_m = (f.cam_pos[1] * 10.0).max(0.0);
    let scroll = (alt_m * 0.35).rem_euclid(step);
    let tick_col = rgba([200, 220, 235, fa(0.32)]);
    let mut y = ruler_top + scroll;
    let mut ti = 0u32;
    while y < ruler_bot {
        let major = ti % 5 == 0;
        let tw = if major { 10.0 * k } else { 5.0 * k };
        rects.push(UiRect { rect: [ruler_x - tw, y, tw, 1.1 * k], clip, fill: tick_col, border: [0.0; 4], params: [0.0; 4] });
        y += step;
        ti += 1;
    }
    // 現在高度のアンバー指針
    rects.push(UiRect { rect: [ruler_x - 14.0 * k, ruler_mid - 1.0 * k, 14.0 * k, 2.0 * k], clip, fill: rgba(accent), border: [0.0; 4], params: [0.0; 4] });

    // 3D 空間ターゲットコールアウト (走査起点・ランドマークへアンバー枠と引き出し線を追従投影)
    if let Some(anchor) = f.callout_anchor {
        if let Some([sx, sy]) = super::project(&f.uniform.view_proj, anchor, w, h) {
            if sx > w * 0.14 && sx < w * 0.80 && sy > h * 0.16 && sy < h * 0.78 {
                let box_s = 16.0 * k;
                let half = box_s * 0.5;
                // ターゲット矩形枠
                rects.push(UiRect {
                    rect: [sx - half, sy - half, box_s, box_s],
                    clip,
                    fill: [0.0; 4],
                    border: rgba(accent),
                    params: [0.0, 1.4 * k, -1.0, 0.0],
                });
                // 水平引き出し線
                let leader = 36.0 * k;
                rects.push(UiRect {
                    rect: [sx + half, sy - 0.6 * k, leader, 1.2 * k],
                    clip,
                    fill: rgba([255, 138, 58, fa(0.75)]),
                    border: [0.0; 4],
                    params: [0.0; 4],
                });
                let tag = format!("TRK // {}  {:03.0}M", chord, (anchor[1] * 10.0).max(0.0));
                lab(tag, sx + half + leader + 5.0 * k, sy - 7.0 * k, 10.5 * k, accent, false);
            }
        }
    }

    (labels, rects)
}

fn mmss(t: f64) -> String {
    let s = t.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
