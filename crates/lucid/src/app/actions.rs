//! `App`: 画面の操作 (`UiAction`) を処理する。LLM 設定の保存と接続テストもここ。

use crate::*;

impl App {
    pub(crate) fn handle_actions(&mut self, actions: Vec<UiAction>) {
        for act in actions {
            self.handle_action(act);
        }
    }

    pub(crate) fn handle_action(&mut self, act: UiAction) {
        match act {
            UiAction::SwitchView(v) => self.switch_view(v),
            UiAction::ExitStage => self.exit_stage(),
            UiAction::OpenScore(p) => self.open_score(p),
            UiAction::PlayTrack(p) => {
                if self.song.as_ref().is_some_and(|s| s.path == p) {
                    if let Some(s) = &self.song {
                        s.source.set_playing(!s.source.is_playing());
                    }
                } else {
                    self.open(p, false);
                }
            }
            UiAction::PlayInContext(p) => {
                if let Some(g) = &self.gui {
                    self.play_context = g.visible_order().to_vec();
                }
                self.handle_action(UiAction::PlayTrack(p));
            }
            UiAction::TogglePlay => {
                if let Some(s) = &self.song {
                    s.source.set_playing(!s.source.is_playing());
                } else if let Some(first) = self.play_list().first().cloned() {
                    self.open(first, false);
                }
            }
            UiAction::Stop => {
                if let Some(s) = &self.song {
                    s.source.set_playing(false);
                    s.source.seek(0.0);
                }
            }
            UiAction::PrevTrack => {
                if let Some(s) = &self.song
                    && s.source.position() > 3.0
                {
                    s.source.seek(0.0);
                } else {
                    self.play_adjacent(-1, false);
                }
            }
            UiAction::NextTrack => self.play_adjacent(1, false),
            UiAction::SeekTo(t) => {
                if let Some(s) = &self.song {
                    s.source.seek(t);
                }
            }
            UiAction::SetVolume(v) => {
                let immediate = !self.ui.mouse_down;
                self.set_volume(v, immediate);
            }
            UiAction::ToggleMute => self.toggle_mute(),
            UiAction::PickFolder => self.pick_folder_dialog(),
            UiAction::OpenFile => self.open_dialog(),
            UiAction::AddFiles => self.add_files_dialog(),
            UiAction::RescanLibrary => {
                if self.folders.is_empty() {
                    self.pick_folder_dialog();
                } else {
                    self.scan_all();
                    self.ui.notify(tr("ライブラリを読み直しています"));
                }
            }
            UiAction::RemoveTrack(p) => {
                match &self.db {
                    Some(db) => {
                        let _ = db.hide_track(&p);
                        self.reload_library();
                    }
                    None => self.tracks.retain(|t| t.path != p),
                }
                self.queue.retain(|q| q != &p);
                self.ui.notify(tr("ライブラリから外しました"));
            }
            UiAction::RemoveFolder(f) => {
                match &self.db {
                    Some(db) => {
                        let _ = db.remove_folder(&f);
                        self.reload_library();
                    }
                    None => {
                        self.folders.retain(|x| x.path != f);
                        self.tracks.retain(|t| !t.path.starts_with(&f));
                    }
                }
                self.ui.notify(tr("フォルダの登録を外しました"));
            }
            UiAction::ToggleFilterLyrics => {
                self.filter_lyrics = !self.filter_lyrics;
                self.save_library_prefs();
            }
            UiAction::SetLibraryLayout(l) => {
                self.layout = l;
                self.save_library_prefs();
            }
            UiAction::SetOutputDevice(id) => {
                self.cfg.audio.output_device = id;
                config::save_audio(&self.cfg.audio);
                if let Some(s) = self.song.as_mut() {
                    s.source.set_output_device(self.cfg.audio.output_device.as_deref());
                }
            }
            UiAction::RefreshOutputDevices => self.output_devices = player::output_devices(),
            UiAction::ToggleImportLyricsOnly => {
                self.cfg.library.import_lyrics_only = !self.cfg.library.import_lyrics_only;
                self.save_library_prefs();
                self.scan_all();
                self.ui.notify(if self.cfg.library.import_lyrics_only {
                    tr("歌詞ファイルがある曲だけを取り込み直します")
                } else {
                    tr("すべての曲を取り込み直します")
                });
            }
            UiAction::SaveLyrics(p, text) => self.save_lyrics(&p, &text),
            UiAction::PickLyricsDir => {
                if let Some(d) = rfd::FileDialog::new().set_title(tr("歌詞フォルダを選ぶ")).pick_folder() {
                    self.cfg.lyrics.dir = Some(d);
                    self.apply_lyrics_prefs();
                }
            }
            UiAction::ClearLyricsDir => {
                self.cfg.lyrics.dir = None;
                self.apply_lyrics_prefs();
            }
            UiAction::SetLyricsLang(l) => {
                self.cfg.lyrics.lang = l;
                self.apply_lyrics_prefs();
            }
            UiAction::ToggleBackgroundAnalysis => {
                self.background_analysis = !self.background_analysis;
                self.save_library_prefs();
                self.refresh_batch();
            }
            UiAction::ToggleRecursive => {
                self.recursive = !self.recursive;
                if let Some(db) = &self.db {
                    let _ = db.set_all_recursive(self.recursive);
                    self.folders = db.folders().unwrap_or_default();
                } else {
                    for f in &mut self.folders {
                        f.recursive = self.recursive;
                    }
                }
                self.save_library_prefs();
                self.scan_all();
            }
            UiAction::QueueAdd(p) => {
                self.queue.push(p);
                self.ui.notify(trf!("キューに追加しました ({} 曲)", self.queue.len()));
            }
            UiAction::QueuePlayNext(p) => {
                self.queue.insert(0, p);
                self.ui.notify(tr("次に再生します"));
            }
            UiAction::QueueRemove(i) => {
                if i < self.queue.len() {
                    self.queue.remove(i);
                }
            }
            UiAction::QueueMoveUp(i) => {
                if i > 0 && i < self.queue.len() {
                    self.queue.swap(i - 1, i);
                }
            }
            UiAction::QueueClear => self.queue.clear(),
            UiAction::SetMode(m) => {
                self.mode = m;
                self.visual.set_mode(m);
                self.save_visual_prefs();
                self.ui.notify(trf!("モード: {}", m.label()));
            }
            UiAction::SetTheme(t) => {
                self.theme = t;
                self.visual.set_theme(t);
                self.save_visual_prefs();
                self.ui.notify(trf!("カラーテーマ: {}", t.label()));
            }
            UiAction::SetFx(fx) => {
                self.fx_level = fx;
                self.visual.set_fx_level(fx);
                self.save_visual_prefs();
                self.ui.notify(trf!("エフェクト強度: {}", fx.label()));
            }
            UiAction::SetMotion(m) => {
                self.motion = m;
                self.save_visual_prefs();
            }
            UiAction::SetUiTheme(t) => {
                self.ui_theme = t;
                self.save_visual_prefs();
            }
            UiAction::SetUiSize(k) => {
                self.cfg.general.ui_size = k;
                config::save_general(&self.cfg.general);
            }
            UiAction::ToggleUiFollowWindow => {
                self.cfg.general.ui_follow_window = !self.cfg.general.ui_follow_window;
                config::save_general(&self.cfg.general);
            }
            UiAction::SetLanguage(k) => {
                i18n::set_language(&k);
                self.cfg.general.language = k;
                config::save_general(&self.cfg.general);
            }
            UiAction::SetDefaultView(v) => {
                self.default_view = v;
                self.cfg.general.default_view = view_key(v).into();
                config::save_general(&self.cfg.general);
            }
            UiAction::ToggleWire => {
                self.cfg.visual.wire_layer = !self.cfg.visual.wire_layer;
                // 「なし」を選んでいた状態から W で戻したらワイヤーにする
                if self.cfg.visual.wire_layer && self.cfg.visual.foreground == "off" {
                    self.cfg.visual.foreground = "wire".into();
                }
                self.visual.wire_user = self.cfg.visual.wire_scale();
                self.visual.scene_settings = self.cfg.visual.scene_settings();
                self.ui.notify(if self.cfg.visual.wire_layer { tr("前景: オン") } else { tr("前景: オフ") });
                self.save_visual_prefs();
            }
            UiAction::SetForeground(k) => {
                // 「なし」以外を選んだら前景を表示に戻す (W キーで消していた場合も)
                self.cfg.visual.wire_layer = k != "off";
                self.cfg.visual.foreground = k;
                self.visual.wire_user = self.cfg.visual.wire_scale();
                self.apply_scene_settings();
            }
            UiAction::SetRing(k) => {
                self.cfg.visual.ring = k;
                self.visual.scene_settings = self.cfg.visual.scene_settings();
                self.save_visual_prefs();
            }
            UiAction::ToggleSceneLayer => {
                self.cfg.visual.scene_layer = !self.cfg.visual.scene_layer;
                self.apply_scene_settings();
                self.ui.notify(if self.cfg.visual.scene_layer { tr("情景: オン") } else { tr("情景: オフ") });
            }
            UiAction::ToggleScanLyrics => {
                self.cfg.visual.scan_lyrics = !self.cfg.visual.scan_lyrics;
                self.ui.notify(if self.cfg.visual.scan_lyrics { tr("スキャン都市の歌詞: オン") } else { tr("スキャン都市の歌詞: オフ") });
                self.save_visual_prefs();
            }
            UiAction::ToggleScanRoute => {
                self.cfg.visual.scan_route = !self.cfg.visual.scan_route;
                self.ui.notify(if self.cfg.visual.scan_route { tr("スキャン都市の飛行ルート: オン") } else { tr("スキャン都市の飛行ルート: オフ") });
                self.save_visual_prefs();
            }
            UiAction::ToggleNextLyric => {
                self.cfg.visual.show_next_lyric = !self.cfg.visual.show_next_lyric;
                self.ui.notify(if self.cfg.visual.show_next_lyric { tr("次の歌詞: 表示") } else { tr("次の歌詞: 非表示") });
            }
            UiAction::ToggleScanHud => {
                self.cfg.visual.scan_hud = !self.cfg.visual.scan_hud;
                self.ui.notify(if self.cfg.visual.scan_hud { tr("スキャン都市の計器表示: オン") } else { tr("スキャン都市の計器表示: オフ") });
                self.save_visual_prefs();
            }
            UiAction::SetDefaultScene(k) => {
                self.cfg.visual.scene = k;
                self.apply_scene_settings();
            }
            UiAction::SetSceneParam(p, v) => {
                let c = &mut self.cfg.visual;
                match p {
                    ui::SceneParam::SceneIntensity => c.scene_intensity = v,
                    ui::SceneParam::AbstractIntensity => c.abstract_intensity = v,
                    ui::SceneParam::Saturation => c.saturation = v,
                    ui::SceneParam::CameraMovement => c.camera_movement = v,
                    ui::SceneParam::FilmGrain => c.film_grain = v,
                    ui::SceneParam::ResolutionScale => c.scene_resolution_scale = v,
                }
                self.apply_scene_settings();
            }
            UiAction::SetWireIntensity(v) => {
                self.cfg.visual.wire_intensity = v.clamp(0.0, 1.5);
                self.visual.wire_user = self.cfg.visual.wire_scale();
                self.save_visual_prefs();
            }
            UiAction::ToggleLyricKinetic => {
                self.lyric_kinetic = !self.lyric_kinetic;
                self.save_visual_prefs();
            }
            UiAction::ToggleLyrics => {
                self.show_lyrics = !self.show_lyrics;
                self.save_visual_prefs();
                self.ui.notify(if self.show_lyrics { tr("歌詞: 表示") } else { tr("歌詞: 非表示") });
            }
            UiAction::ToggleHud => {
                self.show_hud = !self.show_hud;
                self.save_visual_prefs();
                self.ui.notify(if self.show_hud { tr("HUD: 表示") } else { tr("HUD: 非表示") });
            }
            UiAction::CycleRepeat => {
                self.repeat = self.repeat.next();
                self.flush_audio_prefs();
            }
            UiAction::ToggleShuffle => {
                self.shuffle = !self.shuffle;
                self.flush_audio_prefs();
            }
            UiAction::ToggleAutoNext => {
                self.auto_next = !self.auto_next;
                self.flush_audio_prefs();
            }
            UiAction::ToggleLlm => {
                self.llm_enabled = !self.llm_enabled;
                self.llm_override.enabled = self.llm_enabled;
                self.cfg.llm.enabled = self.llm_enabled;
                config::save_llm_enabled(self.llm_enabled);
            }
            UiAction::SetLlmField(field, value) => {
                self.set_llm_field_value(field, value);
                self.persist_llm_settings();
                self.llm_test_status = None;
                self.ui.notify(match field {
                    LlmField::Endpoint => tr("エンドポイントを保存しました"),
                    LlmField::Model => tr("モデルを保存しました"),
                    LlmField::ApiKey => tr("API キーを保存しました"),
                });
            }
            UiAction::SetFpsLimit(n) => {
                self.cfg.performance.fps_limit = n;
                config::save_performance(&self.cfg.performance);
            }
            UiAction::ToggleShowFps => {
                self.cfg.performance.show_fps = !self.cfg.performance.show_fps;
                config::save_performance(&self.cfg.performance);
            }
            UiAction::ToggleVsync => {
                self.cfg.performance.vsync = !self.cfg.performance.vsync;
                if let Some(r) = self.renderer.as_mut() {
                    r.set_vsync(self.cfg.performance.vsync);
                }
                config::save_performance(&self.cfg.performance);
            }
            UiAction::SetBloom(b) => {
                self.cfg.performance.bloom = b.clamp(0.0, 2.0);
                self.visual.bloom_scale = self.cfg.performance.bloom;
                config::save_performance(&self.cfg.performance);
            }
            UiAction::SetGpu(name) => {
                self.cfg.performance.gpu = name;
                config::save_performance(&self.cfg.performance);
                self.ui.notify(tr("GPU の変更は次に起動したときに反映されます"));
            }
            UiAction::SetCacheLimit(mb) => {
                self.cfg.performance.cache_mb = mb;
                config::save_performance(&self.cfg.performance);
                if loader::prune_cache(mb as u64 * 1024 * 1024) > 0 {
                    self.sync_analysis_with_cache();
                }
                self.cache_bytes = loader::cache_usage();
            }
            UiAction::ClearCache => {
                let n = loader::clear_cache();
                self.sync_analysis_with_cache();
                self.cache_bytes = loader::cache_usage();
                self.ui.notify(trf!("解析キャッシュを {} 件消しました", n));
            }
            UiAction::SetBufferFrames(n) => {
                self.cfg.audio.buffer_frames = n;
                player::set_buffer_frames(n);
                config::save_audio(&self.cfg.audio);
                // 再生中の曲は出力を開き直して反映する
                if let Some(s) = self.song.as_mut() {
                    s.source.set_output_device(self.cfg.audio.output_device.as_deref());
                }
            }
            UiAction::SetWindowMode(m) => {
                self.cfg.general.window_mode = m;
                config::save_general(&self.cfg.general);
            }
            UiAction::ToggleResumeLast => {
                self.cfg.general.resume_last = !self.cfg.general.resume_last;
                config::save_general(&self.cfg.general);
            }
            UiAction::SetAiProvider(key) => {
                if let Some((_, label, endpoint)) = config::AI_PROVIDERS.iter().find(|(k, ..)| *k == key) {
                    // 「その他」以外は既定の URL を入れる (自動なら空にして手元を探す)
                    if key != "custom" {
                        self.set_llm_field_value(LlmField::Endpoint, endpoint.unwrap_or("").to_string());
                        self.persist_llm_settings();
                    }
                    self.llm_test_status = None;
                    self.ui.notify(trf!("AI の接続先: {}", label));
                }
                self.cfg.ai.provider = key;
                config::save_ai(&self.cfg.ai);
            }
            UiAction::SetStageDisplay(k) => {
                let was_full = self.cfg.stage.display == "fullscreen";
                self.cfg.stage.display = k;
                config::save_stage(&self.cfg.stage);
                if was_full
                    && self.ui.view == ViewMode::Stage
                    && let Some(w) = &self.window
                {
                    w.set_fullscreen(None);
                }
                self.apply_stage_window();
            }
            UiAction::SetLyricsPosition(k) => {
                self.cfg.stage.lyrics_position = k;
                config::save_stage(&self.cfg.stage);
            }
            UiAction::OpenExport(p) => self.request_export(p),
            UiAction::StartExport(p, settings) => self.start_export(p, settings),
            UiAction::CancelExport => {
                if let Some(j) = &self.export_job {
                    j.cancel();
                }
            }
            UiAction::CancelLoad => {
                self.cancel_load();
                self.ui.notify(tr("読み込みをやめました"));
            }
            UiAction::DragWindow => {
                if let Some(w) = &self.window {
                    let _ = w.drag_window();
                }
            }
            UiAction::MinimizeWindow => {
                if let Some(w) = &self.window {
                    w.set_minimized(true);
                }
            }
            UiAction::ToggleMaximize => {
                if let Some(w) = &self.window {
                    w.set_maximized(!w.is_maximized());
                }
            }
            UiAction::CloseWindow => self.quit_requested = true,
            UiAction::ResizeWindow(d) => {
                if let Some(w) = &self.window {
                    let _ = w.drag_resize_window(d);
                }
            }
            UiAction::WindowMenu([x, y]) => {
                if let (Some(w), Some(g)) = (&self.window, &self.gui) {
                    // egui の座標 → ウィンドウの物理ピクセル
                    let k = g.zoom() as f64 * w.scale_factor();
                    w.show_window_menu(winit::dpi::PhysicalPosition::new(x as f64 * k, y as f64 * k));
                }
            }
            UiAction::SetMonitor(m) => {
                self.cfg.general.monitor = m;
                config::save_general(&self.cfg.general);
                // 全画面中ならすぐ移す
                if let Some(w) = self.window.clone()
                    && w.fullscreen().is_some()
                {
                    w.set_fullscreen(Some(self.fullscreen_on(&w)));
                }
            }
            UiAction::SetWindowFrame(k) => {
                self.cfg.general.window_frame = k;
                config::save_general(&self.cfg.general);
                // 小窓 (Desktop) の間は枠なしのまま。戻ったときに反映する
                if self.desktop_restore.is_none()
                    && let Some(w) = &self.window
                {
                    w.set_decorations(!self.cfg.general.custom_frame());
                }
            }
            UiAction::ToggleSendMusic => {
                self.cfg.ai.send_music = !self.cfg.ai.send_music;
                config::save_ai(&self.cfg.ai);
            }
            UiAction::TestLlmConnection => {
                self.persist_llm_settings();
                self.spawn_llm_test();
            }
            UiAction::ToggleOffline => {
                self.offline = !self.offline;
                self.cfg.analysis.offline = self.offline;
                config::save_offline(self.offline);
                self.batch.set_offline(self.offline);
            }
            UiAction::Reanalyze => {
                if let Some(p) = self.song.as_ref().map(|s| s.path.clone()) {
                    self.open(p, true);
                    self.ui.notify(tr("曲を解析し直しています"));
                }
            }
        }
    }

    pub(crate) fn set_llm_field_value(&mut self, field: LlmField, raw: String) {
        let trimmed = raw.trim().to_string();
        let val = (!trimmed.is_empty()).then_some(trimmed);
        match field {
            LlmField::Endpoint => {
                self.llm_override.endpoint = val;
                self.llm_changed.endpoint = true;
            }
            LlmField::Model => {
                self.llm_override.model = val;
                self.llm_changed.model = true;
            }
            LlmField::ApiKey => {
                self.llm_override.api_key = val;
                self.llm_changed.api_key = true;
            }
        }
    }

    pub(crate) fn persist_llm_settings(&mut self) {
        self.llm_override.enabled = self.llm_enabled;
        self.cfg.llm = self.llm_override.clone();
        config::save_llm(&self.llm_override, self.llm_changed);
    }

    pub(crate) fn spawn_llm_test(&mut self) {
        let mut cfg = self.llm_override.clone();
        cfg.enabled = true;
        self.llm_test_status = Some(tr("接続を確認しています…").into());
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let res = LlmClient::connect(&cfg).map(|c| c.summary_label());
            let _ = proxy.send_event(AppEvent::LlmTestDone(res));
        });
    }

}
