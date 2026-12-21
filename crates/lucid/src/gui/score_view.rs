//! Visual Score 画面 (要件定義書 8.7): 曲の演出構成をタイムラインで見る。
//!
//! 上部に曲の情報、中央にレーン (エネルギー・曲構造・歌詞・感情・配色・演出)、
//! 下部に選んだ項目の詳細を出す。再生中の曲ならタイムラインのクリックでその位置へ移る (プレビュー)。

use lucid_core::semantics::SceneId;
use crate::i18n::tr;
use super::{Pal, bold, clip_text, mmss};
use crate::ui::UiAction;
use egui::{Align2, Color32, CornerRadius, FontId, Margin, RichText, Sense, Stroke, Vec2};
use lucid_core::VisualScore;
use lucid_core::lyrics::lexicon::Emotion;
use lucid_core::score::{CueKind, SectionKind};
use std::path::Path;

/// 画面に出す曲。
pub struct ScoreView<'a> {
    pub path: &'a Path,
    pub title: &'a str,
    pub artist: &'a str,
    pub score: &'a VisualScore,
    /// 今再生している曲か (タイムラインで再生位置を動かせる)
    pub is_playing_track: bool,
    pub t: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScoreSel {
    Section(usize),
    Lyric(usize),
    Cue(usize),
    Wire(usize),
    Chord(usize),
    Palette(usize),
    Scene(usize),
}

/// 画面の状態 (選択・拡大率)。
pub struct ScoreState {
    /// 1 秒あたりのピクセル数。0 なら幅に合わせる
    px_per_sec: f32,
    sel: Option<ScoreSel>,
    follow: bool,
}

impl Default for ScoreState {
    fn default() -> Self {
        Self { px_per_sec: 0.0, sel: None, follow: true }
    }
}

const LANE_H: f32 = 34.0;
const LABEL_W: f32 = 92.0;
const LANES: [&str; 8] = ["エネルギー", "曲構造", "コード", "歌詞", "感情", "情景", "配色", "演出"];

pub fn score_page(ui: &mut egui::Ui, st: &mut ScoreState, view: Option<&ScoreView>, pal: &Pal, out: &mut Vec<UiAction>) {
    egui::CentralPanel::no_frame()
        .frame(egui::Frame::NONE.fill(pal.panel).inner_margin(Margin { left: 24, right: 24, top: 20, bottom: 8 }))
        .show(ui, |ui| {
            let Some(v) = view else {
                ui.label(RichText::new("Visual Score").family(bold()).size(24.0).color(pal.text));
                ui.add_space(12.0);
                ui.label(RichText::new(tr("曲を再生するか、ライブラリで曲を右クリックして「Visual Score を開く」を選ぶと、演出の構成がここに出ます。")).color(pal.dim));
                return;
            };
            header(ui, v, st, pal, out);
            ui.add_space(10.0);
            let timeline_h = LANE_H * LANES.len() as f32 + 34.0;
            timeline(ui, st, v, pal, timeline_h, out);
            ui.add_space(8.0);
            egui::ScrollArea::vertical().id_salt("score-details").auto_shrink(false).show(ui, |ui| details(ui, st, v, pal));
        });
}

