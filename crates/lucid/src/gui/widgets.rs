//! 操作画面の共通部品 (行・ボタン・アート・フォント・配色)。

use super::*;

pub(super) fn empty_library(ui: &mut egui::Ui, pal: &Pal, out: &mut Vec<UiAction>) {
    ui.add_space(60.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(tr("ライブラリは空です")).family(bold()).size(20.0).color(pal.text));
        ui.add_space(6.0);
        ui.label(RichText::new(tr("音楽フォルダを追加すると、曲と歌詞ファイル (.lrc / .txt) を読み込みます")).color(pal.dim));
        ui.add_space(14.0);
        if ui.add(accent_button(pal, tr("フォルダを追加"))).clicked() {
            out.push(UiAction::PickFolder);
        }
    });
}

/// 画面上端の中央に FPS と 1 フレームの時間を小さく出す (確認用)
pub(super) fn fps_badge(ui: &mut egui::Ui, fps: Option<(f32, f32)>) {
    let Some((f, ms)) = fps else { return };
    egui::Area::new(egui::Id::unique("fps-badge")).anchor(Align2::CENTER_TOP, Vec2::new(0.0, 6.0)).interactable(false).order(egui::Order::Foreground).show(
        ui.ctx(),
        |ui| {
            egui::Frame::NONE.fill(egui::Color32::from_black_alpha(160)).inner_margin(Margin::symmetric(8, 3)).corner_radius(4.0).show(ui, |ui| {
                ui.label(RichText::new(format!("{f:5.1} FPS  {ms:5.2} ms")).monospace().size(12.0).color(egui::Color32::from_rgb(170, 255, 170)));
            });
        },
    );
}

pub(super) fn toast(ui: &mut egui::Ui, pal: &Pal, msg: &str) {
    egui::Area::new(egui::Id::unique("toast")).anchor(Align2::RIGHT_TOP, Vec2::new(-20.0, 20.0)).interactable(false).show(ui.ctx(), |ui| {
        card_frame(pal).show(ui, |ui| {
            ui.label(RichText::new(msg).color(pal.text));
        });
    });
}


pub(super) fn section(ui: &mut egui::Ui, pal: &Pal, title: &str) {
    ui.add_space(18.0);
    ui.label(RichText::new(title).family(bold()).size(16.0).color(pal.accent));
    ui.add_space(2.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.min.y, Stroke::new(1.0, pal.line));
    ui.add_space(8.0);
}

pub(super) fn setting_row(ui: &mut egui::Ui, pal: &Pal, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::new(200.0, 24.0), Sense::hover());
        ui.painter().text(egui::pos2(r.min.x, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), pal.text);
        add(ui);
    });
    ui.add_space(4.0);
}

pub(super) fn toggle_row(ui: &mut egui::Ui, pal: &Pal, label: &str, on: bool, action: UiAction, out: &mut Vec<UiAction>) {
    ui.horizontal(|ui| {
        let mut v = on;
        if ui.checkbox(&mut v, RichText::new(label).color(pal.text)).changed() {
            out.push(action);
        }
    });
    ui.add_space(2.0);
}

pub(super) fn card_frame(pal: &Pal) -> egui::Frame {
    egui::Frame::NONE
        .fill(pal.panel)
        .stroke(Stroke::new(1.0, pal.line))
        .corner_radius(CornerRadius::same(pal.radius))
        .inner_margin(Margin::same(16))
}

pub(super) fn accent_button(pal: &Pal, text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(pal.bg).family(bold())).fill(pal.accent).corner_radius(CornerRadius::same(pal.radius.min(8)))
}

pub(super) fn icon_button(ui: &mut egui::Ui, pal: &Pal, icon: &str, active: bool, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    let p = ui.painter();
    if r.hovered() {
        p.circle_filled(rect.center(), 17.0, pal.panel_hi);
    }
    let c = if active { pal.accent } else if r.hovered() { pal.text } else { pal.dim };
    p.text(rect.center(), Align2::CENTER_CENTER, icon, FontId::proportional(18.0), c);
    r.on_hover_text(tip)
}


/// アルバムアート。まだ読めていないか無い曲は色と頭文字の代用表示。

