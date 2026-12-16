//! Lucid: 歌詞と音楽構造を先読みして描く、サイバーパンク・オーディオデッキ＆ビジュアライザー。
//!
//! 使い方: `lucid [音声ファイルまたはフォルダ] [--offline] [--reanalyze] [--start 秒] [--no-llm] [--llm-model 名前] [--llm-endpoint URL] [--mode cyberwire|cybergrid|aurora] [--theme cyberpunk|neontokyo|netrunner|original] [--fx normal|overdrive|minimal]`
//! 音声ファイル・フォルダのドラッグ＆ドロップや、メイン画面 (NEURAL DECK) の GUI からも操作できる。

// リリースビルドでは Windows のコンソール窓を出さない
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod config;
mod library;
mod loader;
mod player;
mod render;
mod secret;
mod ui;
mod visual;
mod wire;
mod wire_shapes;

use config::{Config, MotionLevel, RepeatMode};
use library::{AUDIO_EXTS, LibraryTrack, ScanResult};
use loader::{LoadEvent, LoadOptions, Loaded};
use lucid_core::VisualScore;
use lucid_core::lyrics::llm::{LlmClient, LlmConfig};
use lucid_core::spectrum::{BANDS, RealtimeSpectrum};
use player::Player;
use render::Renderer;
use render::text::{TextFrame, lyric_at, lyric_cutin_rects};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use ui::{LlmField, UiAction, UiContext, UiState, ViewMode};
use visual::{FxLevel, Theme, VisualMode, VisualState};
use wire::WireLayer;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Fullscreen, Window, WindowId};

enum AppEvent {
    Load(LoadEvent),
    Library(ScanResult),
    LlmTestDone(Result<String, String>),
}

struct Song {
    player: Player,
    samples: Arc<Vec<f32>>,
    channels: usize,
    score: VisualScore,
    spectrum: RealtimeSpectrum,
    path: PathBuf,
    from_cache: bool,
    was_playing: bool,
}

struct App {
    proxy: EventLoopProxy<AppEvent>,
    cfg: Config,
    offline: bool,
    llm_enabled: bool,
    llm_override: LlmConfig,
    /// 画面で書き換えた LLM の設定欄 (保存するのはここに印の付いた欄だけ)
    llm_changed: config::LlmChanged,
    /// 開いた曲の番号 (裏の LLM 解析を古い曲のまま続けないため)
    generation: Arc<AtomicU64>,
    /// フォルダスキャンの世代番号
    scan_gen: Arc<AtomicU64>,
    /// 裏で動いている LLM 解析の状況
    llm_status: Option<String>,
    /// CONFIG の TEST API 実行結果
    llm_test_status: Option<String>,
    /// Ctrl+V 等の修飾キー状態
    modifiers: ModifiersState,
    initial: Option<(PathBuf, bool)>,
    /// 最初の曲を再生し始める位置 (秒)
    start_at: f64,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    visual: VisualState,
    wire: WireLayer,
    ui: UiState,
    mode: VisualMode,
    theme: Theme,
    fx_level: FxLevel,
    motion: MotionLevel,
    lyric_kinetic: bool,
    show_hud: bool,
    show_lyrics: bool,
    /// 記憶して次曲・次回起動へ引き継ぐマスター音量 (0.0 ..= 1.5)
    volume: f32,
    muted: bool,
    volume_dirty: bool,
    last_volume_save: Instant,
    repeat: RepeatMode,
    shuffle: bool,
    auto_next: bool,
    /// フォルダライブラリの状態
    library_folder: Option<PathBuf>,
    lyrics_only: bool,
    recursive: bool,
    scanning: bool,
    scan_error: Option<String>,
    tracks: Vec<LibraryTrack>,
    total_audio: usize,
    hidden_without_lyrics: usize,
    /// 現在読み込み中または再生中の曲パス
    pending_path: Option<PathBuf>,
    song: Option<Song>,
    /// 画面中央やライブ窓に出すメッセージ (読み込み中・エラーなど)
    status: Option<String>,
    loading: bool,
    last_input: Instant,
    last_frame: Instant,
    rng_state: u64,
}

impl App {
    fn effective_volume(&self) -> f32 {
        if self.muted { 0.0 } else { self.volume.clamp(0.0, 1.5) }
    }

    fn set_volume(&mut self, v: f32, immediate_save: bool) {
        self.volume = v.clamp(0.0, 1.5);
        if self.volume > 0.001 {
            self.muted = false;
        }
        if let Some(s) = &self.song {
            s.player.set_volume(self.effective_volume());
        }
        self.cfg.audio.volume = self.volume;
        if immediate_save {
            self.flush_audio_prefs();
        } else {
            self.volume_dirty = true;
        }
    }

    fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        if let Some(s) = &self.song {
            s.player.set_volume(self.effective_volume());
        }
        self.ui.notify(if self.muted { "AUDIO MUTED".into() } else { format!("VOLUME {:.0}%", self.volume * 100.0) });
    }

    fn flush_audio_prefs(&mut self) {
        self.cfg.audio.volume = self.volume;
        self.cfg.audio.repeat = self.repeat.key().into();
        self.cfg.audio.shuffle = self.shuffle;
        self.cfg.audio.auto_next = self.auto_next;
        config::save_audio(&self.cfg.audio);
        self.volume_dirty = false;
        self.last_volume_save = Instant::now();
    }

    fn save_visual_prefs(&mut self) {
        self.cfg.visual.mode = self.mode.key().into();
        self.cfg.visual.theme = self.theme.key().into();
        self.cfg.visual.fx = self.fx_level.key().into();
        self.cfg.visual.motion = self.motion.key().into();
        self.cfg.visual.lyric_kinetic = self.lyric_kinetic;
        self.cfg.visual.show_hud = self.show_hud;
        self.cfg.visual.show_lyrics = self.show_lyrics;
        config::save_visual(&self.cfg.visual);
    }

    fn save_library_prefs(&mut self) {
        self.cfg.library.folder = self.library_folder.clone();
        self.cfg.library.lyrics_only = self.lyrics_only;
        self.cfg.library.recursive = self.recursive;
        config::save_library(&self.cfg.library);
    }

    fn start_library_scan(&mut self) {
        let Some(folder) = self.library_folder.clone() else {
            self.tracks.clear();
            self.total_audio = 0;
            self.hidden_without_lyrics = 0;
            self.scan_error = None;
            self.scanning = false;
            return;
        };
        self.scanning = true;
        self.scan_error = None;
        let proxy = self.proxy.clone();
        library::spawn_scan(folder, self.lyrics_only, self.recursive, self.scan_gen.clone(), move |res| {
            let _ = proxy.send_event(AppEvent::Library(res));
        });
    }

    fn set_library_folder(&mut self, folder: PathBuf, persist: bool) {
        self.library_folder = Some(folder);
        self.ui.scroll = 0.0;
        self.ui.target_scroll = 0.0;
        if persist {
            self.save_library_prefs();
        }
        self.start_library_scan();
        self.ui.set_view(ViewMode::Deck);
    }

    fn pick_folder_dialog(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("音楽ライブラリフォルダを選択");
        if let Some(dir) = &self.library_folder
            && dir.is_dir()
        {
            dlg = dlg.set_directory(dir);
        }
        if let Some(folder) = dlg.pick_folder() {
            self.set_library_folder(folder, true);
        }
    }

    fn open_dialog(&mut self) {
        let picked = rfd::FileDialog::new().add_filter("音声ファイル", &AUDIO_EXTS).set_title("曲を開く").pick_file();
        if let Some(p) = picked {
            self.open(p, false);
        }
    }

    fn open(&mut self, path: PathBuf, force: bool) {
        if self.loading {
            return;
        }
        if let Some(s) = &self.song {
            s.player.set_playing(false);
        }
        self.song = None;
        self.loading = true;
        self.pending_path = Some(path.clone());
        self.status = Some(format!("// LOADING SIGNAL\n{}\n解析準備中…", file_name(&path)));
        self.llm_status = None;
        self.generation.fetch_add(1, Ordering::SeqCst);
        let proxy = self.proxy.clone();
        let llm = self.llm_enabled.then(|| self.llm_override.clone());
        let opts = LoadOptions { offline: self.offline, force, llm, generation: self.generation.clone() };
        loader::spawn(path, opts, move |ev| {
            let _ = proxy.send_event(AppEvent::Load(ev));
        });
    }

    fn on_loaded(&mut self, l: Loaded) {
        self.loading = false;
        self.pending_path = None;
        let player = Player::new(l.samples.clone(), l.channels, l.sample_rate);
        // 記憶しているマスター音量を新しいトラックへ確実に引き継ぐ
        player.set_volume(self.effective_volume());
        player.seek(std::mem::take(&mut self.start_at));
        player.set_playing(true);
        self.visual.reset_for(&l.score);
        self.status = None;
        let loaded_path = l.path.clone();
        self.song = Some(Song {
            spectrum: RealtimeSpectrum::new(l.sample_rate as f32),
            player,
            samples: l.samples,
            channels: l.channels,
            score: l.score,
            path: l.path,
            from_cache: l.from_cache,
            was_playing: true,
        });
        // ライブラリ内のキャッシュ済みドットも即時反映
        if let Some(tr) = self.tracks.iter_mut().find(|t| t.path == loaded_path) {
            tr.cached = true;
        }
        self.last_input = Instant::now();
        if let Some(w) = &self.window {
            w.set_title(&self.title());
        }
    }

    fn current_path(&self) -> Option<&Path> {
        self.song.as_ref().map(|s| s.path.as_path()).or(self.pending_path.as_deref())
    }

    fn play_adjacent(&mut self, step: isize, auto_triggered: bool) {
        let filtered: Vec<PathBuf> = self
            .tracks
            .iter()
            .filter(|t| t.matches_query(&self.ui.search))
            .map(|t| t.path.clone())
            .collect();
        let list = if filtered.is_empty() {
            self.tracks.iter().map(|t| t.path.clone()).collect::<Vec<_>>()
        } else {
            filtered
        };
        if list.is_empty() {
            return;
        }
        let cur_idx = self.current_path().and_then(|cp| list.iter().position(|p| p.as_path() == cp));
        let next_idx = if self.shuffle && list.len() > 1 {
            let mut pick = (self.next_rand() as usize) % list.len();
            if Some(pick) == cur_idx {
                pick = (pick + 1) % list.len();
            }
            Some(pick)
        } else {
            match cur_idx {
                Some(i) => {
                    let raw = i as isize + step;
                    if raw >= 0 && (raw as usize) < list.len() {
                        Some(raw as usize)
                    } else if !auto_triggered || self.repeat == RepeatMode::All {
                        Some(raw.rem_euclid(list.len() as isize) as usize)
                    } else {
                        None
                    }
                }
                None => Some(0),
            }
        };
        if let Some(idx) = next_idx {
            self.open(list[idx].clone(), false);
        }
    }

    fn next_rand(&mut self) -> u64 {
        self.rng_state ^= self.rng_state << 13;
        self.rng_state ^= self.rng_state >> 7;
        self.rng_state ^= self.rng_state << 17;
        self.rng_state
    }

    fn handle_actions(&mut self, actions: Vec<UiAction>) {
        for act in actions {
            match act {
                UiAction::SwitchView(v) => {
                    self.ui.set_view(v);
                }
                UiAction::PlayTrack(p) => {
                    if self.song.as_ref().is_some_and(|s| s.path == p) {
                        if let Some(s) = &self.song {
                            s.player.set_playing(!s.player.is_playing());
                        }
                    } else {
                        self.open(p, false);
                    }
                }
                UiAction::TogglePlay => {
                    if let Some(s) = &self.song {
                        s.player.set_playing(!s.player.is_playing());
                    } else if let Some(first) = self.tracks.first().map(|t| t.path.clone()) {
                        self.open(first, false);
                    }
                }
                UiAction::PrevTrack => {
                    if let Some(s) = &self.song
                        && s.player.position() > 3.0
                    {
                        s.player.seek(0.0);
                    } else {
                        self.play_adjacent(-1, false);
                    }
                }
                UiAction::NextTrack => {
                    self.play_adjacent(1, false);
                }
                UiAction::SeekTo(t) => {
                    if let Some(s) = &self.song {
                        s.player.seek(t);
                    }
                }
                UiAction::SetVolume(v) => {
                    let immediate = !self.ui.mouse_down;
                    self.set_volume(v, immediate);
                }
                UiAction::ToggleMute => self.toggle_mute(),
                UiAction::PickFolder => self.pick_folder_dialog(),
                UiAction::OpenFile => self.open_dialog(),
                UiAction::RescanLibrary => {
                    if self.library_folder.is_some() {
                        self.start_library_scan();
                        self.ui.notify("RESCANNING LIBRARY...");
                    } else {
                        self.pick_folder_dialog();
                    }
                }
                UiAction::ToggleLyricsOnly => {
                    self.lyrics_only = !self.lyrics_only;
                    self.save_library_prefs();
                    self.start_library_scan();
                    self.ui.notify(if self.lyrics_only {
                        "FILTER: LYRICS ONLY (ON)"
                    } else {
                        "FILTER: ALL AUDIO FILES"
                    });
                }
                UiAction::ToggleRecursive => {
                    self.recursive = !self.recursive;
                    self.save_library_prefs();
                    self.start_library_scan();
                    self.ui.notify(if self.recursive {
                        "SUBFOLDERS: INCLUDED"
                    } else {
                        "SUBFOLDERS: TOP LEVEL ONLY"
                    });
                }
                UiAction::SetMode(m) => {
                    self.mode = m;
                    self.visual.set_mode(m);
                    self.save_visual_prefs();
                    self.ui.notify(format!("MODE // {}", m.label()));
                }
                UiAction::SetTheme(t) => {
                    self.theme = t;
                    self.visual.set_theme(t);
                    self.save_visual_prefs();
                    self.ui.notify(format!("THEME // {}", t.label()));
                }
                UiAction::SetFx(fx) => {
                    self.fx_level = fx;
                    self.visual.set_fx_level(fx);
                    self.save_visual_prefs();
                    self.ui.notify(format!("FX // {}", fx.label()));
                }
                UiAction::SetMotion(m) => {
                    self.motion = m;
                    self.save_visual_prefs();
                    self.ui.notify(format!("WIRE MOTION // {}", m.label()));
                }
                UiAction::ToggleLyricKinetic => {
                    self.lyric_kinetic = !self.lyric_kinetic;
                    self.save_visual_prefs();
                    self.ui.notify(if self.lyric_kinetic {
                        "LYRIC FX // CUT-IN & KINETIC"
                    } else {
                        "LYRIC FX // CLASSIC BOTTOM"
                    });
                }
                UiAction::ToggleLyrics => {
                    self.show_lyrics = !self.show_lyrics;
                    self.save_visual_prefs();
                    self.ui.notify(if self.show_lyrics { "LYRICS: ON" } else { "LYRICS: OFF" });
                }
                UiAction::ToggleHud => {
                    self.show_hud = !self.show_hud;
                    self.save_visual_prefs();
                    self.ui.notify(if self.show_hud { "STAGE HUD: ON" } else { "STAGE HUD: OFF" });
                }
                UiAction::CycleRepeat => {
                    self.repeat = self.repeat.next();
                    self.flush_audio_prefs();
                    self.ui.notify(format!("REPEAT // {}", self.repeat.label()));
                }
                UiAction::ToggleShuffle => {
                    self.shuffle = !self.shuffle;
                    self.flush_audio_prefs();
                    self.ui.notify(if self.shuffle { "SHUFFLE: ON" } else { "SHUFFLE: OFF" });
                }
                UiAction::ToggleAutoNext => {
                    self.auto_next = !self.auto_next;
                    self.flush_audio_prefs();
                    self.ui.notify(if self.auto_next { "AUTO NEXT: ON" } else { "AUTO NEXT: OFF" });
                }
                UiAction::ToggleLlm => {
                    self.llm_enabled = !self.llm_enabled;
                    self.llm_override.enabled = self.llm_enabled;
                    self.cfg.llm.enabled = self.llm_enabled;
                    config::save_llm_enabled(self.llm_enabled);
                    self.ui.notify(if self.llm_enabled { "AI / LLM: ENABLED" } else { "AI / LLM: OFF" });
                }
                UiAction::FocusLlmField(field) => {
                    let prev = self.ui.llm_focus;
                    self.ui.llm_focus = field;
                    if field.is_some() {
                        self.ui.search_focused = false;
                    }
                    if prev.is_some() && prev != field {
                        self.persist_llm_settings();
                    }
                }
                UiAction::PasteLlmField(field) => {
                    self.paste_into_llm_field(field);
                }
                UiAction::ClearLlmField(field) => {
                    self.set_llm_field_value(field, String::new());
                    self.persist_llm_settings();
                    self.llm_test_status = None;
                    let label = match field {
                        LlmField::Endpoint => "LLM URL: AUTO",
                        LlmField::Model => "LLM MODEL: AUTO",
                        LlmField::ApiKey => "LLM API KEY: CLEARED",
                    };
                    self.ui.notify(label);
                }
                UiAction::TestLlmConnection => {
                    self.persist_llm_settings();
                    self.spawn_llm_test();
                }
                UiAction::ToggleOffline => {
                    self.offline = !self.offline;
                    self.cfg.analysis.offline = self.offline;
                    config::save_offline(self.offline);
                    self.ui.notify(if self.offline { "LRCLIB: OFFLINE" } else { "LRCLIB: ONLINE" });
                }
                UiAction::Reanalyze => {
                    if let Some(p) = self.song.as_ref().map(|s| s.path.clone()) {
                        self.open(p, true);
                        self.ui.notify("REANALYZING TRACK...");
                    }
                }
                UiAction::FocusSearch(on) => {
                    self.ui.search_focused = on;
                    if on {
                        self.ui.llm_focus = None;
                    }
                }
                UiAction::ClearSearch => {
                    self.ui.search.clear();
                    self.ui.scroll = 0.0;
                    self.ui.target_scroll = 0.0;
                }
            }
        }
    }

    fn set_llm_field_value(&mut self, field: LlmField, raw: String) {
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

    fn llm_field_string(&self, field: LlmField) -> String {
        match field {
            LlmField::Endpoint => self.llm_override.endpoint.clone().unwrap_or_default(),
            LlmField::Model => self.llm_override.model.clone().unwrap_or_default(),
            LlmField::ApiKey => self.llm_override.api_key.clone().unwrap_or_default(),
        }
    }

    fn persist_llm_settings(&mut self) {
        self.llm_override.enabled = self.llm_enabled;
        self.cfg.llm = self.llm_override.clone();
        config::save_llm(&self.llm_override, self.llm_changed);
    }

    fn paste_into_llm_field(&mut self, field: LlmField) {
        let Some(clip) = read_clipboard_text() else {
            self.ui.notify("CLIPBOARD EMPTY");
            return;
        };
        let clean: String = clip.chars().filter(|c| !c.is_control()).collect();
        let trimmed = clean.trim().to_string();
        if trimmed.is_empty() {
            self.ui.notify("CLIPBOARD EMPTY");
            return;
        }
        self.set_llm_field_value(field, trimmed);
        self.persist_llm_settings();
        self.llm_test_status = None;
        let msg = match field {
            LlmField::Endpoint => "URL PASTED & SAVED",
            LlmField::Model => "MODEL PASTED & SAVED",
            LlmField::ApiKey => "API KEY PASTED & SAVED",
        };
        self.ui.notify(msg);
    }

    fn spawn_llm_test(&mut self) {
        let mut cfg = self.llm_override.clone();
        cfg.enabled = true;
        self.llm_test_status = Some("TESTING API CONNECTION...".into());
        self.ui.notify("TESTING AI / LLM API...");
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let res = LlmClient::connect(&cfg).map(|c| c.summary_label());
            let _ = proxy.send_event(AppEvent::LlmTestDone(res));
        });
    }

    fn title(&self) -> String {
        match &self.song {
            Some(s) => {
                let m = &s.score.meta;
                match (&m.title, &m.artist) {
                    (Some(t), Some(a)) => format!("{t} — {a} | LUCID"),
                    (Some(t), None) => format!("{t} | LUCID"),
                    _ => format!("{} | LUCID", file_name(&s.path)),
                }
            }
            None => "LUCID // NEURAL DECK".into(),
        }
    }

    fn on_key(&mut self, key: &Key, text: Option<&str>, el: &ActiveEventLoop) {
        self.last_input = Instant::now();
        let ctrl_or_cmd = self.modifiers.control_key() || self.modifiers.super_key();

        // CONFIG 画面の LLM API 入力欄にフォーカス中なら文字入力・貼付を優先処理
        if let Some(field) = self.ui.llm_focus {
            if ctrl_or_cmd && matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("v")) {
                self.paste_into_llm_field(field);
                return;
            }
            match key {
                Key::Named(NamedKey::Escape) | Key::Named(NamedKey::Enter) => {
                    self.ui.llm_focus = None;
                    self.persist_llm_settings();
                    self.ui.notify("LLM CONFIG SAVED");
                }
                Key::Named(NamedKey::Tab) => {
                    self.persist_llm_settings();
                    self.ui.llm_focus = Some(match field {
                        LlmField::Endpoint => LlmField::Model,
                        LlmField::Model => LlmField::ApiKey,
                        LlmField::ApiKey => LlmField::Endpoint,
                    });
                }
                Key::Named(NamedKey::Backspace) => {
                    let mut cur = self.llm_field_string(field);
                    cur.pop();
                    self.set_llm_field_value(field, cur);
                    self.llm_test_status = None;
                }
                _ => {
                    if !ctrl_or_cmd
                        && let Some(s) = text
                    {
                        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
                        if !clean.is_empty() {
                            let mut cur = self.llm_field_string(field);
                            cur.push_str(&clean);
                            self.set_llm_field_value(field, cur);
                            self.llm_test_status = None;
                        }
                    }
                }
            }
            return;
        }

        // 検索ボックスにフォーカス中なら文字入力を優先処理
        if self.ui.search_focused {
            if ctrl_or_cmd && matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("v")) {
                if let Some(clip) = read_clipboard_text() {
                    let clean: String = clip.chars().filter(|c| !c.is_control()).collect();
                    if !clean.is_empty() {
                        self.ui.search.push_str(&clean);
                        self.ui.scroll = 0.0;
                        self.ui.target_scroll = 0.0;
                    }
                }
                return;
            }
            match key {
                Key::Named(NamedKey::Escape) => {
                    if !self.ui.search.is_empty() {
                        self.ui.search.clear();
                        self.ui.scroll = 0.0;
                        self.ui.target_scroll = 0.0;
                    } else {
                        self.ui.search_focused = false;
                    }
                }
                Key::Named(NamedKey::Backspace) => {
                    self.ui.search.pop();
                    self.ui.scroll = 0.0;
                    self.ui.target_scroll = 0.0;
                }
                Key::Named(NamedKey::Enter) => {
                    self.ui.search_focused = false;
                    if let Some(first) = self.tracks.iter().find(|t| t.matches_query(&self.ui.search)).map(|t| t.path.clone()) {
                        self.open(first, false);
                    }
                }
                _ => {
                    if !ctrl_or_cmd
                        && let Some(s) = text
                    {
                        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
                        if !clean.is_empty() {
                            self.ui.search.push_str(&clean);
                            self.ui.scroll = 0.0;
                            self.ui.target_scroll = 0.0;
                        }
                    }
                }
            }
            return;
        }

        match key {
            Key::Named(NamedKey::Tab) => {
                let next = match self.ui.view {
                    ViewMode::Deck => ViewMode::Stage,
                    ViewMode::Stage | ViewMode::Config => ViewMode::Deck,
                };
                self.ui.set_view(next);
            }
            Key::Named(NamedKey::Space) => {
                self.handle_actions(vec![UiAction::TogglePlay]);
            }
            Key::Named(NamedKey::ArrowLeft) => {
                if let Some(s) = &self.song {
                    s.player.seek(s.player.position() - 5.0);
                }
            }
            Key::Named(NamedKey::ArrowRight) => {
                if let Some(s) = &self.song {
                    s.player.seek(s.player.position() + 5.0);
                }
            }
            Key::Named(NamedKey::ArrowUp) => {
                let v = (self.volume + 0.05).min(1.5);
                self.set_volume(v, true);
                self.ui.notify(format!("VOLUME {:.0}%", self.volume * 100.0));
            }
            Key::Named(NamedKey::ArrowDown) => {
                let v = (self.volume - 0.05).max(0.0);
                self.set_volume(v, true);
                self.ui.notify(format!("VOLUME {:.0}%", self.volume * 100.0));
            }
            Key::Named(NamedKey::F11) => self.toggle_fullscreen(),
            Key::Named(NamedKey::Escape) => {
                if self.window.as_ref().is_some_and(|w| w.fullscreen().is_some()) {
                    if let Some(w) = &self.window {
                        w.set_fullscreen(None);
                    }
                } else if self.ui.view == ViewMode::Config {
                    self.ui.set_view(ViewMode::Deck);
                } else {
                    if self.volume_dirty {
                        self.flush_audio_prefs();
                    }
                    el.exit();
                }
            }
            Key::Character(c) => match c.to_lowercase().as_str() {
                "f" => self.toggle_fullscreen(),
                "o" => self.open_dialog(),
                "h" => self.handle_actions(vec![UiAction::ToggleHud]),
                "l" => self.handle_actions(vec![UiAction::ToggleLyrics]),
                "m" => self.toggle_mute(),
                "v" => self.handle_actions(vec![UiAction::SetMode(self.mode.next())]),
                "t" => self.handle_actions(vec![UiAction::SetTheme(self.theme.next())]),
                "g" => self.handle_actions(vec![UiAction::SetFx(self.fx_level.next())]),
                "r" => self.handle_actions(vec![UiAction::Reanalyze]),
                "[" => self.handle_actions(vec![UiAction::PrevTrack]),
                "]" => self.handle_actions(vec![UiAction::NextTrack]),
                "," => {
                    let next = if self.ui.view == ViewMode::Config { ViewMode::Deck } else { ViewMode::Config };
                    self.ui.set_view(next);
                }
                "/" if self.ui.view == ViewMode::Deck => {
                    self.ui.search_focused = true;
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn toggle_fullscreen(&self) {
        if let Some(w) = &self.window {
            w.set_fullscreen(match w.fullscreen() {
                Some(_) => None,
                None => Some(Fullscreen::Borderless(None)),
            });
        }
    }

    fn frame(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;

        // スライダードラッグ中の音量保存は 250ms ごとにまとめて書き戻す
        if self.volume_dirty && !self.ui.mouse_down && self.last_volume_save.elapsed() > Duration::from_millis(250) {
            self.flush_audio_prefs();
        }

        // 曲の自然終了を検出してリピート・連続再生を実行
        let mut finished = false;
        if let Some(s) = self.song.as_mut() {
            let playing = s.player.is_playing();
            let pos = s.player.position();
            let dur = s.player.duration();
            if s.was_playing && !playing && dur > 0.2 && pos >= dur - 0.12 {
                finished = true;
            }
            s.was_playing = playing;
        }
        if finished {
            match self.repeat {
                RepeatMode::One => {
                    if let Some(s) = self.song.as_mut() {
                        s.player.seek(0.0);
                        s.player.set_playing(true);
                        s.was_playing = true;
                    }
                }
                _ if self.auto_next && !self.tracks.is_empty() => {
                    self.play_adjacent(1, true);
                }
                _ => {}
            }
        }

        let Some(size) = self.renderer.as_ref().map(|r| r.size()) else { return };

        let mut text = TextFrame::default();
        let mut spectrum = [0.0f32; BANDS];
        let mut song_t = 0.0;
        let mut song_dur = 0.0;
        let mut playing = false;
        let mut live_lyric_line: Option<String> = None;

        match self.song.as_mut() {
            Some(s) => {
                let t = s.player.position();
                playing = s.player.is_playing();
                song_dur = s.player.duration();
                let frame_pos = (t * s.player.sample_rate as f64) as usize;
                let bands = *s.spectrum.update(&s.samples, s.channels, frame_pos, if playing { dt } else { dt * 0.3 });
                spectrum = bands;
                song_t = t;
                self.visual.update(Some(&s.score), t, dt, size, playing, &bands);

                let (lyric, next) = lyric_at(&s.score, t, self.lyric_kinetic);
                live_lyric_line = lyric.as_ref().map(|l| l.text.clone());

                if self.ui.view == ViewMode::Stage {
                    if self.show_lyrics {
                        text.lyric = lyric;
                        text.next_line = next;
                    }
                    let idle = self.last_input.elapsed() > Duration::from_secs(5);
                    if self.show_hud && (!idle || !playing) {
                        text.hud = Some(hud(s, t, playing, self.mode, self.theme, self.fx_level, &self.visual.globals, self.llm_status.as_deref()));
                        text.hud_top = 22.0 + 44.0 * self.ui.stage_chrome_alpha;
                    }
                    if !playing && t < 0.01 {
                        text.center = Some("[ SPACE ] TO INITIATE PLAYBACK".into());
                    }
                }
            }
            None => {
                self.visual.update(None, 0.0, dt, size, false, &[0.0; BANDS]);
                if self.ui.view == ViewMode::Stage {
                    text.center = Some(self.status.clone().unwrap_or_else(|| {
                        "L U C I D  //  NEURAL DECK\n\n[Tab] でライブラリデッキを開く  /  音声ファイル・フォルダをドロップ".into()
                    }));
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

        // UI レイアウト構築 (Deck / Config / Stage ドック)
        let llm_endpoint_raw = self.llm_override.endpoint.as_deref().unwrap_or("");
        let llm_model_raw = self.llm_override.model.as_deref().unwrap_or("");
        let llm_api_key_display = self.llm_override.masked_api_key();
        let current_path = self.song.as_ref().map(|s| s.path.as_path()).or(self.pending_path.as_deref());
        let ui_ctx = UiContext {
            width: size.0,
            height: size.1,
            dt,
            time: self.visual.globals.res_time[2],
            mode: self.mode,
            theme: self.theme,
            fx: self.fx_level,
            motion: self.motion,
            lyric_kinetic: self.lyric_kinetic,
            show_hud: self.show_hud,
            show_lyrics: self.show_lyrics,
            volume: self.volume,
            muted: self.muted,
            repeat: self.repeat,
            shuffle: self.shuffle,
            auto_next: self.auto_next,
            llm_enabled: self.llm_enabled,
            llm_endpoint_raw,
            llm_model_raw,
            llm_api_key_display: &llm_api_key_display,
            llm_test_status: self.llm_test_status.as_deref(),
            llm_status: self.llm_status.as_deref(),
            offline: self.offline,
            library_folder: self.library_folder.as_deref(),
            lyrics_only: self.lyrics_only,
            recursive: self.recursive,
            scanning: self.scanning,
            scan_error: self.scan_error.as_deref(),
            tracks: &self.tracks,
            total_audio: self.total_audio,
            hidden_without_lyrics: self.hidden_without_lyrics,
            current_path,
            current_score: self.song.as_ref().map(|s| &s.score),
            current_lyric_line: live_lyric_line.as_deref(),
            playing,
            loading: self.loading,
            status_msg: self.status.as_deref(),
            song_t,
            song_duration: song_dur,
            globals: &self.visual.globals,
            spectrum: &spectrum,
        };
        let (mut ui_rects, ui_labels) = self.ui.build(&ui_ctx);
        // STAGE 画面の歌詞カットイン帯 (CutInLeft/Right, CenterImpact, Side) をテキスト背面へ挿入
        if self.ui.view == ViewMode::Stage
            && let Some(l) = &text.lyric
        {
            let banners = lyric_cutin_rects(
                l,
                size.0,
                size.1,
                text.main_col,
                text.accent,
                text.beat_pulse,
                text.beat_phase,
                text.time,
            );
            if !banners.is_empty() {
                let mut combined = banners;
                combined.append(&mut ui_rects);
                ui_rects = combined;
            }
        }
        text.ui_labels = ui_labels;

        // 3D ワイヤーフレーム: DECK 時は右上の透過ライブ窓の中心へ投影、STAGE 時は全画面中央へ！
        let (view_offset, view_scale) = self.ui.wire_viewport_transform();
        let g = &self.visual.globals;
        let frame = wire::Frame {
            song_t,
            vt: g.res_time[2],
            g,
            aspect: size.0 / size.1.max(1.0),
            spectrum: &spectrum,
            wire_alpha: if self.ui.view == ViewMode::Config { self.visual.wire_mode * 0.28 } else { self.visual.wire_mode },
            show_hud_frame: self.ui.view == ViewMode::Stage && self.show_hud && self.ui.stage_chrome_alpha < 0.25,
            motion_scale: self.motion.scale(),
            view_offset,
            view_scale,
        };
        self.wire.update(self.song.as_ref().map(|s| &s.score), &frame);

        if let Some(renderer) = self.renderer.as_mut() {
            renderer.render(&self.visual, &self.wire.segs, &ui_rects, &text);
        }
    }
}

fn bar(v: f32) -> String {
    let n = (v.clamp(0.0, 1.0) * 6.0).round() as usize;
    format!("{}{}", "█".repeat(n), "░".repeat(6 - n))
}

#[allow(clippy::too_many_arguments)]
fn hud(
    s: &Song,
    t: f64,
    playing: bool,
    mode: VisualMode,
    theme: Theme,
    fx: FxLevel,
    g: &visual::Globals,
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
    let mod_info = if m.modulations.is_empty() {
        String::new()
    } else {
        format!(" · 転調 ×{}", m.modulations.len())
    };
    let prog_info = if m.summary.progressions.is_empty() {
        String::new()
    } else {
        format!(" · {}", m.summary.progressions.join(" / "))
    };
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
                    let parts: Vec<String> = w
                        .sketch
                        .iter()
                        .map(|p| if p.count > 1 { format!("{}×{}", p.display_name(), p.count) } else { p.display_name().into() })
                        .collect();
                    format!("SKETCH[{}]", parts.join("+"))
                };
                format!("\nWIRE // {shape} · {}{acts}{person}", w.emotion.label_ja())
            })
            .unwrap_or_default()
    } else {
        String::new()
    };
    let sum = &m.summary;
    format!(
        "[LUCID // {} // {} // FX:{}]\n{title}{artist}\n{} {} / {}   VOL {:.0}%{}\nKEY {} · {bpm} · SEC {section} · CHORD {chord}{mod_info}{prog_info}\nTENS {}  VOCAL {}  PERC {}  NOISE {}   SYNC {:.0}%  HARM {:.0}%\nMOOD V:{:+.2} A:{:.2}   {lyrics}{wire}{}\n\n[Tab] デッキ [Space] 再生 [←→] 5秒 [↑↓] 音量 [M] ミュート [[]/[]] 前後曲 [V] モード [T] テーマ [G] FX [,] 設定",
        mode.label(),
        theme.label(),
        fx.label(),
        if playing { "▶" } else { "❚❚" },
        mmss(t),
        mmss(m.duration),
        s.player.volume() * 100.0,
        match (s.from_cache, s.player.has_audio()) {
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
        mood.valence,
        mood.arousal,
        llm_status.filter(|m| !m.is_empty()).map(|m| format!("\n{m}")).unwrap_or_default(),
    )
}

fn mmss(t: f64) -> String {
    let s = t.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("LUCID // NEURAL DECK")
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0))
            .with_min_inner_size(winit::dpi::LogicalSize::new(640.0, 420.0));
        let window = Arc::new(el.create_window(attrs).expect("ウィンドウを作れません"));
        match pollster::block_on(Renderer::new(window.clone(), el.owned_display_handle())) {
            Ok(r) => self.renderer = Some(r),
            Err(e) => {
                rfd::MessageDialog::new().set_title("Lucid").set_description(format!("GPU を初期化できません: {e:#}")).show();
                el.exit();
                return;
            }
        }
        self.window = Some(window);

        // 保存済みのライブラリフォルダがあれば起動直後に自動スキャン
        if self.library_folder.is_some() {
            self.start_library_scan();
        }
        if let Some((p, force)) = self.initial.take() {
            if p.is_dir() {
                self.set_library_folder(p, false);
            } else {
                self.open(p, force);
            }
        }
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, ev: AppEvent) {
        match ev {
            AppEvent::Load(lev) => match lev {
                LoadEvent::Progress(msg) => {
                    let first = self.status.as_deref().and_then(|s| s.lines().nth(1)).unwrap_or("");
                    self.status = Some(format!("// ANALYZING SIGNAL\n{first}\n{msg}"));
                }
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
                    self.pending_path = None;
                    self.status = Some(format!("// SIGNAL ERROR\n読み込みに失敗しました\n{e}"));
                }
            },
            AppEvent::Library(res) => {
                if res.generation != self.scan_gen.load(Ordering::SeqCst) {
                    return;
                }
                self.scanning = false;
                self.total_audio = res.total_audio;
                self.hidden_without_lyrics = res.hidden_without_lyrics;
                self.scan_error = res.error;
                self.tracks = res.tracks;
                let note = if self.scan_error.is_some() {
                    "FOLDER SCAN FAILED".into()
                } else if res.lyrics_only {
                    format!("INDEXED {} LYRIC TRACKS", self.tracks.len())
                } else {
                    format!("INDEXED {} AUDIO TRACKS", self.tracks.len())
                };
                self.ui.notify(note);
            }
            AppEvent::LlmTestDone(res) => match res {
                Ok(info) => {
                    self.llm_test_status = Some(format!("OK: {info}"));
                    self.ui.notify(format!("API OK // {info}"));
                }
                Err(e) => {
                    self.llm_test_status = Some(format!("ERR: {e}"));
                    self.ui.notify("API CONNECTION FAILED");
                }
            },
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                if self.volume_dirty {
                    self.flush_audio_prefs();
                }
                el.exit();
            }
            WindowEvent::Resized(s) => {
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(s.width, s.height);
                }
            }
            WindowEvent::DroppedFile(p) => {
                if p.is_dir() {
                    self.set_library_folder(p, true);
                } else {
                    self.open(p, false);
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.on_key(&event.logical_key, event.text.as_deref(), el);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.last_input = Instant::now();
                let dur = self.song.as_ref().map(|s| s.player.duration()).unwrap_or(0.0);
                if let Some(act) = self.ui.on_cursor_moved(position.x as f32, position.y as f32, dur) {
                    self.handle_actions(vec![act]);
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                self.last_input = Instant::now();
                let dur = self.song.as_ref().map(|s| s.player.duration()).unwrap_or(0.0);
                let pressed = state == ElementState::Pressed;
                let acts = self.ui.on_mouse_button(pressed, dur);
                self.handle_actions(acts);
                if !pressed && self.volume_dirty {
                    self.flush_audio_prefs();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.last_input = Instant::now();
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 54.0,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32,
                };
                self.ui.on_scroll(dy);
            }
            WindowEvent::RedrawRequested => self.frame(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
}

/// クリップボードからテキストを読み取る (追加クレートなし)。
#[cfg(windows)]
fn read_clipboard_text() -> Option<String> {
    use std::ffi::c_void;
    const CF_UNICODETEXT: u32 = 13;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalLock(hmem: *mut c_void) -> *const u16;
        fn GlobalUnlock(hmem: *mut c_void) -> i32;
    }
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        let text = if !handle.is_null() {
            let ptr = GlobalLock(handle);
            let s = if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 8192 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                Some(String::from_utf16_lossy(slice))
            } else {
                None
            };
            let _ = GlobalUnlock(handle);
            s
        } else {
            None
        };
        let _ = CloseClipboard();
        text
    }
}

