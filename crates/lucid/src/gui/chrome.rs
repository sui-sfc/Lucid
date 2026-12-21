//! 独自のタイトルバー、枠のないウィンドウの端のリサイズ、左のナビ。

use super::*;

pub(super) const APP_ICON_PNG: &[u8] = include_bytes!("../../assets/icon/lucid-64.png");
/// 独自のタイトルバーの高さ
pub(super) const TITLE_H: f32 = 32.0;

/// OS の枠の代わりに描くタイトルバー。空いた所をドラッグで移動、ダブルクリックで最大化、
/// 右クリックで Windows のウィンドウメニュー。右端に最小化・最大化・閉じる。
pub(super) fn title_bar(ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, icon: Option<egui::TextureId>, out: &mut Vec<UiAction>) {
    let ch = input.chrome;
    egui::Panel::top("titlebar")
        .exact_size(TITLE_H)
        .resizable(false)
        .frame(egui::Frame::NONE.fill(pal.panel).stroke(Stroke::new(1.0, pal.line)))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            let bw = 46.0;
            let buttons = egui::Rect::from_min_max(egui::pos2(rect.max.x - bw * 3.0, rect.min.y), rect.max);
            let drag_rect = egui::Rect::from_min_max(rect.min, egui::pos2(buttons.min.x, rect.max.y));
            let drag = ui.interact(drag_rect, egui::Id::unique("titlebar-drag"), Sense::click_and_drag());
            if drag.drag_started_by(egui::PointerButton::Primary) {
                out.push(UiAction::DragWindow);
            }
            if drag.double_clicked() {
                out.push(UiAction::ToggleMaximize);
            }
            if drag.secondary_clicked()
                && let Some(p) = drag.interact_pointer_pos()
            {
                out.push(UiAction::WindowMenu([p.x, p.y]));
            }

            let p = ui.painter();
            let text_c = if ch.focused { pal.text } else { pal.dim };
            let cy = rect.center().y;
            let mut x = rect.min.x + 12.0;
            if let Some(tex) = icon {
                let r = egui::Rect::from_center_size(egui::pos2(x + 9.0, cy), Vec2::splat(18.0));
                let tint = if ch.focused { Color32::WHITE } else { Color32::from_white_alpha(170) };
                p.image(tex, r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
                x += 28.0;
            }
            let name = p.text(egui::pos2(x, cy), Align2::LEFT_CENTER, "Lucid", FontId::new(13.0, bold()), text_c);
            // 再生中の曲名を控えめに添える
            if let Some(n) = &input.now {
                let label = if n.artist.is_empty() { n.title.to_string() } else { format!("{} — {}", n.title, n.artist) };
                let max_w = (drag_rect.max.x - name.max.x - 40.0).max(0.0);
                let galley = p.layout(label, FontId::proportional(12.0), pal.dim, f32::INFINITY);
                if max_w > 60.0 {
                    let clip = egui::Rect::from_min_max(egui::pos2(name.max.x + 14.0, rect.min.y), egui::pos2(name.max.x + 14.0 + max_w, rect.max.y));
                    let fade = galley.size().x > max_w;
                    p.with_clip_rect(clip).galley(egui::pos2(clip.min.x, cy - galley.size().y / 2.0), galley, pal.dim);
                    if fade {
                        // はみ出す分は右端を背景色に溶かす
                        let fr = egui::Rect::from_min_max(egui::pos2(clip.max.x - 32.0, rect.min.y + 1.0), egui::pos2(clip.max.x, rect.max.y - 1.0));
                        let mut mesh = egui::Mesh::default();
                        let bg = pal.panel;
                        mesh.colored_vertex(fr.left_top(), bg.gamma_multiply(0.0));
                        mesh.colored_vertex(fr.right_top(), bg);
                        mesh.colored_vertex(fr.right_bottom(), bg);
                        mesh.colored_vertex(fr.left_bottom(), bg.gamma_multiply(0.0));
                        mesh.add_triangle(0, 1, 2);
                        mesh.add_triangle(0, 2, 3);
                        p.add(mesh);
                    }
                }
            }

            // 最小化・最大化 (元に戻す)・閉じる
            #[derive(Clone, Copy, PartialEq)]
            enum B {
                Min,
                Max,
                Close,
            }
            for (i, b) in [B::Min, B::Max, B::Close].into_iter().enumerate() {
                let r = egui::Rect::from_min_size(egui::pos2(buttons.min.x + bw * i as f32, rect.min.y), Vec2::new(bw, TITLE_H));
                let resp = ui.interact(r, egui::Id::unique(("titlebar-btn", i)), Sense::click());
                let hot = resp.hovered();
                let down = resp.is_pointer_button_down_on();
                if hot || down {
                    let fill = match b {
                        B::Close => Color32::from_rgb(196, 43, 28).gamma_multiply(if down { 0.8 } else { 1.0 }),
                        _ => pal.panel_hi.gamma_multiply(if down { 0.7 } else { 1.0 }),
                    };
                    p.rect_filled(r.shrink2(Vec2::new(0.0, 1.0)), 0.0, fill);
                }
                let c = if b == B::Close && hot { Color32::WHITE } else { text_c };
                let s = Stroke::new(1.1, c);
                let o = r.center();
                let h = 5.0;
                match b {
                    B::Min => {
                        p.line_segment([egui::pos2(o.x - h, o.y), egui::pos2(o.x + h, o.y)], s);
                    }
                    B::Max if ch.maximized => {
                        // 重なった 2 枚の四角 = 元に戻す
                        let back = egui::Rect::from_min_size(egui::pos2(o.x - h + 2.0, o.y - h), Vec2::splat(h * 2.0 - 2.0));
                        let front = egui::Rect::from_min_size(egui::pos2(o.x - h, o.y - h + 2.0), Vec2::splat(h * 2.0 - 2.0));
                        p.line_segment([egui::pos2(back.min.x, back.min.y), egui::pos2(back.max.x, back.min.y)], s);
                        p.line_segment([egui::pos2(back.max.x, back.min.y), egui::pos2(back.max.x, back.max.y)], s);
                        p.rect_stroke(front, CornerRadius::same(1), s, egui::StrokeKind::Middle);
                    }
                    B::Max => {
                        p.rect_stroke(egui::Rect::from_center_size(o, Vec2::splat(h * 2.0)), CornerRadius::same(1), s, egui::StrokeKind::Middle);
                    }
                    B::Close => {
                        p.line_segment([egui::pos2(o.x - h, o.y - h), egui::pos2(o.x + h, o.y + h)], s);
                        p.line_segment([egui::pos2(o.x + h, o.y - h), egui::pos2(o.x - h, o.y + h)], s);
                    }
                }
                let tip = match b {
                    B::Min => tr("最小化"),
                    B::Max if ch.maximized => tr("元に戻す"),
                    B::Max => tr("最大化する"),
                    B::Close => tr("閉じる"),
                };
                let resp = resp.on_hover_text(tip);
                if resp.clicked() {
                    out.push(match b {
                        B::Min => UiAction::MinimizeWindow,
                        B::Max => UiAction::ToggleMaximize,
                        B::Close => UiAction::CloseWindow,
                    });
                }
            }
        });
}