pub(super) fn art_or_placeholder(p: &egui::Painter, arts: &mut ArtCache, rect: egui::Rect, t: &LibraryTrack, pal: &Pal) {
    match arts.get(&t.path) {
        Some(tex) => paint_texture(p, rect, tex, pal),
        None => art_placeholder(p, rect, t, pal),
    }
}

/// 正方形の枠に画像を中央で切り抜いて貼る。
pub(super) fn paint_texture(p: &egui::Painter, rect: egui::Rect, tex: egui::TextureId, pal: &Pal) {
    let size = p.ctx().tex_manager().read().meta(tex).map(|m| m.resolution).unwrap_or([1, 1]);
    let (w, h) = (size[0].max(1) as f32, size[1].max(1) as f32);
    let uv = if w > h {
        let m = (1.0 - h / w) * 0.5;
        egui::Rect::from_min_max(egui::pos2(m, 0.0), egui::pos2(1.0 - m, 1.0))
    } else {
        let m = (1.0 - w / h) * 0.5;
        egui::Rect::from_min_max(egui::pos2(0.0, m), egui::pos2(1.0, 1.0 - m))
    };
    let radius = CornerRadius::same(pal.radius.min(8));
    p.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(tex, uv));
}

/// アルバムアートの代わり: アルバム (なければアーティスト) ごとに決まる色のグラデーションと頭文字。
pub(super) fn art_placeholder(p: &egui::Painter, rect: egui::Rect, t: &LibraryTrack, pal: &Pal) {
    let key = if t.album.is_empty() { &t.artist } else { &t.album };
    art_seeded(p, rect, hash_str(key), &t.title, pal);
    if t.lyrics == LyricsKind::None {
        return;
    }
    // 歌詞ファイルありの印
    let r = rect.width() * 0.12;
    p.circle_filled(rect.right_bottom() - Vec2::splat(r * 1.6), r.min(5.0), pal.text.gamma_multiply(0.8));
}

pub(super) fn art_seeded(p: &egui::Painter, rect: egui::Rect, seed: u64, title: &str, pal: &Pal) {
    let hue = (seed % 360) as f32 / 360.0;
    let a: Color32 = egui::ecolor::Hsva::new(hue, 0.45, 0.42, 1.0).into();
    let b: Color32 = egui::ecolor::Hsva::new((hue + 0.12) % 1.0, 0.55, 0.22, 1.0).into();
    let radius = CornerRadius::same(pal.radius.min(8));
    p.rect_filled(rect, radius, b);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), a);
    mesh.colored_vertex(rect.right_top(), b);
    mesh.colored_vertex(rect.left_bottom(), b);
    mesh.colored_vertex(rect.right_bottom(), b.gamma_multiply(0.7));
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    p.add(mesh);
    let initial: String = title.chars().find(|c| !c.is_whitespace()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
    p.text(rect.center(), Align2::CENTER_CENTER, initial, FontId::new(rect.height() * 0.42, FontFamily::Name(BOLD.into())), Color32::from_white_alpha(200));
}

/// 幅を超える文字列は末尾を「…」にして 1 行で描く。
pub(super) fn clip_text(p: &egui::Painter, left_center: egui::Pos2, text: &str, font: FontId, color: Color32, max_w: f32) {
    if max_w <= 8.0 {
        return;
    }
    let mut job = egui::text::LayoutJob::single_section(text.to_string(), egui::TextFormat::simple(font, color));
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
    let galley = p.layout_job(job);
    p.galley(egui::pos2(left_center.x, left_center.y - galley.size().y * 0.5), galley, color);
}