#[cfg(not(windows))]
fn read_clipboard_text() -> Option<String> {
    for (cmd, args) in [
        ("pbpaste", &[][..]),
        ("wl-paste", &["-n"][..]),
        ("xclip", &["-o", "-selection", "clipboard"][..]),
        ("xsel", &["-ob"][..]),
    ] {
        if let Ok(out) = std::process::Command::new(cmd).args(args).output()
            && out.status.success()
            && let Ok(s) = String::from_utf8(out.stdout)
        {
            return Some(s);
        }
    }
    None
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli_offline = args.iter().any(|a| a == "--offline");
    let force = args.iter().any(|a| a == "--reanalyze");
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let start_at = value("--start").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let takes_value = ["--start", "--llm-model", "--llm-endpoint", "--llm-api-key", "--mode", "--theme", "--fx"];

    let cfg = config::load();
    let mut llm_override = cfg.llm.clone();
    if let Some(m) = value("--llm-model") {
        llm_override.model = Some(m);
    }
    if let Some(e) = value("--llm-endpoint") {
        llm_override.endpoint = Some(e);
    }
    if let Some(k) = value("--llm-api-key") {
        llm_override.api_key = Some(k);
    }
    let llm_enabled = cfg.llm.enabled && !args.iter().any(|a| a == "--no-llm");
    let offline = cli_offline || cfg.analysis.offline;

    let mode = value("--mode")
        .and_then(|v| VisualMode::parse(&v))
        .or_else(|| VisualMode::parse(&cfg.visual.mode))
        .unwrap_or(VisualMode::CyberWire);
    let theme = value("--theme")
        .and_then(|v| Theme::parse(&v))
        .or_else(|| Theme::parse(&cfg.visual.theme))
        .unwrap_or(Theme::Cyberpunk);
    let fx_level = value("--fx")
        .and_then(|v| FxLevel::parse(&v))
        .or_else(|| FxLevel::parse(&cfg.visual.fx))
        .unwrap_or(FxLevel::Normal);

    let initial = args
        .iter()
        .enumerate()
        .find(|(i, a)| !a.starts_with("--") && (*i == 0 || !takes_value.contains(&args[i - 1].as_str())))
        .map(|(_, p)| (PathBuf::from(p), force));
    let start_in_stage = initial.as_ref().is_some_and(|(p, _)| !p.is_dir());

    let mut visual = VisualState::new();
    visual.set_mode(mode);
    visual.set_theme(theme);
    visual.set_fx_level(fx_level);

    let volume = cfg.audio.volume.clamp(0.0, 1.5);
    let repeat = RepeatMode::parse(&cfg.audio.repeat);
    let shuffle = cfg.audio.shuffle;
    let auto_next = cfg.audio.auto_next;
    let motion = MotionLevel::parse(&cfg.visual.motion);
    let lyric_kinetic = cfg.visual.lyric_kinetic;
    let show_hud = cfg.visual.show_hud;
    let show_lyrics = cfg.visual.show_lyrics;
    let library_folder = cfg.library.folder.clone();
    let lyrics_only = cfg.library.lyrics_only;
    let recursive = cfg.library.recursive;

    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x5eed_cafe)
        | 1;

    let event_loop = EventLoop::<AppEvent>::with_user_event().build()?;
    let mut app = App {
        proxy: event_loop.create_proxy(),
        cfg,
        offline,
        llm_enabled,
        llm_override,
        llm_changed: config::LlmChanged::default(),
        generation: Arc::new(AtomicU64::new(0)),
        scan_gen: Arc::new(AtomicU64::new(0)),
        llm_status: None,
        llm_test_status: None,
        modifiers: ModifiersState::empty(),
        initial,
        start_at,
        window: None,
        renderer: None,
        visual,
        wire: WireLayer::new(),
        ui: UiState::new(start_in_stage),
        mode,
        theme,
        fx_level,
        motion,
        lyric_kinetic,
        show_hud,
        show_lyrics,
        volume,
        muted: false,
        volume_dirty: false,
        last_volume_save: Instant::now(),
        repeat,
        shuffle,
        auto_next,
        library_folder,
        lyrics_only,
        recursive,
        scanning: false,
        scan_error: None,
        tracks: Vec::new(),
        total_audio: 0,
        hidden_without_lyrics: 0,
        pending_path: None,
        song: None,
        status: None,
        loading: false,
        last_input: Instant::now(),
        last_frame: Instant::now(),
        rng_state: seed,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