/// 枠のないウィンドウの端と角で、カーソルを変えてドラッグで大きさを変えられるようにする。
pub(super) fn resize_edges(ui: &mut egui::Ui, chrome: WindowChrome, out: &mut Vec<UiAction>) {
    use winit::window::ResizeDirection as D;
    if !chrome.resizable() {
        return;
    }
    let ctx = ui.ctx().clone();
    let Some(p) = ctx.input(|i| i.pointer.latest_pos()) else { return };
    let screen = ctx.content_rect();
    // 端は細く、角は少し広めに取る (zoom で大きくなりすぎないよう OS の論理ピクセル基準)
    let z = ctx.zoom_factor().max(0.1);
    let (edge, corner) = (5.0 / z, 12.0 / z);
    let (l, r, t, b) = (p.x - screen.min.x, screen.max.x - p.x, p.y - screen.min.y, screen.max.y - p.y);
    let near = |d: f32, w: f32| (0.0..w).contains(&d);
    let dir = if near(t, edge) && near(l, corner) || near(l, edge) && near(t, corner) {
        Some((D::NorthWest, egui::CursorIcon::ResizeNorthWest))
    } else if near(t, edge) && near(r, corner) || near(r, edge) && near(t, corner) {
        Some((D::NorthEast, egui::CursorIcon::ResizeNorthEast))
    } else if near(b, edge) && near(l, corner) || near(l, edge) && near(b, corner) {
        Some((D::SouthWest, egui::CursorIcon::ResizeSouthWest))
    } else if near(b, edge) && near(r, corner) || near(r, edge) && near(b, corner) {
        Some((D::SouthEast, egui::CursorIcon::ResizeSouthEast))
    } else if near(t, edge) {
        Some((D::North, egui::CursorIcon::ResizeNorth))
    } else if near(b, edge) {
        Some((D::South, egui::CursorIcon::ResizeSouth))
    } else if near(l, edge) {
        Some((D::West, egui::CursorIcon::ResizeWest))
    } else if near(r, edge) {
        Some((D::East, egui::CursorIcon::ResizeEast))
    } else {
        None
    };
    let Some((d, cursor)) = dir else { return };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        out.push(UiAction::ResizeWindow(d));
    }
}

