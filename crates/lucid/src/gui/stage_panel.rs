//! Visual Stage の右上パネルと Desktop モードの小窓の操作。

use super::*;

pub(super) fn stage_display_help(k: &str) -> &'static str {
    match k {
        "immersive" => tr("操作 UI と解析情報を隠し、画面の端にカーソルを寄せたときだけ出す"),
        "fullscreen" => tr("ステージを開くと全画面にする"),
        "desktop" => tr("小さな常時最前面のウィンドウにする。映像をドラッグで移動"),
        _ => tr("マウスを動かすと操作 UI を出す"),
    }
}

/// Stage 右上: 表示モード・映像・設定への入口 (要件定義書 8.6)。
pub(super) fn stage_quick_panel(ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, alpha: f32, out: &mut Vec<UiAction>) {
    egui::Area::new(egui::Id::unique("stage-quick"))
        .anchor(egui::Align2::RIGHT_TOP, Vec2::new(-16.0, 16.0 + if input.chrome.title_bar() { TITLE_H } else { 0.0 }))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .show(ui.ctx(), |ui| {
            ui.multiply_opacity(alpha);
            egui::Frame::NONE
                .fill(pal.panel.gamma_multiply(0.92))
                .stroke(Stroke::new(1.0, pal.line))
                .corner_radius(CornerRadius::same(pal.radius))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.menu_button(trf!("映像: {}", input.mode.label()), |ui| {
                            if ui.checkbox(&mut input.visual_cfg.scene_layer.clone(), tr("情景")).clicked() {
                                out.push(UiAction::ToggleSceneLayer);
                            }
                            if input.visual_cfg.scene_layer {
                                let auto = SceneId::parse(input.visual_cfg.scene.trim()).is_none();
                                if ui.selectable_label(auto, tr("自動 (曲ごとに選ぶ)")).clicked() {
                                    out.push(UiAction::SetDefaultScene("auto".into()));
                                }
                                for sc in SceneId::ALL.into_iter().filter(|s| s.auto_selectable()) {
                                    if ui.selectable_label(input.visual_cfg.scene == sc.key(), tr(sc.label_ja())).clicked() {
                                        out.push(UiAction::SetDefaultScene(sc.key().into()));
                                    }
                                }
                            }
                            ui.separator();
                            for m in [VisualMode::CyberWire, VisualMode::CyberGrid, VisualMode::Aurora, VisualMode::ScanCity] {
                                if ui.selectable_label(input.mode == m, m.label()).clicked() {
                                    out.push(UiAction::SetMode(m));
                                }
                            }
                            ui.separator();
                            for t in [Theme::Original, Theme::Cyberpunk, Theme::NeonTokyo, Theme::Matrix] {
                                if ui.selectable_label(input.theme == t, t.label()).clicked() {
                                    out.push(UiAction::SetTheme(t));
                                }
                            }
                            ui.separator();
                            for f in [FxLevel::Minimal, FxLevel::Normal, FxLevel::Overdrive] {
                                if ui.selectable_label(input.fx == f, f.label()).clicked() {
                                    out.push(UiAction::SetFx(f));
                                }
                            }
                        });
                        ui.menu_button(tr("前景"), |ui| {
                            let fg_on = foreground_on(input);
                            ui.vertical(|ui| foreground_choices(ui, input.foreground, fg_on, out));
                            ui.separator();
                            let mut v = input.wire_intensity;
                            if ui.add_enabled(fg_on, egui::Slider::new(&mut v, 0.0..=1.5).text(tr("強さ")).custom_formatter(|x, _| format!("{:.0}%", x * 100.0))).changed() {
                                out.push(UiAction::SetWireIntensity(v));
                            }
                        });
                        ui.menu_button(tr("リング"), |ui| {
                            ui.vertical(|ui| ring_choices(ui, input.ring, out));
                        });
                        ui.menu_button(tr("歌詞"), |ui| {
                            if ui.checkbox(&mut input.show_lyrics.clone(), tr("表示する")).clicked() {
                                out.push(UiAction::ToggleLyrics);
                            }
                            if ui.checkbox(&mut input.visual_cfg.show_next_lyric.clone(), tr("次の歌詞")).clicked() {
                                out.push(UiAction::ToggleNextLyric);
                            }
                            if ui.checkbox(&mut input.lyric_kinetic.clone(), tr("展開に合わせた演出")).clicked() {
                                out.push(UiAction::ToggleLyricKinetic);
                            }
                            ui.separator();
                            for (k, l) in [("bottom", tr("下部")), ("center", tr("中央"))] {
                                if ui.selectable_label(input.stage.lyrics_position == k, l).clicked() {
                                    out.push(UiAction::SetLyricsPosition(k.into()));
                                }
                            }
                        });
                        let cur = STAGE_DISPLAYS.iter().find(|(k, _)| *k == input.stage.display).map_or(tr("標準"), |d| tr(d.1));
                        ui.menu_button(trf!("表示: {}", cur), |ui| {
                            for (k, l) in STAGE_DISPLAYS {
                                if ui.selectable_label(input.stage.display == k, tr(l)).on_hover_text(stage_display_help(k)).clicked() {
                                    out.push(UiAction::SetStageDisplay(k.into()));
                                }
                            }
                            ui.separator();
                            if ui.checkbox(&mut input.show_hud.clone(), tr("解析情報 (HUD)")).clicked() {
                                out.push(UiAction::ToggleHud);
                            }
                        });
                        if icon_button(ui, pal, "⚙", false, tr("設定")).clicked() {
                            out.push(UiAction::SwitchView(ViewMode::Settings));
                        }
                    });
                });
        });
}

/// Desktop モードの小窓に重ねる最小限の操作。
pub(super) fn desktop_bar(ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, alpha: f32, out: &mut Vec<UiAction>) {
    egui::Area::new(egui::Id::unique("desktop-bar"))
        .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -10.0))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .show(ui.ctx(), |ui| {
            ui.multiply_opacity(alpha);
            egui::Frame::NONE
                .fill(pal.panel.gamma_multiply(0.9))
                .stroke(Stroke::new(1.0, pal.line))
                .corner_radius(CornerRadius::same(pal.radius))
                .inner_margin(Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let playing = input.now.as_ref().is_some_and(|n| n.playing);
                        if icon_button(ui, pal, "⏮", false, tr("前の曲")).clicked() {
                            out.push(UiAction::PrevTrack);
                        }
                        if icon_button(ui, pal, if playing { "⏸" } else { "▶" }, true, tr("再生 / 一時停止")).clicked() {
                            out.push(UiAction::TogglePlay);
                        }
                        if icon_button(ui, pal, "⏭", false, tr("次の曲")).clicked() {
                            out.push(UiAction::NextTrack);
                        }
                        if icon_button(ui, pal, "⛶", false, tr("Standard 表示に戻す")).clicked() {
                            out.push(UiAction::SetStageDisplay("standard".into()));
                        }
                        if icon_button(ui, pal, "✕", false, tr("ステージを閉じる")).clicked() {
                            out.push(UiAction::ExitStage);
                        }
                    });
                });
        });
}
