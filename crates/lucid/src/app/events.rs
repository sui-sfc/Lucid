//! `App`: winit のイベント (起動・ウィンドウ・裏スレッドからの通知) を受ける。

use crate::*;

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let g = &self.cfg.general;
        let [w, h] = g.window_size.filter(|_| g.window_mode == "remember").unwrap_or([1280.0, 760.0]);
        let mut attrs = Window::default_attributes()
            .with_title("Lucid")
            // 既定は OS の枠を消して Lucid のタイトルバーを描く (設定で Windows 標準に戻せる)
            .with_decorations(!g.custom_frame())
            .with_inner_size(winit::dpi::LogicalSize::new(w.max(720.0), h.max(480.0)))
            .with_min_inner_size(winit::dpi::LogicalSize::new(720.0, 480.0));
        match g.window_mode.as_str() {
            "maximized" => attrs = attrs.with_maximized(true),
            "fullscreen" => {
                let m = el.available_monitors().find(|m| !g.monitor.is_empty() && m.name().as_deref() == Some(g.monitor.as_str()));
                attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(m)));
            }
            _ => {}
        }
        #[cfg(windows)]
        {
            use winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
            // 枠を消しても影と角丸 (Windows 11) は残す
            attrs = attrs.with_undecorated_shadow(true).with_corner_preference(CornerPreference::Round);
        }
        let window = Arc::new(el.create_window(attrs).expect("ウィンドウを作れません"));
        set_window_icon(&window);
        self.display = Some(el.owned_display_handle());
        let perf = &self.cfg.performance;
        match pollster::block_on(Renderer::new(window.clone(), el.owned_display_handle(), &perf.gpu, perf.vsync)) {
            Ok(mut r) => {
                r.set_scene_scale(self.cfg.visual.scene_scale());
                self.city_art_sent = false;
                self.gui = Some(Gui::new(&window, r.ui_fonts()));
                self.renderer = Some(r);
            }
            Err(e) => {
                rfd::MessageDialog::new().set_title("Lucid").set_description(trf!("GPU を初期化できません: {}", format!("{:#}", e))).show();
                el.exit();
                return;
            }
        }
        self.window = Some(window);
        // 起動時の画面が Stage なら、表示モード (全画面・小窓) も合わせる
        self.apply_stage_window();

        // 登録フォルダを起動直後に読み直す (一覧は DB から先に出ている)
        self.scan_all();
        self.refresh_batch();
        if let Some((p, pos)) = self.resume.take() {
            self.start_at = pos;
            self.start_paused = true;
            self.open(p, false);
        }
        if let Some((p, force)) = self.initial.take() {
            if p.is_dir() {
                self.add_folder(p);
            } else {
                self.add_file(&p);
                self.open(p, force);
            }
        }
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, ev: AppEvent) {
        match ev {
            AppEvent::Load(gen_, lev)
                if gen_ != self.generation.load(Ordering::SeqCst) && matches!(lev, LoadEvent::Progress(_) | LoadEvent::Done(_) | LoadEvent::Failed(_)) => {}
            AppEvent::Load(_, lev) => match lev {
                LoadEvent::Progress(msg) => self.status = Some(msg),
                LoadEvent::Done(l) => self.on_loaded(*l),
                LoadEvent::LlmStatus(path, msg) => {
                    if self.song.as_ref().is_some_and(|s| s.path == path) {
                        self.llm_status = Some(msg);
                    }
                }
                LoadEvent::Refined(path, score) => {
                    if let Some(s) = self.song.as_mut().filter(|s| s.path == path) {
                        s.score = *score;
                    }
                }
                LoadEvent::Failed(e) => {
                    self.loading = false;
                    self.batch.set_paused(false);
                    if let Some(p) = self.pending_path.take() {
                        self.set_analysis(&p, AnalysisState::Failed);
                    }
                    self.status = Some(trf!("読み込みに失敗しました: {}", e));
                    self.ui.notify(tr("曲を読み込めませんでした"));
                }
            },
            AppEvent::Library(res) => self.on_scanned(res),
            AppEvent::Batch(ev) => self.on_batch(ev),
            AppEvent::LlmTestDone(res) => {
                self.llm_test_status = Some(match res {
                    Ok(info) => format!("OK: {info}"),
                    Err(e) => format!("ERR: {e}"),
                });
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // 操作画面では先に egui へ渡す
        let gui_consumed = match (&mut self.gui, &self.window) {
            (Some(g), Some(w)) => g.on_window_event(w, &event),
            _ => false,
        };
        match event {
            WindowEvent::CloseRequested => self.quit(el),
            WindowEvent::Focused(f) => self.focused = f,
            WindowEvent::Resized(s) => {
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(s.width, s.height);
                }
            }
            WindowEvent::DroppedFile(p) => {
                if p.is_dir() {
                    self.add_folder(p);
                } else if library::is_audio_file(&p) {
                    self.add_file(&p);
                    self.open(p, false);
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let typing = self.gui.as_ref().is_some_and(|g| g.wants_keyboard());
                // Tab は egui がフォーカス移動に使ってしまうので、文字入力中でなければ先に画面切替に使う
                let is_tab = matches!(event.logical_key, Key::Named(NamedKey::Tab));
                if !typing && (!gui_consumed || is_tab) {
                    self.on_key(&event.logical_key);
                }
            }
            WindowEvent::CursorMoved { .. } => {
                self.last_input = Instant::now();
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                self.last_input = Instant::now();
                let pressed = state == ElementState::Pressed;
                self.ui.mouse_down = pressed;
                if !pressed && self.volume_dirty {
                    self.flush_audio_prefs();
                }
            }
            WindowEvent::RedrawRequested => self.frame(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.quit_requested {
            self.quit_requested = false;
            self.quit(el);
            return;
        }
        let Some(w) = &self.window else { return };
        let limit = self.cfg.performance.fps_limit;
        if limit == 0 {
            el.set_control_flow(ControlFlow::Poll);
            w.request_redraw();
            return;
        }
        // FPS 上限: 次の描画時刻まで待つ
        let now = Instant::now();
        if now >= self.next_frame_at {
            let step = Duration::from_secs_f64(1.0 / limit as f64);
            self.next_frame_at = (self.next_frame_at + step).max(now);
            w.request_redraw();
        }
        el.set_control_flow(ControlFlow::WaitUntil(self.next_frame_at));
    }
}
