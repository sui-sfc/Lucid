//! 設定画面。

use super::*;

impl Gui {
    // ───────────────────────── Settings ─────────────────────────

    pub(super) fn settings(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, out: &mut Vec<UiAction>) {
        egui::CentralPanel::no_frame()
            .frame(egui::Frame::NONE.fill(pal.panel).inner_margin(Margin { left: 24, right: 24, top: 20, bottom: 8 }))
            .show(ui, |ui| {
                ui.label(RichText::new(tr("設定")).family(bold()).size(24.0).color(pal.text));
                ui.add_space(8.0);
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    ui.set_max_width(720.0);
                    self.settings_body(ui, input, pal, out);
                });
            });
    }

    pub(super) fn settings_body(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, out: &mut Vec<UiAction>) {
        section(ui, pal, tr("一般"));
        setting_row(ui, pal, "言語 / Language", |ui| {
            for (k, l) in [("auto", tr("自動 (OS に合わせる)")), ("ja", "日本語"), ("en", "English")] {
                if ui.selectable_label(input.general.language == k, l).clicked() {
                    out.push(UiAction::SetLanguage(k.into()));
                }
            }
        });
        setting_row(ui, pal, tr("UI テーマ"), |ui| {
            for t in [UiTheme::Standard, UiTheme::Cyberpunk] {
                if ui.selectable_label(input.ui_theme == t, t.label()).clicked() {
                    out.push(UiAction::SetUiTheme(t));
                }
            }
        });
        setting_row(ui, pal, tr("起動時の画面"), |ui| {
            for (v, l) in [(ViewMode::Home, tr("ホーム")), (ViewMode::Library, tr("ライブラリ")), (ViewMode::Stage, tr("ステージ"))] {
                if ui.selectable_label(input.default_view == v, l).clicked() {
                    out.push(UiAction::SetDefaultView(v));
                }
            }
        });
        toggle_row(ui, pal, tr("起動時に前回の曲を続きから開く (一時停止で)"), input.general.resume_last, UiAction::ToggleResumeLast, out);

        section(ui, pal, tr("ディスプレイ"));
        setting_row(ui, pal, tr("起動時のウィンドウ"), |ui| {
            for (k, l) in [("remember", tr("前回の大きさ")), ("maximized", tr("最大化")), ("fullscreen", tr("全画面"))] {
                if ui.selectable_label(input.general.window_mode == k, l).clicked() {
                    out.push(UiAction::SetWindowMode(k.into()));
                }
            }
        });
        setting_row(ui, pal, tr("全画面にするディスプレイ"), |ui| {
            let auto = tr("自動 (ウィンドウがあるディスプレイ)");
            let cur = if input.general.monitor.is_empty() { auto } else { input.general.monitor.as_str() };
            egui::ComboBox::from_id_salt("monitor").width(320.0).selected_text(cur).show_ui(ui, |ui| {
                if ui.selectable_label(input.general.monitor.is_empty(), auto).clicked() {
                    out.push(UiAction::SetMonitor(String::new()));
                }
                for m in input.monitors {
                    if ui.selectable_label(input.general.monitor == *m, m).clicked() {
                        out.push(UiAction::SetMonitor(m.clone()));
                    }
                }
            });
        });
        setting_row(ui, pal, tr("ウィンドウの枠"), |ui| {
            for (k, l) in [("custom", tr("Lucid のデザイン")), ("system", tr("Windows 標準"))] {
                if ui.selectable_label((k == "custom") == input.general.custom_frame(), l).clicked() {
                    out.push(UiAction::SetWindowFrame(k.into()));
                }
            }
        });
        setting_row(ui, pal, tr("ステージの表示モード"), |ui| {
            for (k, l) in STAGE_DISPLAYS {
                if ui.selectable_label(input.stage.display == k, tr(l)).on_hover_text(stage_display_help(k)).clicked() {
                    out.push(UiAction::SetStageDisplay(k.into()));
                }
            }
        });
        setting_row(ui, pal, tr("文字の大きさ"), |ui| {
            for (k, l) in [("small", tr("小")), ("medium", tr("中")), ("large", tr("大"))] {
                if ui.selectable_label(input.general.ui_size == k, l).clicked() {
                    out.push(UiAction::SetUiSize(k.into()));
                }
            }
        });
        toggle_row(ui, pal, tr("文字の大きさをウィンドウの大きさに合わせる (4K などで小さくなりすぎない)"), input.general.ui_follow_window, UiAction::ToggleUiFollowWindow, out);
        setting_row(ui, pal, tr("FPS の上限"), |ui| {
            for (n, l) in [(0, tr("なし")), (30, "30"), (60, "60"), (120, "120"), (144, "144")] {
                if ui.selectable_label(input.perf.fps_limit == n, l).clicked() {
                    out.push(UiAction::SetFpsLimit(n));
                }
            }
        });
        toggle_row(ui, pal, tr("垂直同期 (画面のリフレッシュレートに合わせる。オフだとより多く描くがティアリングが出ることがある)"), input.perf.vsync, UiAction::ToggleVsync, out);
        toggle_row(ui, pal, tr("FPS を表示 (F3)"), input.perf.show_fps, UiAction::ToggleShowFps, out);

        section(ui, pal, tr("再生"));
        setting_row(ui, pal, tr("音量"), |ui| {
            let mut v = input.volume;
            if ui.add(egui::Slider::new(&mut v, 0.0..=1.5).custom_formatter(|x, _| format!("{:.0}%", x * 100.0))).changed() {
                out.push(UiAction::SetVolume(v));
            }
        });
        setting_row(ui, pal, tr("リピート"), |ui| {
            for (m, l) in [(RepeatMode::Off, tr("オフ")), (RepeatMode::All, tr("すべて")), (RepeatMode::One, tr("1 曲"))] {
                if ui.selectable_label(input.repeat == m, l).clicked() && input.repeat != m {
                    // CycleRepeat を目的の値になるまで回す
                    let mut cur = input.repeat;
                    while cur != m {
                        out.push(UiAction::CycleRepeat);
                        cur = cur.next();
                    }
                }
            }
        });
        toggle_row(ui, pal, tr("シャッフル"), input.shuffle, UiAction::ToggleShuffle, out);
        toggle_row(ui, pal, tr("曲が終わったら次の曲へ"), input.auto_next, UiAction::ToggleAutoNext, out);
        setting_row(ui, pal, tr("出力デバイス"), |ui| {
            let default_label = tr("既定 (Windows の設定に従う)");
            let current = match input.output_device {
                None => default_label.to_string(),
                Some(id) => input
                    .output_devices
                    .iter()
                    .find(|(d, _)| d == id)
                    .map(|(_, n)| n.clone())
                    .unwrap_or_else(|| tr("見つかりません (既定を使用中)").into()),
            };
            egui::ComboBox::from_id_salt("output-device").width(320.0).selected_text(current).show_ui(ui, |ui| {
                if ui.selectable_label(input.output_device.is_none(), default_label).clicked() {
                    out.push(UiAction::SetOutputDevice(None));
                }
                for (id, name) in input.output_devices {
                    if ui.selectable_label(input.output_device == Some(id.as_str()), name).clicked() {
                        out.push(UiAction::SetOutputDevice(Some(id.clone())));
                    }
                }
            });
            if ui.small_button(tr("更新")).on_hover_text(tr("デバイスの一覧を読み直す")).clicked() {
                out.push(UiAction::RefreshOutputDevices);
            }
        });

        section(ui, pal, tr("映像"));
        setting_row(ui, pal, tr("モード"), |ui| {
            for m in [VisualMode::CyberWire, VisualMode::CyberGrid, VisualMode::Aurora, VisualMode::ScanCity] {
                if ui.selectable_label(input.mode == m, m.label()).clicked() {
                    out.push(UiAction::SetMode(m));
                }
            }
        });
        let fg_on = foreground_on(input);
        setting_row(ui, pal, tr("前景 (歌詞に合わせて動く最前面の表現。W キーでも切り替え)"), |ui| foreground_choices(ui, input.foreground, fg_on, out));
        setting_row(ui, pal, tr("中央のリング"), |ui| ring_choices(ui, input.ring, out));
        setting_row(ui, pal, tr("前景の強さ"), |ui| {
            let mut v = input.wire_intensity;
            let r = ui.add_enabled(fg_on, egui::Slider::new(&mut v, 0.0..=1.5).custom_formatter(|x, _| format!("{:.0}%", x * 100.0)));
            if r.changed() {
                out.push(UiAction::SetWireIntensity(v));
            }
        });
        let vc = input.visual_cfg;
        toggle_row(ui, pal, tr("情景 (曲に合わせた背景の風景。Scene Layer)"), vc.scene_layer, UiAction::ToggleSceneLayer, out);
        setting_row(ui, pal, tr("既定の情景"), |ui| {
            let cur = SceneId::parse(vc.scene.trim()).map_or(tr("自動 (曲ごとに選ぶ)"), |s| tr(s.label_ja()));
            ui.add_enabled_ui(vc.scene_layer, |ui| {
                egui::ComboBox::from_id_salt("default-scene").width(200.0).selected_text(cur).show_ui(ui, |ui| {
                    if ui.selectable_label(SceneId::parse(vc.scene.trim()).is_none(), tr("自動 (曲ごとに選ぶ)")).clicked() {
                        out.push(UiAction::SetDefaultScene("auto".into()));
                    }
                    for sc in SceneId::ALL.into_iter().filter(|s| s.auto_selectable()) {
                        if ui.selectable_label(vc.scene == sc.key(), tr(sc.label_ja())).clicked() {
                            out.push(UiAction::SetDefaultScene(sc.key().into()));
                        }
                    }
                });
            });
        });
        for (param, label, v, max) in [
            (SceneParam::SceneIntensity, tr("情景の強さ"), vc.scene_intensity, 1.5),
            (SceneParam::AbstractIntensity, tr("抽象背景の強さ"), vc.abstract_intensity, 2.0),
            (SceneParam::Saturation, tr("彩度"), vc.saturation, 2.0),
            (SceneParam::CameraMovement, tr("カメラの動き"), vc.camera_movement, 1.0),
            (SceneParam::FilmGrain, tr("フィルムグレイン"), vc.film_grain, 1.0),
        ] {
            setting_row(ui, pal, label, |ui| {
                let mut x = v;
                let r = ui.add_enabled(vc.scene_layer, egui::Slider::new(&mut x, 0.0..=max).custom_formatter(|x, _| format!("{:.0}%", x * 100.0)));
                if r.changed() {
                    out.push(UiAction::SetSceneParam(param, x));
                }
            });
        }
        toggle_row(ui, pal, tr("スキャン都市の計器表示 (時刻・テンポなど)"), vc.scan_hud, UiAction::ToggleScanHud, out);
        toggle_row(ui, pal, tr("スキャン都市: 歌詞をビルの壁に刻む"), vc.scan_lyrics, UiAction::ToggleScanLyrics, out);
        toggle_row(ui, pal, tr("スキャン都市: 一曲で街を横断する飛行ルート (最後は夜明けの郊外へ)"), vc.scan_route, UiAction::ToggleScanRoute, out);
        setting_row(ui, pal, tr("カラーテーマ"), |ui| {
            for t in [Theme::Original, Theme::Cyberpunk, Theme::NeonTokyo, Theme::Matrix] {
                if ui.selectable_label(input.theme == t, t.label()).clicked() {
                    out.push(UiAction::SetTheme(t));
                }
            }
        });
        setting_row(ui, pal, tr("エフェクト強度"), |ui| {
            for f in [FxLevel::Minimal, FxLevel::Normal, FxLevel::Overdrive] {
                if ui.selectable_label(input.fx == f, f.label()).clicked() {
                    out.push(UiAction::SetFx(f));
                }
            }
        });
        setting_row(ui, pal, tr("動きの強さ"), |ui| {
            for m in [MotionLevel::Calm, MotionLevel::Balanced, MotionLevel::Dynamic] {
                if ui.selectable_label(input.motion == m, m.label()).clicked() {
                    out.push(UiAction::SetMotion(m));
                }
            }
        });
        toggle_row(ui, pal, tr("歌詞を表示"), input.show_lyrics, UiAction::ToggleLyrics, out);
        toggle_row(ui, pal, tr("次の歌詞を小さく表示"), input.visual_cfg.show_next_lyric, UiAction::ToggleNextLyric, out);
        toggle_row(ui, pal, tr("曲の展開に合わせた歌詞演出 (カットイン)"), input.lyric_kinetic, UiAction::ToggleLyricKinetic, out);
        toggle_row(ui, pal, tr("ステージで解析情報 (HUD) を表示"), input.show_hud, UiAction::ToggleHud, out);
        setting_row(ui, pal, tr("歌詞の位置"), |ui| {
            for (k, l) in [("bottom", tr("下部")), ("center", tr("中央"))] {
                if ui.selectable_label(input.stage.lyrics_position == k, l).clicked() {
                    out.push(UiAction::SetLyricsPosition(k.into()));
                }
            }
        });

        section(ui, pal, tr("描画と性能"));
        setting_row(ui, pal, tr("情景の解像度"), |ui| {
            let mut x = input.visual_cfg.scene_resolution_scale;
            let r = ui
                .add(egui::Slider::new(&mut x, 0.25..=1.0).custom_formatter(|x, _| format!("{:.0}%", x * 100.0)))
                .on_hover_text(tr("情景を描く内部解像度。下げると軽くなる (ワイヤーと文字は常に画面の解像度)"));
            if r.changed() {
                out.push(UiAction::SetSceneParam(SceneParam::ResolutionScale, x));
            }
        });
        setting_row(ui, pal, tr("ブルーム (発光)"), |ui| {
            let mut b = input.perf.bloom;
            if ui.add(egui::Slider::new(&mut b, 0.0..=2.0).custom_formatter(|x, _| format!("{:.0}%", x * 100.0))).changed() {
                out.push(UiAction::SetBloom(b));
            }
        });
        setting_row(ui, pal, "GPU", |ui| {
            let selected = if input.perf.gpu.is_empty() { trf!("自動 ({})", input.gpu_in_use) } else { input.perf.gpu.clone() };
            egui::ComboBox::from_id_salt("gpu").width(320.0).selected_text(selected).show_ui(ui, |ui| {
                if ui.selectable_label(input.perf.gpu.is_empty(), tr("自動 (高性能な GPU)")).clicked() {
                    out.push(UiAction::SetGpu(String::new()));
                }
                for g in input.gpus {
                    if ui.selectable_label(input.perf.gpu == *g, g).clicked() {
                        out.push(UiAction::SetGpu(g.clone()));
                    }
                }
            });
        });
        setting_row(ui, pal, tr("音声バッファ"), |ui| {
            for (n, l) in [(0, tr("既定")), (256, "256"), (512, "512"), (1024, "1024"), (2048, "2048")] {
                if ui.selectable_label(input.buffer_frames == n, l).on_hover_text(tr("小さいほど映像との遅れが減り、大きいほど音が途切れにくい")).clicked() {
                    out.push(UiAction::SetBufferFrames(n));
                }
            }
        });
        setting_row(ui, pal, tr("解析キャッシュ"), |ui| {
            ui.label(RichText::new(trf!("{} MB 使用中 / 上限", format!("{:.1}", input.cache_bytes as f64 / 1_048_576.0))).color(pal.text).size(13.0));
            egui::ComboBox::from_id_salt("cache-limit").width(90.0).selected_text(format!("{} MB", input.perf.cache_mb)).show_ui(ui, |ui| {
                for mb in [256, 512, 1024, 2048, 4096] {
                    if ui.selectable_label(input.perf.cache_mb == mb, format!("{mb} MB")).clicked() {
                        out.push(UiAction::SetCacheLimit(mb));
                    }
                }
            });
            if ui.small_button(tr("すべて消す")).on_hover_text(tr("曲は次に再生したとき (または裏の解析で) 解析し直します")).clicked() {
                out.push(UiAction::ClearCache);
            }
        });

        section(ui, pal, tr("ライブラリ"));
        if input.folders.is_empty() {
            ui.label(RichText::new(tr("登録されたフォルダはありません")).color(pal.dim));
        }
        for f in input.folders {
            ui.horizontal(|ui| {
                ui.label(RichText::new(f.path.display().to_string()).color(pal.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button(tr("登録を外す…")).clicked() {
                        self.confirm = Some(Confirm::RemoveFolder(f.path.clone()));
                    }
                });
            });
        }
        ui.horizontal(|ui| {
            if ui.button(tr("+ フォルダを追加")).clicked() {
                out.push(UiAction::PickFolder);
            }
            if ui.button(tr("再読み込み")).clicked() {
                out.push(UiAction::RescanLibrary);
            }
        });
        toggle_row(ui, pal, tr("サブフォルダも読み込む"), input.recursive, UiAction::ToggleRecursive, out);
        toggle_row(ui, pal, tr("歌詞ファイル (.lrc / .txt) がある曲だけを取り込む"), input.import_lyrics_only, UiAction::ToggleImportLyricsOnly, out);
        toggle_row(ui, pal, tr("未解析の曲を裏で解析しておく"), input.background_analysis, UiAction::ToggleBackgroundAnalysis, out);

        section(ui, pal, tr("歌詞"));
        toggle_row(ui, pal, tr("見つからないときに LRCLIB で自動で探す (曲名・アーティスト・長さを送信)"), !input.offline, UiAction::ToggleOffline, out);
        setting_row(ui, pal, tr("歌詞フォルダ"), |ui| {
            match input.lyrics_dir {
                Some(d) => {
                    ui.label(RichText::new(d.display().to_string()).color(pal.text).size(13.0));
                    if ui.small_button(tr("解除")).clicked() {
                        out.push(UiAction::ClearLyricsDir);
                    }
                }
                None => {
                    ui.label(RichText::new(tr("指定なし (音声ファイルの隣だけ)")).color(pal.dim).size(13.0));
                }
            }
            if ui.small_button(tr("選ぶ…")).clicked() {
                out.push(UiAction::PickLyricsDir);
            }
        });
        setting_row(ui, pal, tr("言語の優先"), |ui| {
            for (code, label) in [("", tr("指定なし")), ("ja", tr("日本語")), ("en", tr("英語"))] {
                if ui.selectable_label(input.lyrics_lang == code, label).on_hover_text(tr("「曲名.ja.lrc」のように言語の付いたファイルを先に使う")).clicked() {
                    out.push(UiAction::SetLyricsLang(code.into()));
                }
            }
        });
        ui.label(RichText::new(tr("歌詞はライブラリで曲を右クリック →「歌詞を入力・編集…」から手で入れることもできます。")).color(pal.dim).size(12.5));

        section(ui, pal, tr("AI (任意)"));
        ui.label(
            RichText::new(tr("LLM は演出のパラメータを決めるだけで、映像は Lucid が描きます。使わなくてもすべての機能が動きます。"))
                .color(pal.dim)
                .size(12.5),
        );
        ui.add_space(4.0);
        toggle_row(ui, pal, tr("LLM で歌詞を解析する"), input.llm_enabled, UiAction::ToggleLlm, out);
        setting_row(ui, pal, "Provider", |ui| {
            let current = AI_PROVIDERS.iter().find(|(k, ..)| *k == input.ai_provider).map(|(_, l, _)| tr(l)).unwrap_or(tr("自動"));
            egui::ComboBox::from_id_salt("ai-provider").width(260.0).selected_text(current).show_ui(ui, |ui| {
                for (key, label, endpoint) in AI_PROVIDERS {
                    if ui.selectable_label(input.ai_provider == key, tr(label)).clicked() {
                        if key != "custom" {
                            // 入力欄にも既定の URL を出す
                            self.llm_edit[0] = endpoint.unwrap_or("").to_string();
                        }
                        out.push(UiAction::SetAiProvider(key.into()));
                    }
                }
            });
        });
        let fields = [
            (LlmField::Endpoint, tr("エンドポイント"), tr("空欄ならローカル (Ollama / LM Studio / llama.cpp) を自動で探す")),
            (LlmField::Model, tr("モデル"), tr("空欄ならサーバーのモデルから選ぶ")),
            (LlmField::ApiKey, tr("API キー"), tr("Windows の資格情報マネージャーに保存します")),
        ];
        for (i, (field, label, hint)) in fields.into_iter().enumerate() {
            setting_row(ui, pal, label, |ui| {
                let is_key = field == LlmField::ApiKey;
                let hint = if is_key && input.llm_key_display != "(NONE)" { trf!("設定済み {}", input.llm_key_display) } else { hint.to_string() };
                let r = ui.add(egui::TextEdit::singleline(&mut self.llm_edit[i]).password(is_key).hint_text(hint).desired_width(360.0));
                let commit = r.lost_focus() || (r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                if commit && (!is_key || !self.llm_edit[i].is_empty()) {
                    out.push(UiAction::SetLlmField(field, self.llm_edit[i].trim().to_string()));
                    if is_key {
                        self.llm_edit[i].clear();
                    }
                }
                if is_key && input.llm_key_display != "(NONE)" && ui.small_button(tr("削除")).clicked() {
                    out.push(UiAction::SetLlmField(field, String::new()));
                }
            });
        }
        ui.horizontal(|ui| {
            if ui.button(tr("接続テスト")).clicked() {
                out.push(UiAction::TestLlmConnection);
            }
            if ui
                .add_enabled(input.now.is_some(), egui::Button::new(tr("再生中の曲を解析し直す")))
                .on_hover_text(tr("モデルや API を変えたあとに使います (Visual Stage では R キー)"))
                .clicked()
            {
                out.push(UiAction::Reanalyze);
            }
            if let Some(s) = input.llm_test_status {
                let c = if s.starts_with("OK") { pal.ok } else if s.starts_with("ERR") { pal.bad } else { pal.dim };
                ui.label(RichText::new(s).color(c));
            }
        });
        if let Some(s) = input.llm_status {
            ui.label(RichText::new(s).color(pal.dim).size(12.5));
        }
        ui.add_space(6.0);
        ui.label(RichText::new(tr("LLM に送るデータ")).color(pal.text).size(14.0));
        ui.add_enabled(false, egui::Checkbox::new(&mut true, tr("歌詞 (解析に必須)")));
        let mut music = input.ai_send_music;
        if ui.checkbox(&mut music, tr("曲の解析結果 (BPM・キー・コード進行・区間・エネルギー・転調)")).on_hover_text(tr("オフにすると歌詞だけで解析します")).changed() {
            out.push(UiAction::ToggleSendMusic);
        }
        ui.label(
            RichText::new(tr("曲名・アーティスト名・ファイルの場所・音声ファイルは送りません。手元の LLM (localhost) なら外へは何も出ません。"))
                .color(pal.dim)
                .size(12.5),
        );

        section(ui, pal, tr("キーボード"));
        for (k, d) in [
            ("Space", tr("再生 / 一時停止")),
            ("Ctrl + O", tr("ファイルを開く")),
            ("Ctrl + Shift + O", tr("フォルダを追加")),
            ("Ctrl + F", tr("検索")),
            ("Ctrl + 1 / 2 / 3", tr("ホーム / ライブラリ / ステージ")),
            ("Ctrl + ,", tr("設定")),
            ("F11", tr("全画面")),
            ("Esc", tr("全画面解除 / ステージを閉じる")),
            ("← / →", tr("5 秒シーク")),
            ("↑ / ↓", tr("音量")),
            ("M", tr("ミュート")),
            ("V / T / G", tr("ステージ: モード / カラーテーマ / エフェクト強度")),
        ] {
            setting_row(ui, pal, k, |ui| {
                ui.label(RichText::new(d).color(pal.dim));
            });
        }
        ui.add_space(24.0);
    }
}