fn header(ui: &mut egui::Ui, v: &ScoreView, st: &mut ScoreState, pal: &Pal, out: &mut Vec<UiAction>) {
    let m = &v.score.music;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(v.title).family(bold()).size(22.0).color(pal.text));
            if !v.artist.is_empty() {
                ui.label(RichText::new(v.artist).color(pal.dim));
            }
        });
        ui.add_space(24.0);
        let analyzer = v.score.lyrics.as_ref().map(|l| if l.analyzer.starts_with("llm:") { "LLM" } else { tr("辞書") }).unwrap_or(tr("歌詞なし"));
        let facts = [
            ("BPM", format!("{:.0}", m.bpm)),
            (tr("キー"), m.key.name()),
            (tr("拍子"), format!("{}/4", m.beats_per_bar)),
            (tr("長さ"), mmss(m.duration)),
            (tr("歌詞の解析"), analyzer.to_string()),
        ];
        for (k, val) in facts {
            ui.vertical(|ui| {
                ui.label(RichText::new(k).size(11.5).color(pal.dim));
                ui.label(RichText::new(val).size(14.0).color(pal.text));
            });
            ui.add_space(14.0);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(tr("動画を書き出す…")).clicked() {
                out.push(UiAction::OpenExport(v.path.to_path_buf()));
            }
            if !v.is_playing_track {
                if ui.add(super::accent_button(pal, tr("この曲を再生"))).clicked() {
                    out.push(UiAction::PlayTrack(v.path.to_path_buf()));
                }
            } else {
                ui.checkbox(&mut st.follow, tr("再生位置を追う"));
            }
            if ui.small_button(tr("全体")).on_hover_text(tr("曲全体を幅に合わせる")).clicked() {
                st.px_per_sec = 0.0;
            }
            if ui.small_button(tr("＋")).on_hover_text(tr("拡大 (Ctrl + ホイールでも可)")).clicked() {
                st.px_per_sec = (st.px_per_sec.max(4.0) * 1.5).min(400.0);
            }
            if ui.small_button(tr("－")).clicked() {
                st.px_per_sec = (st.px_per_sec / 1.5).max(2.0);
            }
        });
    });
}

