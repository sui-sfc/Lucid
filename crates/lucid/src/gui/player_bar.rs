//! 下のミニプレイヤーとキュー。

use super::*;

pub(super) fn mini_player(ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, arts: &mut ArtCache, out: &mut Vec<UiAction>) {
    egui::Panel::bottom("mini_player")
        .exact_size(76.0)
        .resizable(false)
        .frame(egui::Frame::NONE.fill(pal.panel).inner_margin(Margin::symmetric(16, 10)).stroke(Stroke::new(1.0, pal.line)))
        .show(ui, |ui| {
            let full = ui.max_rect();
            let w = full.width();
            let left_w = (w * 0.28).clamp(180.0, 340.0);
            let right_w = (w * 0.22).clamp(170.0, 260.0);
            // 左: 曲情報
            let left = egui::Rect::from_min_size(full.min, Vec2::new(left_w, full.height()));
            ui.scope_builder(egui::UiBuilder::new().max_rect(left).layout(Layout::left_to_right(Align::Center)), |ui| {
                let (art, _) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::hover());
                if let Some(now) = &input.now {
                    if let Some(tex) = arts.get(now.path) {
                        paint_texture(ui.painter(), art, tex, pal);
                    } else {
                        let seed = hash_str(now.album).wrapping_add(hash_str(now.artist));
                        art_seeded(ui.painter(), art, seed, now.title, pal);
                    }
                    ui.vertical(|ui| {
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(RichText::new(now.title).family(bold()).color(pal.text).size(15.0)).truncate());
                        ui.add(egui::Label::new(RichText::new(now.artist).color(pal.dim).size(13.0)).truncate());
                    });
                } else {
                    ui.painter().rect_filled(art, CornerRadius::same(pal.radius.min(8)), pal.panel_hi);
                    if let Some((p, msg)) = input.loading {
                        ui.vertical(|ui| {
                            ui.add_space(4.0);
                            ui.add(egui::Label::new(RichText::new(file_label(p)).color(pal.text)).truncate());
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.add(egui::Label::new(RichText::new(msg).color(pal.dim).size(12.0)).truncate());
                                if ui.small_button(tr("やめる")).on_hover_text(tr("読み込みと解析をやめる")).clicked() {
                                    out.push(UiAction::CancelLoad);
                                }
                            });
                        });
                    } else {
                        ui.add(egui::Label::new(RichText::new(tr("再生していません")).color(pal.dim)).truncate());
                    }
                }
            });

            // 中央: 操作とシークバー
            let mid = egui::Rect::from_min_max(egui::pos2(full.min.x + left_w + 16.0, full.min.y), egui::pos2(full.max.x - right_w - 16.0, full.max.y));
            ui.scope_builder(egui::UiBuilder::new().max_rect(mid).layout(Layout::top_down(Align::Center)), |ui| {
                ui.horizontal(|ui| {
                    let bw = 5.0 * 34.0 + 4.0 * ui.spacing().item_spacing.x;
                    ui.add_space(((ui.available_width() - bw) * 0.5).max(0.0));
                    if icon_button(ui, pal, "⇄", input.shuffle, tr("シャッフル")).clicked() {
                        out.push(UiAction::ToggleShuffle);
                    }
                    if icon_button(ui, pal, "⏮", false, tr("前の曲")).clicked() {
                        out.push(UiAction::PrevTrack);
                    }
                    let playing = input.now.as_ref().is_some_and(|n| n.playing);
                    if icon_button(ui, pal, if playing { "⏸" } else { "▶" }, true, tr("再生 / 一時停止 (Space)")).clicked() {
                        out.push(UiAction::TogglePlay);
                    }
                    if icon_button(ui, pal, "⏹", false, tr("停止 (先頭に戻る)")).clicked() {
                        out.push(UiAction::Stop);
                    }
                    if icon_button(ui, pal, "⏭", false, tr("次の曲")).clicked() {
                        out.push(UiAction::NextTrack);
                    }
                    let rep = match input.repeat {
                        RepeatMode::One => "🔂",
                        _ => "🔁",
                    };
                    if icon_button(ui, pal, rep, input.repeat != RepeatMode::Off, tr("リピート")).clicked() {
                        out.push(UiAction::CycleRepeat);
                    }
                });
                ui.horizontal(|ui| {
                    let (t, dur) = input.now.as_ref().map(|n| (n.t, n.duration)).unwrap_or((0.0, 0.0));
                    ui.label(RichText::new(mmss(t)).color(pal.dim).size(12.0));
                    let tw = ui.available_width() - 48.0;
                    ui.spacing_mut().slider_width = tw.max(60.0);
                    let mut v = t as f32;
                    let max = (dur as f32).max(0.001);
                    let r = ui.add_enabled(dur > 0.0, egui::Slider::new(&mut v, 0.0..=max).show_value(false));
                    if r.drag_stopped() || (r.changed() && !r.dragged()) {
                        out.push(UiAction::SeekTo(v as f64));
                    }
                    ui.label(RichText::new(mmss(dur)).color(pal.dim).size(12.0));
                });
            });

            // 右: 音量とステージ
            let right = egui::Rect::from_min_size(egui::pos2(full.max.x - right_w, full.min.y), Vec2::new(right_w, full.height()));
            ui.scope_builder(egui::UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)), |ui| {
                if input.view == ViewMode::Stage {
                    if ui.add(accent_button(pal, tr("戻る"))).on_hover_text(tr("元の画面に戻る (Esc / Tab)")).clicked() {
                        out.push(UiAction::ExitStage);
                    }
                } else if ui.add(accent_button(pal, tr("ステージ ⛶"))).on_hover_text(tr("映像だけを表示 (Ctrl+3)")).clicked() {
                    out.push(UiAction::SwitchView(ViewMode::Stage));
                }
                ui.spacing_mut().slider_width = 90.0;
                let mut v = input.volume;
                if ui.add(egui::Slider::new(&mut v, 0.0..=1.5).show_value(false)).changed() {
                    out.push(UiAction::SetVolume(v));
                }
                let icon = if input.muted || input.volume <= 0.001 { "🔇" } else { "🔊" };
                if icon_button(ui, pal, icon, false, tr("ミュート (M)")).clicked() {
                    out.push(UiAction::ToggleMute);
                }
            });
        });
}

