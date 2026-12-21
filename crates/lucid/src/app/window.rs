//! `App`: 画面の切り替え・ステージのウィンドウ・全画面・キー操作・GPU の復帰。

use crate::*;

impl App {
    // ───────────── 画面切替 ─────────────

    pub(crate) fn switch_view(&mut self, v: ViewMode) {
        if v == self.ui.view {
            return;
        }
        if v == ViewMode::Stage {
            self.prev_view = self.ui.view;
        }
        if v == ViewMode::Settings {
            self.output_devices = player::output_devices();
            self.cache_bytes = loader::cache_usage();
            self.monitors = self.window.as_ref().map(|w| w.available_monitors().filter_map(|m| m.name()).collect()).unwrap_or_default();
        }
        let leaving_stage = self.ui.view == ViewMode::Stage;
        if leaving_stage
            && let Some(w) = &self.window
            && w.fullscreen().is_some()
        {
            w.set_fullscreen(None);
        }
        self.ui.set_view(v);
        self.apply_stage_window();
    }

    pub(crate) fn exit_stage(&mut self) {
        if let Some(w) = &self.window
            && w.fullscreen().is_some()
        {
            w.set_fullscreen(None);
        }
        let back = if self.prev_view == ViewMode::Stage { ViewMode::Home } else { self.prev_view };
        self.ui.set_view(back);
        self.apply_stage_window();
    }

    /// Stage の表示モードに合わせてウィンドウを変える (要件定義書 8.6)。
    /// Fullscreen は全画面に、Desktop は枠のない小さな常時最前面の窓にする。Stage を出たら元に戻す。
    pub(crate) fn apply_stage_window(&mut self) {
        use winit::dpi::{LogicalSize, PhysicalPosition};
        use winit::window::WindowLevel;
        let Some(w) = self.window.clone() else { return };
        let in_stage = self.ui.view == ViewMode::Stage;
        let display = self.cfg.stage.display.as_str();
        let want_desktop = in_stage && display == "desktop";
        if want_desktop && self.desktop_restore.is_none() {
            self.desktop_restore = Some(WindowRestore { pos: w.outer_position().ok(), size: w.inner_size(), maximized: w.is_maximized() });
            w.set_fullscreen(None);
            w.set_maximized(false);
            w.set_decorations(false);
            w.set_min_inner_size(Some(LogicalSize::new(240.0, 135.0)));
            w.set_window_level(WindowLevel::AlwaysOnTop);
            let [dw, dh] = self.cfg.stage.desktop_size;
            let _ = w.request_inner_size(LogicalSize::new(dw.clamp(240.0, 1600.0), dh.clamp(135.0, 900.0)));
            let pos = self.cfg.stage.desktop_pos.map(|[x, y]| PhysicalPosition::new(x, y)).or_else(|| {
                // 既定は今のモニターの右下
                let m = w.current_monitor()?;
                let (mp, ms, sf) = (m.position(), m.size(), m.scale_factor());
                let (pw, ph) = ((dw * sf) as i32, (dh * sf) as i32);
                let margin = (32.0 * sf) as i32;
                Some(PhysicalPosition::new(mp.x + ms.width as i32 - pw - margin, mp.y + ms.height as i32 - ph - margin * 2))
            });
            if let Some(p) = pos {
                w.set_outer_position(p);
            }
        } else if !want_desktop && let Some(r) = self.desktop_restore.take() {
            // 小窓の位置と大きさを覚えておく
            if let Ok(p) = w.outer_position() {
                self.cfg.stage.desktop_pos = Some([p.x, p.y]);
            }
            let s = w.inner_size().to_logical::<f64>(w.scale_factor());
            self.cfg.stage.desktop_size = [s.width, s.height];
            config::save_stage(&self.cfg.stage);
            w.set_window_level(WindowLevel::Normal);
            w.set_decorations(!self.cfg.general.custom_frame());
            w.set_min_inner_size(Some(LogicalSize::new(720.0, 480.0)));
            let _ = w.request_inner_size(r.size);
            if let Some(p) = r.pos {
                w.set_outer_position(p);
            }
            if r.maximized {
                w.set_maximized(true);
            }
        }
        if in_stage && display == "fullscreen" && w.fullscreen().is_none() {
            w.set_fullscreen(Some(self.fullscreen_on(&w)));
        }
    }

    /// 全画面の行き先。設定で選んだディスプレイが見つからなければウィンドウがあるディスプレイ
    pub(crate) fn fullscreen_on(&self, w: &Window) -> Fullscreen {
        let name = &self.cfg.general.monitor;
        Fullscreen::Borderless(w.available_monitors().find(|m| !name.is_empty() && m.name().as_deref() == Some(name)))
    }

    pub(crate) fn title(&self) -> String {
        match &self.song {
            Some(s) => {
                let m = &s.score.meta;
                match (&m.title, &m.artist) {
                    (Some(t), Some(a)) => format!("{t} — {a} | Lucid"),
                    (Some(t), None) => format!("{t} | Lucid"),
                    _ => format!("{} | Lucid", file_name(&s.path)),
                }
            }
            None => "Lucid".into(),
        }
    }