fn timeline(ui: &mut egui::Ui, st: &mut ScoreState, v: &ScoreView, pal: &Pal, height: f32, out: &mut Vec<UiAction>) {
    let s = v.score;
    let dur = s.music.duration.max(1.0);
    let avail = ui.available_width() - LABEL_W;
    let fit = (avail / dur as f32).max(1.0);
    if st.px_per_sec <= 0.0 {
        st.px_per_sec = fit;
    }
    // Ctrl + ホイールで拡大縮小
    let zoom = ui.ctx().input(|i| if i.modifiers.ctrl { i.zoom_delta() } else { 1.0 });
    if zoom != 1.0 && ui.rect_contains_pointer(ui.available_rect_before_wrap()) {
        st.px_per_sec = (st.px_per_sec * zoom).clamp(fit.min(2.0), 400.0);
    }
    let pps = st.px_per_sec;
    let content_w = (dur as f32 * pps).max(avail);

    ui.horizontal_top(|ui| {
        // レーン名 (横スクロールしない)
        let (labels, _) = ui.allocate_exact_size(Vec2::new(LABEL_W, height), Sense::hover());
        let p = ui.painter();
        for (i, name) in LANES.iter().enumerate() {
            let y = labels.min.y + 22.0 + i as f32 * LANE_H + LANE_H * 0.5;
            p.text(egui::pos2(labels.min.x, y), Align2::LEFT_CENTER, tr(name), FontId::proportional(12.5), pal.dim);
        }

        let mut scroll = egui::ScrollArea::horizontal().id_salt("score-timeline").auto_shrink(false).max_height(height);
        if st.follow && v.is_playing_track && pps > fit * 1.01 {
            let x = (v.t as f32 * pps - avail * 0.3).clamp(0.0, (content_w - avail).max(0.0));
            scroll = scroll.horizontal_scroll_offset(x);
        }
        scroll.show(ui, |ui| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(content_w, height), Sense::click_and_drag());
            let p = ui.painter_at(rect);
            let x_of = |t: f64| rect.min.x + t as f32 * pps;
            let lane = |i: usize| {
                egui::Rect::from_min_size(egui::pos2(rect.min.x, rect.min.y + 22.0 + i as f32 * LANE_H), Vec2::new(content_w, LANE_H - 4.0))
            };

            // 時間の目盛り
            let step = nice_step(pps);
            let mut t = 0.0;
            while t <= dur {
                let x = x_of(t);
                p.vline(x, rect.y_range(), Stroke::new(1.0, pal.line.gamma_multiply(0.5)));
                p.text(egui::pos2(x + 3.0, rect.min.y + 2.0), Align2::LEFT_TOP, mmss(t), FontId::proportional(11.0), pal.dim);
                t += step;
            }

            let hover = resp.hover_pos();
            let mut hovered: Option<(ScoreSel, String)> = None;
            // 6: 配色
            let pals = &s.direction.palettes;
            for (i, pc) in pals.iter().enumerate() {
                let end = pals.get(i + 1).map(|n| n.t).unwrap_or(dur);
                let r = egui::Rect::from_x_y_ranges(x_of(pc.t)..=x_of(end), lane(6).y_range());
                let w3 = r.width() / 3.0;
                for (k, c) in pc.colors.iter().enumerate() {
                    let cr = egui::Rect::from_min_size(egui::pos2(r.min.x + w3 * k as f32, r.min.y), Vec2::new(w3, r.height()));
                    p.rect_filled(cr, CornerRadius::ZERO, rgb(*c));
                }
                if hover.is_some_and(|h| r.contains(h)) {
                    hovered = Some((ScoreSel::Palette(i), trf!("配色の切り替え  {}", mmss(pc.t))));
                }
                if st.sel == Some(ScoreSel::Palette(i)) {
                    p.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.5, pal.text), egui::StrokeKind::Inside);
                }
            }
            let mut item = |r: egui::Rect, sel: ScoreSel, fill: Color32, text: &str, tip: String| {
                let selected = st.sel == Some(sel);
                let r = r.shrink2(Vec2::new(0.5, 0.0));
                p.rect_filled(r, CornerRadius::same(3), fill);
                if selected {
                    p.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.5, pal.text), egui::StrokeKind::Inside);
                }
                if r.width() > 18.0 {
                    clip_text(&p, egui::pos2(r.min.x + 5.0, r.center().y), text, FontId::proportional(11.5), Color32::from_white_alpha(225), r.width() - 8.0);
                }
                if hover.is_some_and(|h| r.contains(h)) {
                    hovered = Some((sel, tip));
                }
            };

            // 0: エネルギー (曲全体の音量の流れ)
            let env = &s.music.envelope;
            let r0 = lane(0);
            if !env.energy.is_empty() && env.fps > 0.0 {
                let n = env.energy.len();
                let stride = ((n as f32 / content_w.max(1.0)).floor() as usize).max(1);
                let pts: Vec<egui::Pos2> = (0..n)
                    .step_by(stride)
                    .map(|i| egui::pos2(x_of(i as f64 / env.fps as f64), r0.max.y - env.energy[i] as f32 / 255.0 * r0.height()))
                    .collect();
                p.add(egui::Shape::line(pts, Stroke::new(1.5, pal.accent)));
            }

            // 1: 曲構造
            for (i, sec) in s.music.sections.iter().enumerate() {
                let r = egui::Rect::from_x_y_ranges(x_of(sec.start)..=x_of(sec.end), lane(1).y_range());
                let name = section_name(sec.kind);
                item(r, ScoreSel::Section(i), section_color(sec.kind), &format!("{name} {}", sec.label), trf!("{} ({})  {}〜{}  確からしさ {}%", name, sec.label, mmss(sec.start), mmss(sec.end), format!("{:.0}", sec.confidence * 100.0)));
            }
            // 2: コード
            for (i, c) in s.music.chords.iter().enumerate() {
                let r = egui::Rect::from_x_y_ranges(x_of(c.start)..=x_of(c.end), lane(2).y_range());
                let hue = (c.root as f32 / 12.0) % 1.0;
                let col: Color32 = egui::ecolor::Hsva::new(hue, 0.35, 0.38, 1.0).into();
                item(r, ScoreSel::Chord(i), col, &c.name(), format!("{}  {}", c.name(), mmss(c.start)));
            }
            // 3: 歌詞と 4: 感情
            if let Some(ly) = &s.lyrics {
                for (i, l) in ly.lines.iter().enumerate() {
                    let r = egui::Rect::from_x_y_ranges(x_of(l.start)..=x_of(l.end), lane(3).y_range());
                    item(r, ScoreSel::Lyric(i), pal.panel_hi, &l.text, l.text.clone());
                    let r = egui::Rect::from_x_y_ranges(x_of(l.start)..=x_of(l.end), lane(4).y_range());
                    item(r, ScoreSel::Lyric(i), emotion_color(l.emotion), tr(l.emotion.label_ja()), trf!("{}  快さ {} / 激しさ {}", tr(l.emotion.label_ja()), format!("{:+.2}", l.mood.valence), format!("{:.2}", l.mood.arousal)));
                }
            }
            // 5: 情景 (Scene Layer のシーンイベント)
            for (i, e) in s.direction.scenes.iter().enumerate() {
                let r = egui::Rect::from_x_y_ranges(x_of(e.start)..=x_of(e.end), lane(5).y_range());
                item(
                    r,
                    ScoreSel::Scene(i),
                    scene_color(e.scene),
                    tr(e.scene.label_ja()),
                    trf!("{}  {}〜{}  確からしさ {}%", tr(e.scene.label_ja()), mmss(e.start), mmss(e.end), format!("{:.0}", e.confidence * 100.0)),
                );
            }
            // 7: 演出 (ワイヤーの場面を下地に、溜め・ドロップ・ブレイク・転調を重ねる)
            for (i, w) in s.direction.wire.iter().enumerate() {
                let r = egui::Rect::from_x_y_ranges(x_of(w.start)..=x_of(w.end), lane(7).y_range());
                item(r, ScoreSel::Wire(i), pal.panel_hi.gamma_multiply(0.8), &format!("{:?}", w.shape), trf!("ワイヤー: {}  {}〜{}", format!("{:?}", w.shape), mmss(w.start), mmss(w.end)));
            }
            for (i, c) in s.direction.cues.iter().enumerate() {
                let r = lane(7);
                let x0 = x_of(c.start);
                let x1 = x_of(c.end).max(x0 + 3.0);
                let cr = egui::Rect::from_x_y_ranges(x0..=x1, (r.max.y - 8.0)..=r.max.y);
                item(cr, ScoreSel::Cue(i), cue_color(c.kind), "", trf!("{}  {}〜{}  強さ {}", cue_name(c.kind), mmss(c.start), mmss(c.end), format!("{:.2}", c.strength)));
            }

            // 再生位置
            if v.is_playing_track {
                let x = x_of(v.t);
                p.vline(x, rect.y_range(), Stroke::new(2.0, pal.accent));
            }

            if let Some((sel, tip)) = &hovered {
                resp.clone().on_hover_text(tip);
                if resp.clicked() {
                    st.sel = Some(*sel);
                }
            } else if resp.clicked() {
                st.sel = None;
            }
            // クリック・ドラッグで再生位置を動かす (再生中の曲のみ)
            if v.is_playing_track
                && (resp.clicked() || resp.dragged())
                && let Some(pos) = resp.interact_pointer_pos()
            {
                let t = ((pos.x - rect.min.x) / pps).clamp(0.0, dur as f32) as f64;
                out.push(UiAction::SeekTo(t));
            }
        });
    });
}