pub(super) fn queue_panel(ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, out: &mut Vec<UiAction>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr("再生キュー")).family(bold()).size(16.0).color(pal.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !input.queue.is_empty() && ui.small_button(tr("すべて消す")).clicked() {
                out.push(UiAction::QueueClear);
            }
        });
    });
    ui.add_space(6.0);
    if input.queue.is_empty() {
        ui.label(RichText::new(tr("曲を右クリックして「キューに追加」で、次に流す曲を並べられます")).color(pal.dim).size(12.5));
        return;
    }
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for (i, p) in input.queue.iter().enumerate() {
            let t = input.tracks.iter().find(|t| &t.path == p);
            let (title, artist) = t.map(|t| (t.title.as_str(), t.artist.as_str())).unwrap_or((file_label(p), ""));
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{}", i + 1)).color(pal.dim).size(12.0));
                ui.vertical(|ui| {
                    ui.set_width(190.0);
                    ui.add(egui::Label::new(RichText::new(title).color(pal.text)).truncate());
                    ui.add(egui::Label::new(RichText::new(artist).color(pal.dim).size(12.0)).truncate());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("×").on_hover_text(tr("キューから外す")).clicked() {
                        out.push(UiAction::QueueRemove(i));
                    }
                    if i > 0 && ui.small_button("↑").on_hover_text(tr("前へ")).clicked() {
                        out.push(UiAction::QueueMoveUp(i));
                    }
                });
            });
        }
    });
}