pub(super) fn nav_panel(ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, out: &mut Vec<UiAction>) {
    let id = egui::Id::unique("nav_expanded");
    let hovered = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let k = ui.ctx().animate_bool_with_time(id.with("anim"), hovered, 0.16);
    let width = 64.0 + 120.0 * k;
    let resp = egui::Panel::left("nav")
        .exact_size(width)
        .resizable(false)
        .frame(egui::Frame::NONE.fill(pal.panel).inner_margin(Margin::symmetric(10, 18)).stroke(Stroke::new(1.0, pal.line)))
        .show(ui, |ui| {
            ui.label(RichText::new(if k > 0.5 { "LUCID" } else { "L" }).family(bold()).size(18.0).color(pal.accent));
            ui.add_space(22.0);
            let items = [
                (ViewMode::Home, "🏠", tr("ホーム")),
                (ViewMode::Library, "♫", tr("ライブラリ")),
                (ViewMode::Stage, "◉", tr("ステージ")),
                (ViewMode::Score, "📊", "Visual Score"),
                (ViewMode::Settings, "⚙", tr("設定")),
            ];
            for (v, icon, label) in items {
                let active = input.view == v;
                let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.0), Sense::click());
                let p = ui.painter();
                if active || r.hovered() {
                    p.rect_filled(rect, CornerRadius::same(pal.radius), if active { pal.panel_hi } else { pal.panel_hi.gamma_multiply(0.6) });
                }
                if active {
                    p.rect_filled(egui::Rect::from_min_size(rect.min + Vec2::new(0.0, 10.0), Vec2::new(3.0, 22.0)), CornerRadius::same(2), pal.accent);
                }
                let c = if active { pal.text } else { pal.dim };
                p.text(egui::pos2(rect.min.x + 22.0, rect.center().y), Align2::CENTER_CENTER, icon, FontId::proportional(18.0), c);
                if k > 0.3 {
                    p.text(egui::pos2(rect.min.x + 44.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), c.gamma_multiply(k));
                }
                if r.clicked() {
                    out.push(UiAction::SwitchView(v));
                }
                let r = if k < 0.3 { r.on_hover_text(label) } else { r };
                let _ = r;
            }
        });
    let over = resp.response.contains_pointer() || ui.ctx().pointer_hover_pos().is_some_and(|p| resp.response.rect.contains(p));
    ui.ctx().data_mut(|d| d.insert_temp(id, over));
}