fn details(ui: &mut egui::Ui, st: &ScoreState, v: &ScoreView, pal: &Pal) {
    let s = v.score;
    egui::Frame::NONE.fill(pal.panel_hi.gamma_multiply(0.6)).corner_radius(CornerRadius::same(pal.radius)).inner_margin(Margin::same(14)).show(ui, |ui| {
        ui.set_min_height(96.0);
        ui.set_width(ui.available_width());
        let line = |ui: &mut egui::Ui, k: &str, val: String| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(k).color(pal.dim).size(12.5));
                ui.label(RichText::new(val).color(pal.text).size(13.5));
            });
        };
        match st.sel {
            None => {
                ui.label(RichText::new(tr("タイムラインの項目を選ぶと詳細が出ます。")).color(pal.dim));
                if let Some(ly) = &s.lyrics {
                    line(ui, tr("曲全体の感情"), trf!("{}  (快さ {} / 激しさ {})", tr(ly.emotion.label_ja()), format!("{:+.2}", ly.mood.valence), format!("{:.2}", ly.mood.arousal)));
                    let motifs: Vec<String> = ly.motifs.iter().take(6).map(|(m, w)| format!("{m:?} {w:.2}")).collect();
                    if !motifs.is_empty() {
                        line(ui, tr("モチーフ"), motifs.join(" / "));
                    }
                }
                if !s.music.summary.progressions.is_empty() {
                    line(ui, tr("コード進行"), s.music.summary.progressions.iter().map(|p| tr(p)).collect::<Vec<_>>().join(" / "));
                }
            }
            Some(ScoreSel::Section(i)) => {
                let sec = &s.music.sections[i];
                line(ui, tr("区間"), format!("{} ({})", section_name(sec.kind), sec.label));
                line(ui, tr("時間"), format!("{} 〜 {}", mmss(sec.start), mmss(sec.end)));
                line(ui, tr("盛り上がり"), format!("{:.2}", sec.energy));
                let note = if sec.confidence < lucid_core::score::SECTION_CONFIDENCE_MIN { tr("  (低いので役割に頼った演出は控えています)") } else { "" };
                line(ui, tr("推定の確からしさ"), format!("{:.0}%{note}", sec.confidence * 100.0));
            }
            Some(ScoreSel::Lyric(i)) => {
                if let Some(l) = s.lyrics.as_ref().and_then(|ly| ly.lines.get(i)) {
                    line(ui, tr("歌詞"), l.text.clone());
                    line(ui, tr("時間"), format!("{} 〜 {}", mmss(l.start), mmss(l.end)));
                    line(ui, tr("感情"), trf!("{}  (快さ {} / 激しさ {})", tr(l.emotion.label_ja()), format!("{:+.2}", l.mood.valence), format!("{:.2}", l.mood.arousal)));
                    if !l.motifs.is_empty() {
                        line(ui, tr("モチーフ"), l.motifs.iter().map(|m| format!("{m:?}")).collect::<Vec<_>>().join(" / "));
                    }
                    if !l.actions.is_empty() {
                        line(ui, tr("動き"), l.actions.iter().map(|a| format!("{a:?}")).collect::<Vec<_>>().join(" / "));
                    }
                }
            }
            Some(ScoreSel::Cue(i)) => {
                let c = &s.direction.cues[i];
                line(ui, tr("演出"), cue_name(c.kind).into());
                line(ui, tr("時間"), format!("{} 〜 {}", mmss(c.start), mmss(c.end)));
                line(ui, tr("強さ"), format!("{:.2}", c.strength));
            }
            Some(ScoreSel::Wire(i)) => {
                let w = &s.direction.wire[i];
                line(ui, tr("ワイヤーの形"), format!("{:?}", w.shape));
                line(ui, tr("時間"), format!("{} 〜 {}", mmss(w.start), mmss(w.end)));
                line(ui, tr("感情"), tr(w.emotion.label_ja()).into());
                line(ui, tr("強さ"), format!("{:.2}", w.intensity));
                if !w.sketch.is_empty() {
                    line(ui, tr("絵コンテ"), trf!("LLM が選んだ部品 {} 個", w.sketch.len()));
                }
            }
            Some(ScoreSel::Chord(i)) => {
                let c = &s.music.chords[i];
                line(ui, tr("コード"), c.name());
                line(ui, tr("時間"), format!("{} 〜 {}", mmss(c.start), mmss(c.end)));
                line(ui, tr("緊張度"), format!("{:.2}", c.tension));
            }
            Some(ScoreSel::Scene(i)) => {
                let e = &s.direction.scenes[i];
                line(ui, tr("情景"), tr(e.scene.label_ja()).into());
                line(ui, tr("時間"), format!("{} 〜 {}", mmss(e.start), mmss(e.end)));
                let ev = &e.emotion;
                let axes = [
                    (tr("喜び"), ev.joy),
                    (tr("悲しみ"), ev.sadness),
                    (tr("緊張"), ev.tension),
                    (tr("郷愁"), ev.nostalgia),
                    (tr("希望"), ev.hope),
                    (tr("怒り"), ev.anger),
                    (tr("愛"), ev.love),
                    (tr("穏やか"), ev.calm),
                ];
                let top: Vec<String> = {
                    let mut a = axes.to_vec();
                    a.sort_by(|x, y| y.1.total_cmp(&x.1));
                    a.iter().take(3).map(|(n, v)| format!("{n} {v:.2}")).collect()
                };
                line(ui, tr("感情"), top.join(" / "));
                line(ui, tr("カメラ"), format!("{:?}", e.camera.movement));
                line(ui, tr("抽象背景の残し方"), format!("{:.0}%", e.abstract_mix * 100.0));
                line(ui, tr("推定の確からしさ"), format!("{:.0}%", e.confidence * 100.0));
                line(ui, tr("決めたもの"), format!("{:?}", e.source));
            }
            Some(ScoreSel::Palette(i)) => {
                let pc = &s.direction.palettes[i];
                line(ui, tr("配色"), trf!("{} から", mmss(pc.t)));
                ui.horizontal(|ui| {
                    for c in pc.colors {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(40.0, 20.0), Sense::hover());
                        ui.painter().rect_filled(r, CornerRadius::same(3), rgb(c));
                    }
                });
            }
        }
    });
}