    pub(crate) fn on_key(&mut self, key: &Key) {
        self.last_input = Instant::now();
        let ctrl = self.modifiers.control_key() || self.modifiers.super_key();
        let shift = self.modifiers.shift_key();

        if ctrl {
            if let Key::Character(c) = key {
                match c.to_lowercase().as_str() {
                    "1" => self.switch_view(ViewMode::Home),
                    "2" => self.switch_view(ViewMode::Library),
                    "3" => self.switch_view(ViewMode::Stage),
                    "4" => self.switch_view(ViewMode::Score),
                    "," => self.switch_view(ViewMode::Settings),
                    "f" => {
                        self.switch_view(ViewMode::Library);
                        if let Some(g) = &mut self.gui {
                            g.focus_search();
                        }
                    }
                    "o" if shift => self.pick_folder_dialog(),
                    "o" => self.open_dialog(),
                    _ => {}
                }
            }
            return;
        }

        let in_stage = self.ui.view == ViewMode::Stage;
        match key {
            Key::Named(NamedKey::Tab) => {
                if in_stage {
                    self.exit_stage();
                } else {
                    self.switch_view(ViewMode::Stage);
                }
            }
            Key::Named(NamedKey::Space) => self.handle_action(UiAction::TogglePlay),
            Key::Named(NamedKey::F3) => self.handle_action(UiAction::ToggleShowFps),
            Key::Named(NamedKey::ArrowLeft) => {
                if let Some(s) = &self.song {
                    s.source.seek(s.source.position() - 5.0);
                }
            }
            Key::Named(NamedKey::ArrowRight) => {
                if let Some(s) = &self.song {
                    s.source.seek(s.source.position() + 5.0);
                }
            }
            Key::Named(NamedKey::ArrowUp) => {
                let v = (self.volume + 0.05).min(1.5);
                self.set_volume(v, true);
                self.ui.notify(trf!("音量 {}%", format!("{:.0}", self.volume * 100.0)));
            }
            Key::Named(NamedKey::ArrowDown) => {
                let v = (self.volume - 0.05).max(0.0);
                self.set_volume(v, true);
                self.ui.notify(trf!("音量 {}%", format!("{:.0}", self.volume * 100.0)));
            }
            Key::Named(NamedKey::F11) => self.toggle_fullscreen(),
            Key::Named(NamedKey::Escape) => {
                if self.window.as_ref().is_some_and(|w| w.fullscreen().is_some()) {
                    if let Some(w) = &self.window {
                        w.set_fullscreen(None);
                    }
                } else if in_stage {
                    self.exit_stage();
                }
            }
            Key::Character(c) => match c.to_lowercase().as_str() {
                "m" => self.toggle_mute(),
                "[" => self.handle_action(UiAction::PrevTrack),
                "]" => self.handle_action(UiAction::NextTrack),
                // 映像の切替は Stage でだけ受け付ける (操作画面での誤操作を避ける)
                "f" if in_stage => self.toggle_fullscreen(),
                "h" if in_stage => self.handle_action(UiAction::ToggleHud),
                "w" if in_stage => self.handle_action(UiAction::ToggleWire),
                "l" if in_stage => self.handle_action(UiAction::ToggleLyrics),
                "v" if in_stage => self.handle_action(UiAction::SetMode(self.mode.next())),
                "t" if in_stage => self.handle_action(UiAction::SetTheme(self.theme.next())),
                "g" if in_stage => self.handle_action(UiAction::SetFx(self.fx_level.next())),
                "r" if in_stage => self.handle_action(UiAction::Reanalyze),
                _ => {}
            },
            _ => {}
        }
    }

    pub(crate) fn toggle_fullscreen(&self) {
        if let Some(w) = &self.window {
            w.set_fullscreen(match w.fullscreen() {
                Some(_) => None,
                None => Some(self.fullscreen_on(w)),
            });
        }
    }

    /// GPU デバイスを失ったら、描画とその上の egui を作り直す。
    pub(crate) fn recover_gpu(&mut self) {
        // 作り直しに失敗したときは 1 秒おきにやり直す
        let need = match &self.renderer {
            Some(r) => r.is_lost(),
            None => self.window.is_some() && self.gpu_retry_at.is_none_or(|t| t.elapsed() > Duration::from_secs(1)),
        };
        if !need {
            return;
        }
        self.gpu_retry_at = Some(Instant::now());
        let (Some(window), Some(display)) = (self.window.clone(), self.display.clone()) else { return };
        // 古いデバイスの資源を先に捨てる
        self.gui = None;
        self.renderer = None;
        let perf = &self.cfg.performance;
        match pollster::block_on(Renderer::new(window.clone(), display, &perf.gpu, perf.vsync)) {
            Ok(mut r) => {
                r.set_scene_scale(self.cfg.visual.scene_scale());
                self.city_art_sent = false;
                self.gui = Some(Gui::new(&window, r.ui_fonts()));
                self.renderer = Some(r);
                self.ui.notify(tr("GPU をリセットしたので描画を作り直しました"));
            }
            Err(e) => eprintln!("GPU を作り直せません: {e:#}"),
        }
    }

}
