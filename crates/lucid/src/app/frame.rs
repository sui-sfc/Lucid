//! `App`: 1 フレームの更新と描画、テレメトリ HUD の文字。

use crate::*;

impl App {
    pub(crate) fn frame(&mut self) {
        self.recover_gpu();
        self.poll_export();
        let now = Instant::now();
        let raw_dt = (now - self.last_frame).as_secs_f32();
        let dt = raw_dt.min(0.1);
        self.last_frame = now;
        // FPS 表示用: 1 フレームの時間をならす
        self.frame_ms = self.frame_ms + (raw_dt * 1000.0 - self.frame_ms) * 0.05;

        // スライダードラッグ中の音量保存は 250ms ごとにまとめて書き戻す
        if self.volume_dirty && !self.ui.mouse_down && self.last_volume_save.elapsed() > Duration::from_millis(250) {
            self.flush_audio_prefs();
        }

        // 曲の自然終了を検出してリピート・連続再生を実行
        let mut finished = false;
        if let Some(s) = self.song.as_mut() {
            let playing = s.source.is_playing();
            let pos = s.source.position();
            let dur = s.source.duration();
            if s.was_playing && !playing && dur > 0.2 && pos >= dur - 0.12 {
                finished = true;
            }
            s.was_playing = playing;
        }
        if finished {
            match self.repeat {
                RepeatMode::One => {
                    if let Some(s) = self.song.as_mut() {
                        s.source.seek(0.0);
                        s.source.set_playing(true);
                        s.was_playing = true;
                    }
                }
                _ if self.auto_next && (!self.queue.is_empty() || !self.tracks.is_empty()) => self.play_adjacent(1, true),
                _ => {}
            }
        }

        let Some(size) = self.renderer.as_ref().map(|r| r.size()) else { return };
        let view = self.ui.view;
        let in_stage = view == ViewMode::Stage;

        let mut text = TextFrame::default();
        let mut spectrum = [0.0f32; BANDS];
        let mut song_t = 0.0;
        let mut song_dur = 0.0;
        let mut playing = false;

        match self.song.as_mut() {
            Some(s) => {
                let t = s.source.position();
                playing = s.source.is_playing();
                song_dur = s.source.duration();
                if let Some((pcm, ch)) = s.source.pcm() {
                    let frame_pos = (t * s.source.sample_rate() as f64) as usize;
                    spectrum = *s.spectrum.update(pcm, ch, frame_pos, if playing { dt } else { dt * 0.3 });
                }
                song_t = t;
                self.visual.scan_lyrics = self.cfg.visual.scan_lyrics;
                self.visual.scan_route = self.cfg.visual.scan_route;
                self.visual.update(Some(&s.score), t, dt, size, playing, &spectrum);

                if in_stage {
                    let (mut lyric, next) = lyric_at(&s.score, t, self.lyric_kinetic);
                    if let Some(l) = &mut lyric {
                        l.center = self.cfg.stage.lyrics_position == "center";
                    }
                    if self.show_lyrics {
                        text.lyric = lyric;
                        text.next_line = if self.cfg.visual.show_next_lyric { next } else { None };
                    }
                    let idle = self.last_input.elapsed() > Duration::from_secs(5);
                    // Immersive と Desktop は UI を最小にするので解析情報も出さない
                    let minimal = matches!(self.cfg.stage.display.as_str(), "immersive" | "desktop");
                    if self.show_hud && !minimal && (!idle || !playing) {
                        let feats = s.spectrum.features;
                        text.hud = Some(hud(s, t, playing, self.mode, self.theme, self.fx_level, &self.visual.globals, feats, self.llm_status.as_deref()));
                        // 左のナビゲーションが出ている間は HUD をその右へずらす
                        let scale = self.window.as_ref().map(|w| w.scale_factor() as f32).unwrap_or(1.0);
                        let zoom = self.gui.as_ref().map_or(1.0, |g| g.zoom());
                        text.hud_left = 26.0 + 72.0 * scale * zoom * self.ui.stage_chrome_alpha;
                    }
                    if !playing && t < 0.01 {
                        text.center = Some(tr("[ Space ] で再生").into());
                    }
                }
            }
            None => {
                self.visual.update(None, 0.0, dt, size, false, &[0.0; BANDS]);
                if in_stage {
                    text.center = Some(match (&self.status, &self.pending_path) {
                        (Some(st), Some(p)) => format!("{}\n{st}", file_name(p)),
                        (Some(st), None) => st.clone(),
                        _ => tr("L U C I D\n\n[Esc] で戻る  /  音声ファイル・フォルダをドロップ").into(),
                    });
                }
            }
        }
        text.beat_pulse = self.visual.globals.beat[1];
        text.beat_phase = self.visual.globals.beat[0];
        text.time = self.visual.globals.res_time[2];
        let mc = self.visual.globals.col_main;
        let ac = self.visual.globals.col_accent;
        text.main_col = [mc[0], mc[1], mc[2]];
        text.accent = [ac[0], ac[1], ac[2]];

        self.ui.update(dt);
        let mut ui_rects = Vec::new();
        // STAGE 画面の歌詞カットイン帯 (CutInLeft/Right, CenterImpact, Side) をテキスト背面へ挿入
        if in_stage && let Some(l) = &text.lyric {
            let banners = lyric_cutin_rects(l, size.0, size.1, text.main_col, text.accent, text.beat_pulse, text.beat_phase, text.time);
            if !banners.is_empty() {
                let mut combined = banners;
                combined.append(&mut ui_rects);
                ui_rects = combined;
            }
        }

        // スキャン都市の計器表示 (映像の一部。Stage だけ)
        if in_stage
            && self.cfg.visual.scan_hud
            && let (Some(cf), Some(s)) = (&self.visual.city, &self.song)
        {
            let weight = self.visual.city_weight();
            if weight > 0.05 {
                let title = s.score.meta.title.clone().unwrap_or_else(|| file_stem(&s.path).to_string());
                let inp = city::HudInput {
                    score: &s.score,
                    t: song_t,
                    title: &title,
                    level: self.visual.globals.energy[0],
                    left: text.hud_left.max(26.0),
                    top_left_free: text.hud.is_none(),
                    alpha: ((weight - 0.05) / 0.5).clamp(0.0, 1.0),
                };
                let (labels, mut rects) = city::hud(cf, &inp, size);
                text.labels = labels;
                ui_rects.append(&mut rects);
            }
        }

        // 操作画面 (egui)。Stage でも同じナビゲーションとミニプレイヤーを重ね、操作がなければ消す
        let mut gui_actions = Vec::new();
        let gui_frame = match (self.gui.take(), self.window.clone()) {
            (Some(mut g), Some(window)) => {
                let now_playing = self.song.as_ref().map(|s| {
                    let t = self.tracks.iter().find(|t| t.path == s.path);
                    NowPlaying {
                        path: &s.path,
                        title: t.map(|t| t.title.as_str()).or(s.score.meta.title.as_deref()).unwrap_or_else(|| file_stem(&s.path)),
                        artist: t.map(|t| t.artist.as_str()).or(s.score.meta.artist.as_deref()).unwrap_or(""),
                        album: t.map(|t| t.album.as_str()).unwrap_or(""),
                        t: song_t,
                        duration: song_dur,
                        playing,
                        score: &s.score,
                    }
                });
                let key_display = self.llm_override.masked_api_key();
                let input = GuiInput {
                    view,
                    ui_theme: self.ui_theme,
                    tracks: &self.tracks,
                    folders: &self.folders,
                    recent: &self.recent,
                    queue: &self.queue,
                    now: now_playing,
                    loading: self.pending_path.as_deref().map(|p| (p, self.status.as_deref().unwrap_or(""))),
                    scanning: self.scans_in_flight > 0,
                    batch_current: self.batch.current(),
                    batch_progress: self.batch.progress(),
                    background_analysis: self.background_analysis,
                    import_lyrics_only: self.cfg.library.import_lyrics_only,
                    lyrics_dir: self.cfg.lyrics.dir.as_deref(),
                    lyrics_lang: &self.cfg.lyrics.lang,
                    ai_provider: &self.cfg.ai.provider,
                    ai_send_music: self.cfg.ai.send_music,
                    perf: &self.cfg.performance,
                    general: &self.cfg.general,
                    buffer_frames: self.cfg.audio.buffer_frames,
                    gpus: self.renderer.as_ref().map(|r| r.adapter_names.as_slice()).unwrap_or(&[]),
                    gpu_in_use: self.renderer.as_ref().map(|r| r.adapter_name.as_str()).unwrap_or(""),
                    cache_bytes: self.cache_bytes,
                    output_devices: &self.output_devices,
                    monitors: &self.monitors,
                    output_device: self.cfg.audio.output_device.as_deref(),
                    score_view: if view == ViewMode::Score { self.score_view_input(song_t) } else { None },
                    scan_error: self.scan_error.as_deref(),
                    volume: self.volume,
                    muted: self.muted,
                    repeat: self.repeat,
                    shuffle: self.shuffle,
                    auto_next: self.auto_next,
                    mode: self.mode,
                    theme: self.theme,
                    fx: self.fx_level,
                    motion: self.motion,
                    lyric_kinetic: self.lyric_kinetic,
                    visual_cfg: &self.cfg.visual,
                    scene: self.cfg.visual.scene_layer.then_some(self.visual.current_scene).flatten(),
                    wire_on: self.cfg.visual.wire_layer,
                    wire_intensity: self.cfg.visual.wire_intensity,
                    foreground: &self.cfg.visual.foreground,
                    ring: &self.cfg.visual.ring,
                    show_lyrics: self.show_lyrics,
                    show_hud: self.show_hud,
                    stage: &self.cfg.stage,
                    llm_enabled: self.llm_enabled,
                    llm_endpoint: self.llm_override.endpoint.as_deref().unwrap_or(""),
                    llm_model: self.llm_override.model.as_deref().unwrap_or(""),
                    llm_key_display: &key_display,
                    llm_test_status: self.llm_test_status.as_deref(),
                    llm_status: self.llm_status.as_deref(),
                    offline: self.offline,
                    recursive: self.recursive,
                    filter_lyrics: self.filter_lyrics,
                    layout: self.layout,
                    default_view: self.default_view,
                    toast: self.ui.toast(),
                    fps: self.cfg.performance.show_fps.then(|| (1000.0 / self.frame_ms.max(0.01), self.frame_ms)),
                    export: self.export_job.as_ref().map(|j| gui::ExportStatus { title: &j.title, progress: j.progress(), eta: j.eta() }),
                    chrome: WindowChrome {
                        custom: !window.is_decorated(),
                        maximized: window.is_maximized(),
                        focused: self.focused,
                        fullscreen: window.fullscreen().is_some(),
                    },
                };
                let out = g.run(&window, &input);
                if let Some(r) = out.visual_rect {
                    self.ui.set_home_viewport(r, size.0, size.1);
                }
                gui_actions = out.actions;
                self.ui.stage_chrome_alpha = out.stage_chrome;
                self.gui = Some(g);
                Some(out.frame)
            }
            (g, _) => {
                self.gui = g;
                None
            }
        };

        // 3D ワイヤー: Home では映像枠の中心へ、Stage では全画面中央へ
        let (view_offset, view_scale) = self.ui.wire_viewport_transform();
        let g = &self.visual.globals;
        let wire_alpha = match view {
            ViewMode::Library | ViewMode::Settings | ViewMode::Score => self.visual.wire_mode * 0.28,
            _ => self.visual.wire_mode,
        };
        let frame = wire::Frame {
            song_t,
            vt: g.res_time[2],
            g,
            aspect: size.0 / size.1.max(1.0),
            spectrum: &spectrum,
            wire_alpha,
            show_hud_frame: in_stage
                && self.show_hud
                && !matches!(self.cfg.stage.display.as_str(), "immersive" | "desktop")
                && self.ui.stage_chrome_alpha < 0.25,
            motion_scale: self.motion.scale(),
            view_offset,
            view_scale,
        };
        self.wire.update(self.song.as_ref().map(|s| &s.score), &frame);

        // スキャン都市のアルバムアート
        if let Some(rx) = &self.city_art_rx
            && let Ok((path, img)) = rx.try_recv()
        {
            self.city_art_rx = None;
            if self.song.as_ref().is_some_and(|s| s.path == path) {
                self.city_art = img;
                self.city_art_sent = false;
            }
        }
        if !self.city_art_sent && let Some(r) = self.renderer.as_mut() {
            r.set_city_art(self.city_art.as_ref().map(|a| (a.rgba.as_slice(), a.size[0] as u32, a.size[1] as u32)));
            self.visual.city_art = self.city_art.is_some();
            self.city_art_sent = true;
        }

        if let Some(renderer) = self.renderer.as_mut() {
            let mode = match self.visual.foreground {
                Some(lucid_core::semantics::ForegroundStyle::Wire) => wire::SegMode::Wire,
                Some(lucid_core::semantics::ForegroundStyle::Constellation) => wire::SegMode::Constellation,
                _ => wire::SegMode::HudOnly,
            };
            let segs = self.wire.segs_for(mode, g.res_time[2]);
            renderer.render(&self.visual, segs, &ui_rects, &text, gui_frame.as_ref());
            // 開発ビルド: シェーダーを保存して読み直したら知らせる (エラーの全文はコンソール)
            #[cfg(debug_assertions)]
            match renderer.take_shader_reload() {
                Some(render::ShaderReload::Done(list)) => self.ui.notify(trf!("シェーダーを読み直しました: {}", list)),
                Some(render::ShaderReload::Failed(list)) => {
                    self.ui.notify(trf!("シェーダーに誤りがあります (前のまま描いています。詳細はコンソール): {}", list))
                }
                None => {}
            }
        }
        self.handle_actions(gui_actions);
    }
}
pub(crate) fn bar(v: f32) -> String {
    let n = (v.clamp(0.0, 1.0) * 6.0).round() as usize;
    format!("{}{}", "█".repeat(n), "░".repeat(6 - n))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn hud(
    s: &Song,
    t: f64,
    playing: bool,
    mode: VisualMode,
    theme: Theme,
    fx: FxLevel,
    g: &visual::Globals,
    rt: lucid_core::spectrum::RealtimeFeatures,
    llm_status: Option<&str>,
) -> String {
    let m = &s.score.music;
    let meta = &s.score.meta;
    let title = meta.title.clone().unwrap_or_else(|| file_name(&s.path));
    let artist = meta.artist.as_deref().map(|a| format!(" — {a}")).unwrap_or_default();
    let section = s.score.section_at(t).map(|x| format!("{} [{:?}]", x.label, x.kind)).unwrap_or_default();
    let chord = s
        .score
        .chord_at(t)
        .map(|(_, c)| format!("{} (T:{:.0}%)", c.name(), c.tension * 100.0))
        .unwrap_or_else(|| "-".into());
    let bpm = if m.bpm > 0.0 { format!("{:.0} BPM ({}/4)", m.bpm, m.beats_per_bar.max(1)) } else { "NO TEMPO".into() };
    let mod_info = if m.modulations.is_empty() { String::new() } else { trf!(" · 転調 ×{}", m.modulations.len()) };
    let prog_info = if m.summary.progressions.is_empty() { String::new() } else { format!(" · {}", m.summary.progressions.join(" / ")) };
    let lyrics = match &s.score.lyrics {
        Some(l) if l.lines.is_empty() => format!("LYRICS {} (PLAIN)", l.origin),
        Some(l) => {
            let by = match l.analyzer.strip_prefix("llm:") {
                Some(model) => format!("LLM:{model}"),
                None => "LEXICON".into(),
            };
            format!("LYRICS {} ({}L / {by})", l.origin, l.lines.len())
        }
        None => "LYRICS NONE (AUDIO ONLY)".into(),
    };
    let mood = s.score.direction.mood;
    let wire = if mode.shows_wire() {
        s.score
            .wire_at(t)
            .map(|i| {
                let w = &s.score.direction.wire[i];
                let acts = if w.actions.is_empty() { String::new() } else { format!(" · {:?}", w.actions) };
                let person = w.person.map(|p| format!(" · {p:?}")).unwrap_or_default();
                let shape = if w.sketch.is_empty() {
                    format!("{:?}", w.shape)
                } else {
                    let parts: Vec<String> =
                        w.sketch.iter().map(|p| if p.count > 1 { format!("{}×{}", p.display_name(), p.count) } else { p.display_name().into() }).collect();
                    format!("SKETCH[{}]", parts.join("+"))
                };
                format!("\nWIRE // {shape} · {}{acts}{person}", w.emotion.label_ja())
            })
            .unwrap_or_default()
    } else {
        String::new()
    };
    let sum = &m.summary;
    let hint = tr("[Esc] 戻る [Space] 再生 [←→] 5秒 [↑↓] 音量 [M] ミュート [[]/[]] 前後曲 [V] モード [T] テーマ [G] FX [H] HUD");
    format!(
        "[LUCID // {} // {} // FX:{}]\n{title}{artist}\n{} {} / {}   VOL {:.0}%{}\nKEY {} · {bpm} · SEC {section} · CHORD {chord}{mod_info}{prog_info}\nTENS {}  VOCAL {}  PERC {}  NOISE {}   SYNC {:.0}%  HARM {:.0}%\nPEAK {}  FLUX {}  WIDTH {}\nMOOD V:{:+.2} A:{:.2}   {lyrics}{wire}{}\n\n{hint}",
        mode.label(),
        theme.label(),
        fx.label(),
        if playing { "▶" } else { "❚❚" },
        mmss(t),
        mmss(m.duration),
        s.source.volume() * 100.0,
        match (s.from_cache, s.source.has_audio()) {
            (_, false) => "  [NO AUDIO]",
            (true, _) => "  [CACHED]",
            _ => "",
        },
        m.key.name(),
        bar(g.cyber[3]),
        bar(g.cyber[2]),
        bar(g.cyber[1]),
        bar(g.cyber[0]),
        sum.syncopation * 100.0,
        sum.harmonic_complexity * 100.0,
        bar(rt.peak),
        bar(rt.flux),
        bar(rt.stereo_width),
        mood.valence,
        mood.arousal,
        llm_status.filter(|m| !m.is_empty()).map(|m| format!("\n{m}")).unwrap_or_default(),
    )
}