fn nice_step(pps: f32) -> f64 {
    // 目盛りの間隔が 70px 以上になる、切りのよい秒数
    for s in [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0] {
        if s as f32 * pps >= 70.0 {
            return s;
        }
    }
    300.0
}

fn rgb(c: [f32; 3]) -> Color32 {
    let f = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
    Color32::from_rgb(f(c[0]), f(c[1]), f(c[2]))
}

pub fn section_name(k: SectionKind) -> &'static str {
    match k {
        SectionKind::Intro => tr("イントロ"),
        SectionKind::Verse => tr("A メロ"),
        SectionKind::Build => tr("B メロ"),
        SectionKind::Climax => tr("山場"),
        SectionKind::Chorus => tr("サビ"),
        SectionKind::Bridge => tr("C メロ"),
        SectionKind::Break => tr("間奏"),
        SectionKind::Outro => tr("アウトロ"),
    }
}

fn section_color(k: SectionKind) -> Color32 {
    match k {
        SectionKind::Intro => Color32::from_rgb(52, 70, 96),
        SectionKind::Verse => Color32::from_rgb(48, 92, 110),
        SectionKind::Build => Color32::from_rgb(120, 98, 48),
        SectionKind::Climax => Color32::from_rgb(150, 58, 92),
        SectionKind::Chorus => Color32::from_rgb(168, 52, 110),
        SectionKind::Bridge => Color32::from_rgb(92, 70, 140),
        SectionKind::Break => Color32::from_rgb(64, 64, 78),
        SectionKind::Outro => Color32::from_rgb(52, 60, 84),
    }
}