pub(super) fn hash_str(s: &str) -> u64 {
    // FNV-1a
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

pub(super) fn bold() -> FontFamily {
    FontFamily::Name(BOLD.into())
}

pub(super) fn mmss(t: f64) -> String {
    let s = t.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

pub(super) fn file_label(p: &Path) -> &str {
    p.file_stem().and_then(|s| s.to_str()).unwrap_or("")
}

pub(super) fn install_fonts(ctx: &egui::Context, (regular, bold_face): (Option<FontBytes>, Option<FontBytes>)) {
    let mut defs = egui::FontDefinitions::default();
    let mut bold_list: Vec<String> = Vec::new();
    if let Some(f) = regular {
        defs.font_data.insert("jp".into(), Arc::new(egui::FontData::from_blob(Arc::new(f.data), f.index)));
        defs.families.entry(FontFamily::Proportional).or_default().insert(0, "jp".into());
        defs.families.entry(FontFamily::Monospace).or_default().push("jp".into());
        bold_list.push("jp".into());
    }
    if let Some(f) = bold_face {
        defs.font_data.insert("jp-bold".into(), Arc::new(egui::FontData::from_blob(Arc::new(f.data), f.index)));
        bold_list.insert(0, "jp-bold".into());
    }
    let fallback = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for f in fallback {
        if !bold_list.contains(&f) {
            bold_list.push(f);
        }
    }
    defs.families.insert(FontFamily::Name(BOLD.into()), bold_list);
    ctx.set_fonts(defs);
}

pub(super) fn apply_style(ctx: &egui::Context, theme: UiTheme) {
    let pal = Pal::of(theme);
    let mut v = egui::Visuals::dark();
    v.panel_fill = pal.panel;
    v.window_fill = pal.panel.to_opaque();
    v.window_stroke = Stroke::new(1.0, pal.line);
    v.window_corner_radius = CornerRadius::same(pal.radius.saturating_add(2));
    v.extreme_bg_color = pal.bg;
    v.faint_bg_color = pal.panel_hi;
    v.override_text_color = Some(pal.text);
    v.hyperlink_color = pal.accent;
    v.selection.bg_fill = pal.accent.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, pal.accent);
    let r = CornerRadius::same(pal.radius.min(8));
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.line);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.dim);
    v.widgets.inactive.weak_bg_fill = pal.panel_hi;
    v.widgets.inactive.bg_fill = pal.panel_hi;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.hovered.weak_bg_fill = pal.panel_hi.gamma_multiply(1.4);
    v.widgets.hovered.bg_fill = pal.panel_hi.gamma_multiply(1.4);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.accent.gamma_multiply(0.6));
    v.widgets.active.weak_bg_fill = pal.accent.gamma_multiply(0.3);
    v.widgets.active.bg_fill = pal.accent;
    v.widgets.active.bg_stroke = Stroke::new(1.0, pal.accent);
    if theme == UiTheme::Cyberpunk {
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.line);
    }
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(12.0, 5.0);
        s.spacing.interact_size.y = 26.0;
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.0));
    });
}

/// 前景を描くか (W キーのオフと「なし」のどちらでも消える)。
pub(super) fn foreground_on(input: &GuiInput) -> bool {
    input.wire_on && input.foreground != "off"
}

/// 前景の型の選択肢 (自動 = 曲ごとに Visual Score が選ぶ、最後の「なし」で消す)。
pub(super) fn foreground_choices(ui: &mut egui::Ui, current: &str, on: bool, out: &mut Vec<UiAction>) {
    use lucid_core::semantics::ForegroundStyle;
    if ui.selectable_label(on && current == "auto", tr("自動")).on_hover_text(tr("曲の雰囲気に合わせて選ぶ")).clicked() {
        out.push(UiAction::SetForeground("auto".into()));
    }
    for f in ForegroundStyle::ALL {
        if ui.selectable_label(on && current == f.key(), tr(f.label_ja())).clicked() {
            out.push(UiAction::SetForeground(f.key().into()));
        }
    }
    if ui.selectable_label(!on, tr("なし")).clicked() {
        out.push(UiAction::SetForeground("off".into()));
    }
}

/// 中央リングの型の選択肢。
pub(super) fn ring_choices(ui: &mut egui::Ui, current: &str, out: &mut Vec<UiAction>) {
    use lucid_core::semantics::RingStyle;
    if ui.selectable_label(current == "auto", tr("自動")).on_hover_text(tr("曲ごとに選び、サビで切り替える")).clicked() {
        out.push(UiAction::SetRing("auto".into()));
    }
    for r in RingStyle::ALL {
        if ui.selectable_label(current == r.key(), tr(r.label_ja())).clicked() {
            out.push(UiAction::SetRing(r.key().into()));
        }
    }
    if ui.selectable_label(current == "off", tr("なし")).clicked() {
        out.push(UiAction::SetRing("off".into()));
    }
}