fn scene_color(s: SceneId) -> Color32 {
    match s {
        SceneId::RainyCity => Color32::from_rgb(58, 78, 120),
        SceneId::DeepOcean => Color32::from_rgb(30, 90, 120),
        SceneId::NightSky => Color32::from_rgb(52, 50, 110),
        SceneId::Forest => Color32::from_rgb(48, 100, 64),
        SceneId::Mountain => Color32::from_rgb(90, 96, 110),
        SceneId::Sunset => Color32::from_rgb(160, 88, 52),
        SceneId::ScanCity => Color32::from_rgb(150, 84, 40),
        SceneId::AbstractVoid => Color32::from_rgb(70, 70, 80),
    }
}

fn emotion_color(e: Emotion) -> Color32 {
    match e {
        Emotion::Neutral => Color32::from_rgb(70, 74, 86),
        Emotion::Joy => Color32::from_rgb(170, 130, 40),
        Emotion::Sadness => Color32::from_rgb(52, 86, 150),
        Emotion::Anger => Color32::from_rgb(160, 50, 50),
        Emotion::Fear => Color32::from_rgb(96, 64, 130),
        Emotion::Love => Color32::from_rgb(170, 70, 120),
        Emotion::Calm => Color32::from_rgb(56, 120, 110),
        Emotion::Hope => Color32::from_rgb(90, 140, 80),
    }
}

fn cue_name(k: CueKind) -> &'static str {
    match k {
        CueKind::BuildUp => tr("溜め (サビ前)"),
        CueKind::Drop => tr("解放 (サビ頭)"),
        CueKind::Breakdown => tr("静寂 (ブレイク)"),
        CueKind::Modulation => tr("転調"),
    }
}

fn cue_color(k: CueKind) -> Color32 {
    match k {
        CueKind::BuildUp => Color32::from_rgb(220, 170, 60),
        CueKind::Drop => Color32::from_rgb(240, 90, 120),
        CueKind::Breakdown => Color32::from_rgb(110, 140, 200),
        CueKind::Modulation => Color32::from_rgb(160, 110, 230),
    }
}
