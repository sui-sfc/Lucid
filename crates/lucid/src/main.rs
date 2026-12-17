//! Lucid: 歌詞と音楽構造を先読みして描く、Windows 向けオーディオビジュアライザー。
//!
//! 使い方: `lucid [音声ファイルまたはフォルダ] [--offline] [--reanalyze] [--start 秒] [--no-llm] [--llm-model 名前] [--llm-endpoint URL] [--mode cyberwire|cybergrid|aurora] [--theme cyberpunk|neontokyo|netrunner|original] [--fx normal|overdrive|minimal]`
//! 音声ファイル・フォルダのドラッグ＆ドロップや、ホーム / ライブラリ / 設定画面からも操作できる。

// リリースビルドでは Windows のコンソール窓を出さない
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[macro_use]
mod i18n;
mod art;
mod city;
mod audio_source;
mod batch;
mod config;
mod export;
mod gui;
mod library;
mod library_db;
mod loader;
mod player;
mod render;
mod secret;
mod ui;
mod visual;
mod wire;
mod wire_shapes;

use audio_source::{AudioSource, LocalAudioSource};
use i18n::tr;
use config::{Config, MotionLevel, RepeatMode, UiTheme};
use gui::{Gui, GuiInput, NowPlaying, WindowChrome};
use library::{AUDIO_EXTS, AnalysisState, LibraryTrack, ScanResult};
use library_db::{Folder, LibraryDb};
use loader::{LoadEvent, LoadOptions, Loaded};
use lucid_core::VisualScore;
use lucid_core::lyrics::llm::{LlmClient, LlmConfig};
use lucid_core::spectrum::{BANDS, RealtimeSpectrum};
use render::Renderer;
use render::text::{TextFrame, lyric_at, lyric_cutin_rects};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use ui::{LlmField, UiAction, UiState, ViewMode};
use visual::{FxLevel, Theme, VisualMode, VisualState};
use wire::WireLayer;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Fullscreen, Window, WindowId};

enum AppEvent {
    /// 読み込みの番号 (キャンセル・別の曲を開いた後に届いた古い結果を捨てる) と出来事
    Load(u64, LoadEvent),
    Library(ScanResult),
    LlmTestDone(Result<String, String>),
    Batch(batch::BatchEvent),
}

struct Song {
    source: Box<dyn AudioSource>,
    /// 曲全体の PCM (動画の書き出しに使う)
    samples: Arc<Vec<f32>>,
    channels: usize,
    sample_rate: u32,
    score: VisualScore,
    spectrum: RealtimeSpectrum,
    path: PathBuf,
    from_cache: bool,
    was_playing: bool,
}

struct App {
    proxy: EventLoopProxy<AppEvent>,
    cfg: Config,
    batch: batch::BatchAnalyzer,
    /// 出力デバイスの一覧 (Settings を開いたときに読み直す)
    output_devices: Vec<(String, String)>,
    /// 接続されているディスプレイの名前 (Settings を開いたときに読み直す)
    monitors: Vec<String>,
    /// Visual Score 画面で開いた、再生中ではない曲
    score_other: Option<(PathBuf, VisualScore)>,
    /// 次に読み込んだ曲を一時停止のまま開く (前回の続きから開くとき)
    start_paused: bool,
    resume: Option<(PathBuf, f64)>,
    /// 解析キャッシュの合計 (Settings を開いたときに数える)
    cache_bytes: u64,
    /// 次のフレームを描く時刻 (FPS 上限があるとき)
    next_frame_at: Instant,
    background_analysis: bool,
    offline: bool,
    llm_enabled: bool,
    llm_override: LlmConfig,
    /// 画面で書き換えた LLM の設定欄 (保存するのはここに印の付いた欄だけ)
    llm_changed: config::LlmChanged,
    /// 開いた曲の番号 (裏の LLM 解析を古い曲のまま続けないため)
    generation: Arc<AtomicU64>,
    /// 裏で動いている LLM 解析の状況
    llm_status: Option<String>,
    /// 設定画面の接続テストの結果
    llm_test_status: Option<String>,
    modifiers: ModifiersState,
    initial: Option<(PathBuf, bool)>,
    /// 最初の曲を再生し始める位置 (秒)
    start_at: f64,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    gui: Option<Gui>,
    visual: VisualState,
    wire: WireLayer,
    ui: UiState,
    /// Stage を閉じたときに戻る画面
    prev_view: ViewMode,
    default_view: ViewMode,
    ui_theme: UiTheme,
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
    /// ライブラリ (SQLite)。開けなかったときは None で、メモリ上の一覧だけで動く
    db: Option<LibraryDb>,
    folders: Vec<Folder>,
    tracks: Vec<LibraryTrack>,
    recent: Vec<PathBuf>,
    filter_lyrics: bool,
    layout: ui::LibLayout,
    recursive: bool,
    scans_in_flight: usize,
    /// 再生中の曲のアルバムアート (スキャン都市に投影する)。裏のスレッドで読む
    city_art: Option<art::ArtImage>,
    city_art_rx: Option<std::sync::mpsc::Receiver<(PathBuf, Option<art::ArtImage>)>>,
    /// city_art を描画側へ渡したか (GPU を作り直したら渡し直す)
    city_art_sent: bool,
    scan_error: Option<String>,
    /// 次に再生する曲 (要件定義書 3.1)
    queue: Vec<PathBuf>,
    /// 前後の曲の順番 (最後に Library から再生したときの表示順)
    play_context: Vec<PathBuf>,
    /// 現在読み込み中の曲パス
    pending_path: Option<PathBuf>,
    song: Option<Song>,
    /// 読み込みの進み具合やエラー
    status: Option<String>,
    loading: bool,
    last_input: Instant,
    /// ウィンドウが前面にあるか (独自のタイトルバーの文字色に使う)
    focused: bool,
    /// タイトルバーの閉じるボタンが押された (次の待ちで終了する)
    quit_requested: bool,
    last_frame: Instant,
    /// ならした 1 フレームの時間 (ms、FPS 表示用)
    frame_ms: f32,
    rng_state: u64,
    /// Desktop モードに入る前のウィンドウの状態 (戻すときに使う)
    desktop_restore: Option<WindowRestore>,
    /// GPU を作り直すときに使う
    display: Option<winit::event_loop::OwnedDisplayHandle>,
    gpu_retry_at: Option<Instant>,
    /// 動いている動画の書き出し
    export_job: Option<export::Job>,
    /// 読み込み終わったら書き出しダイアログを開く曲
    pending_export: Option<PathBuf>,
}

/// Desktop モード (小型の常時最前面ウィンドウ) から戻すための、元のウィンドウの状態。
struct WindowRestore {
    pos: Option<winit::dpi::PhysicalPosition<i32>>,
    size: winit::dpi::PhysicalSize<u32>,
    maximized: bool,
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
            s.source.set_volume(self.effective_volume());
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
            s.source.set_volume(self.effective_volume());
        }
        self.ui.notify(if self.muted { tr("ミュート").into() } else { trf!("音量 {}%", format!("{:.0}", self.volume * 100.0)) });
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
        self.cfg.visual.ui_theme = self.ui_theme.key().into();
        config::save_visual(&self.cfg.visual);
    }

    /// 情景レイヤーの設定を描画に反映して保存する。
    fn apply_scene_settings(&mut self) {
        self.visual.scene_settings = self.cfg.visual.scene_settings();
        if let Some(r) = self.renderer.as_mut() {
            r.set_scene_scale(self.cfg.visual.scene_scale());
        }
        self.save_visual_prefs();
    }

    fn save_library_prefs(&mut self) {
        self.cfg.library.filter_lyrics = self.filter_lyrics;
        self.cfg.library.recursive = self.recursive;
        self.cfg.library.layout = self.layout.key().into();
        self.cfg.library.background_analysis = self.background_analysis;
        config::save_library(&self.cfg.library);
    }

    // ───────────── 画面切替 ─────────────

    fn switch_view(&mut self, v: ViewMode) {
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

    fn exit_stage(&mut self) {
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
    fn apply_stage_window(&mut self) {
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
    fn fullscreen_on(&self, w: &Window) -> Fullscreen {
        let name = &self.cfg.general.monitor;
        Fullscreen::Borderless(w.available_monitors().find(|m| !name.is_empty() && m.name().as_deref() == Some(name)))
    }

    // ───────────── ライブラリ ─────────────

    fn reload_library(&mut self) {
        let Some(db) = &self.db else { return };
        match db.tracks() {
            Ok(t) => self.tracks = t,
            Err(e) => eprintln!("ライブラリを読めません: {e:#}"),
        }
        self.folders = db.folders().unwrap_or_default();
        self.recent = db.recent(12).unwrap_or_default();
        self.refresh_batch();
    }

    /// 未解析の曲を裏の解析に回す (設定でオフなら止める)。
    fn refresh_batch(&mut self) {
        if !self.background_analysis {
            self.batch.clear();
            return;
        }
        let todo: Vec<PathBuf> = self.tracks.iter().filter(|t| t.analysis == AnalysisState::NotAnalyzed).map(|t| t.path.clone()).collect();
        self.batch.set_queue(todo);
    }

    fn on_batch(&mut self, ev: batch::BatchEvent) {
        self.batch.on_event(&ev);
        if let batch::BatchEvent::Finished(path, state) = ev {
            // 再生中の読み込みが先に結果を書いていれば、そちらを残す
            if self.tracks.iter().any(|t| t.path == path && t.analysis == AnalysisState::NotAnalyzed) {
                self.set_analysis(&path, state);
            }
        }
    }

    fn scan_all(&mut self) {
        if self.folders.is_empty() {
            self.scan_error = None;
            return;
        }
        let folders = self.folders.clone();
        for f in folders {
            self.scan_folder(f.path, f.recursive);
        }
    }

    fn scan_folder(&mut self, folder: PathBuf, recursive: bool) {
        self.scans_in_flight += 1;
        self.scan_error = None;
        let proxy = self.proxy.clone();
        library::spawn_scan(folder, recursive, self.cfg.library.import_lyrics_only, Arc::new(AtomicU64::new(0)), move |res| {
            let _ = proxy.send_event(AppEvent::Library(res));
        });
    }

    fn on_scanned(&mut self, res: ScanResult) {
        self.scans_in_flight = self.scans_in_flight.saturating_sub(1);
        if let Some(e) = res.error {
            self.scan_error = Some(e);
            return;
        }
        let n = res.tracks.len();
        if let Some(db) = &mut self.db {
            if let Err(e) = db.apply_scan(&res.folder, &res.tracks, loader::has_cache) {
                self.scan_error = Some(trf!("ライブラリに保存できません: {}", format!("{:#}", e)));
            }
            self.reload_library();
        } else {
            // DB が無いときはメモリ上で差し替える
            self.tracks.retain(|t| !t.path.starts_with(&res.folder));
            self.tracks.extend(res.tracks);
            self.refresh_batch();
        }
        if self.scans_in_flight == 0 {
            self.ui.notify(trf!("ライブラリを更新しました ({} 曲)", self.tracks.len().max(n)));
        }
    }

    fn add_folder(&mut self, folder: PathBuf) {
        if let Some(db) = &self.db {
            let _ = db.add_folder(&folder, self.recursive);
            self.folders = db.folders().unwrap_or_default();
        } else if !self.folders.iter().any(|f| f.path == folder) {
            self.folders.push(Folder { path: folder.clone(), recursive: self.recursive });
        }
        self.scan_folder(folder, self.recursive);
        if self.ui.view != ViewMode::Stage {
            self.switch_view(ViewMode::Library);
        }
    }

    /// 単独のファイルをライブラリに登録する。
    fn add_file(&mut self, path: &Path) {
        if self.tracks.iter().any(|t| t.path == path) {
            return;
        }
        let t = library::read_single(path);
        match &self.db {
            Some(db) => {
                let _ = db.add_track(&t);
                self.reload_library();
            }
            None => self.tracks.push(t),
        }
    }

    fn set_analysis(&mut self, path: &Path, state: AnalysisState) {
        if let Some(t) = self.tracks.iter_mut().find(|t| t.path == path) {
            t.analysis = state;
        }
        if let Some(db) = &self.db {
            let _ = db.set_analysis(path, state);
        }
    }

    fn pick_folder_dialog(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title(tr("音楽フォルダを追加"));
        if let Some(dir) = self.folders.last().map(|f| f.path.clone())
            && dir.is_dir()
        {
            dlg = dlg.set_directory(dir);
        }
        if let Some(folder) = dlg.pick_folder() {
            self.add_folder(folder);
        }
    }

    fn open_dialog(&mut self) {
        let picked = rfd::FileDialog::new().add_filter(tr("音声ファイル"), &AUDIO_EXTS).set_title(tr("曲を開く")).pick_file();
        if let Some(p) = picked {
            self.add_file(&p);
            self.open(p, false);
        }
    }

    fn add_files_dialog(&mut self) {
        let Some(files) = rfd::FileDialog::new().add_filter(tr("音声ファイル"), &AUDIO_EXTS).set_title(tr("ライブラリに曲を追加")).pick_files() else {
            return;
        };
        for f in &files {
            self.add_file(f);
        }
        self.ui.notify(trf!("{} 曲を追加しました", files.len()));
    }

    // ───────────── 再生 ─────────────

    /// 読み込み・解析をやめる (要件定義書 12.2)。裏のスレッドは次の段階に進まずに終わる。
    fn cancel_load(&mut self) {
        if !self.loading {
            return;
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.loading = false;
        self.pending_path = None;
        self.status = None;
        self.batch.set_paused(false);
    }

    fn open(&mut self, path: PathBuf, force: bool) {
        // 読み込み中に別の曲を選んだら、前の読み込みをやめて新しい曲を開く
        self.cancel_load();
        if let Some(s) = &self.song {
            s.source.set_playing(false);
        }
        self.song = None;
        self.loading = true;
        self.pending_path = Some(path.clone());
        self.status = Some(tr("解析の準備中…").into());
        self.llm_status = None;
        let my_gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.batch.set_paused(true);
        let proxy = self.proxy.clone();
        let llm = self.llm_enabled.then(|| self.llm_override.clone());
        let opts = LoadOptions { offline: self.offline, force, llm, send_music: self.cfg.ai.send_music, generation: self.generation.clone() };
        loader::spawn(path, opts, move |ev| {
            let _ = proxy.send_event(AppEvent::Load(my_gen, ev));
        });
    }

    fn on_loaded(&mut self, l: Loaded) {
        self.loading = false;
        if self.score_other.as_ref().is_some_and(|(p, _)| *p == l.path) {
            self.score_other = None;
        }
        self.batch.set_paused(false);
        self.pending_path = None;
        let source: Box<dyn AudioSource> = Box::new(LocalAudioSource::new(l.samples.clone(), l.channels, l.sample_rate, self.cfg.audio.output_device.as_deref()));
        // 記憶しているマスター音量を新しいトラックへ確実に引き継ぐ
        source.set_volume(self.effective_volume());
        source.seek(std::mem::take(&mut self.start_at));
        source.set_playing(!std::mem::take(&mut self.start_paused));
        self.visual.reset_for(&l.score);
        self.status = None;
        let has_lyrics = loader::score_has_lyrics(&l.score);
        self.set_analysis(&l.path, if has_lyrics { AnalysisState::Completed } else { AnalysisState::LyricsMissing });
        if let Some(db) = &self.db {
            let _ = db.record_play(&l.path);
            self.recent = db.recent(12).unwrap_or_default();
            if let Some(t) = self.tracks.iter_mut().find(|t| t.path == l.path) {
                t.play_count += 1;
                t.last_played = Some(library::now_unix());
            }
        }
        // アルバムアートは裏で読む (スキャン都市のサビで街に投影する)
        {
            let (tx, rx) = std::sync::mpsc::channel();
            let path = l.path.clone();
            std::thread::spawn(move || {
                let img = art::load_art(&path);
                let _ = tx.send((path, img));
            });
            self.city_art_rx = Some(rx);
            self.city_art = None;
            self.city_art_sent = false;
        }
        let open_export = self.pending_export.take_if(|p| *p == l.path).is_some();
        self.song = Some(Song {
            samples: l.samples,
            channels: l.channels,
            sample_rate: l.sample_rate,
            spectrum: RealtimeSpectrum::new(l.sample_rate as f32),
            source,
            score: l.score,
            path: l.path,
            from_cache: l.from_cache,
            was_playing: true,
        });
        self.last_input = Instant::now();
        if let Some(w) = &self.window {
            w.set_title(&self.title());
        }
        if open_export {
            self.open_export_dialog();
        }
    }

    // ───────────── 動画の書き出し ─────────────

    fn song_title(&self, s: &Song) -> String {
        let t = self.tracks.iter().find(|t| t.path == s.path).map(|t| t.title.clone()).filter(|t| !t.is_empty());
        t.or_else(|| s.score.meta.title.clone()).unwrap_or_else(|| file_stem(&s.path).to_string())
    }

    /// 読み込んである曲の書き出しダイアログを開く。
    fn open_export_dialog(&mut self) {
        let Some(s) = &self.song else { return };
        let (path, title) = (s.path.clone(), self.song_title(s));
        if let Some(g) = self.gui.as_mut() {
            g.open_export(path, title, self.cfg.export.clone());
        }
    }

    fn request_export(&mut self, path: PathBuf) {
        if self.export_job.is_some() {
            self.ui.notify(tr("ほかの曲を書き出し中です"));
            return;
        }
        if self.song.as_ref().is_some_and(|s| s.path == path) {
            self.open_export_dialog();
        } else {
            // 曲を (一時停止で) 読み込んでから開く
            self.pending_export = Some(path.clone());
            self.start_paused = true;
            self.open(path, false);
        }
    }

    fn start_export(&mut self, path: PathBuf, settings: config::ExportConfig) {
        self.cfg.export = settings.clone();
        config::save_export(&self.cfg.export);
        let (Some(s), Some(r)) = (self.song.as_ref().filter(|s| s.path == path), self.renderer.as_ref()) else {
            self.ui.notify(tr("曲が読み込まれていないので書き出せません"));
            return;
        };
        let title = self.song_title(s);
        let safe: String = title.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) || c.is_control() { '_' } else { c }).collect();
        let dir = settings.dir.clone().filter(|d| d.is_dir()).or_else(dirs::video_dir).or_else(|| path.parent().map(Path::to_path_buf));
        let mut dlg = rfd::FileDialog::new().set_title(tr("動画の保存先")).add_filter("MP4", &["mp4"]).set_file_name(format!("{safe}.mp4"));
        if let Some(d) = dir {
            dlg = dlg.set_directory(d);
        }
        let Some(mut out) = dlg.save_file() else { return };
        if out.extension().is_none() {
            out.set_extension("mp4");
        }
        self.cfg.export.dir = out.parent().map(Path::to_path_buf);
        config::save_export(&self.cfg.export);
        let look = export::Look {
            mode: self.mode,
            theme: self.theme,
            fx: self.fx_level,
            scene_settings: self.visual.scene_settings,
            wire_user: self.visual.wire_user,
            bloom: self.visual.bloom_scale,
            scene_scale: self.cfg.visual.scene_scale(),
            motion_scale: self.motion.scale(),
            scan_lyrics: self.cfg.visual.scan_lyrics,
            scan_route: self.cfg.visual.scan_route,
            scan_hud: self.cfg.visual.scan_hud,
            show_next_lyric: self.cfg.visual.show_next_lyric,
            lyrics_center: self.cfg.stage.lyrics_position == "center",
            lyric_kinetic: self.lyric_kinetic,
        };
        let req = export::Request {
            samples: s.samples.clone(),
            channels: s.channels,
            sample_rate: s.sample_rate,
            score: s.score.clone(),
            title,
            art: self.city_art.clone(),
            look,
            settings: self.cfg.export.clone(),
            out,
        };
        let (device, queue) = r.gpu();
        self.export_job = Some(export::start(device, queue, req));
    }

    /// 書き出しが終わったら知らせる。
    fn poll_export(&mut self) {
        let Some(job) = &self.export_job else { return };
        let msg = match job.poll() {
            export::JobState::Running => return,
            export::JobState::Done => trf!("動画を書き出しました: {}", job.out.display()),
            export::JobState::Cancelled => tr("動画の書き出しを中止しました").into(),
            export::JobState::Failed(e) => trf!("動画を書き出せませんでした: {}", e),
        };
        self.ui.notify(msg);
        self.export_job = None;
    }

    /// キャッシュが消えた曲の解析状態を「未解析」に戻し、裏の解析に回す。
    fn sync_analysis_with_cache(&mut self) {
        let stale: Vec<PathBuf> = self
            .tracks
            .iter()
            .filter(|t| matches!(t.analysis, AnalysisState::Completed | AnalysisState::LyricsMissing) && !loader::has_cache(&t.path))
            .map(|t| t.path.clone())
            .collect();
        for p in stale {
            self.set_analysis(&p, AnalysisState::NotAnalyzed);
        }
        self.refresh_batch();
    }

    /// 終了時に、ウィンドウの大きさと再生中の曲を覚えておく。
    /// 設定と再生位置を保存して終わる。
    fn quit(&mut self, el: &ActiveEventLoop) {
        if let Some(j) = &self.export_job {
            j.cancel();
        }
        if self.volume_dirty {
            self.flush_audio_prefs();
        }
        self.save_session();
        el.exit();
    }

    fn save_session(&mut self) {
        if self.desktop_restore.is_some() {
            // Desktop の小窓のまま閉じたときは、小窓の位置を覚えて元の大きさは変えない
            if let Some(w) = &self.window
                && let Ok(p) = w.outer_position()
            {
                self.cfg.stage.desktop_pos = Some([p.x, p.y]);
                config::save_stage(&self.cfg.stage);
            }
        } else if let Some(w) = &self.window
            && w.fullscreen().is_none()
            && !w.is_maximized()
        {
            let s = w.inner_size().to_logical::<f64>(w.scale_factor());
            self.cfg.general.window_size = Some([s.width, s.height]);
        }
        self.cfg.general.last_track = self.song.as_ref().map(|s| s.path.clone());
        self.cfg.general.last_position = self.song.as_ref().map(|s| s.source.position()).unwrap_or(0.0);
        config::save_general(&self.cfg.general);
    }

    /// 歌詞の探し方を保存して反映する。歌詞の有無が変わりうるのでフォルダを読み直す。
    fn apply_lyrics_prefs(&mut self) {
        lucid_core::lyrics::set_search(self.cfg.lyrics.search());
        config::save_lyrics(&self.cfg.lyrics);
        self.scan_all();
    }

    /// 手入力した歌詞を保存する。既に歌詞ファイルがあればそれを書き換え、
    /// 無ければ音声ファイルの隣に (時刻付きなら .lrc、無ければ .txt)、書けなければアプリの歌詞フォルダに書く。
    fn save_lyrics(&mut self, audio: &Path, text: &str) {
        let ext = if lucid_core::lyrics::lrc::parse(text).is_some() { "lrc" } else { "txt" };
        let stem = audio.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let target = lucid_core::lyrics::lyric_candidates(audio).into_iter().find(|p| p.is_file()).unwrap_or_else(|| audio.with_extension(ext));
        let written = std::fs::write(&target, text).map(|_| target.clone()).or_else(|_| {
            let dir = config::app_lyrics_dir().ok_or_else(|| std::io::Error::other(tr("保存先がありません")))?;
            std::fs::create_dir_all(&dir)?;
            let p = dir.join(format!("{stem}.{ext}"));
            std::fs::write(&p, text).map(|_| p)
        });
        match written {
            Ok(p) => {
                let t = library::read_single(audio);
                if let Some(db) = &self.db {
                    let _ = db.add_track(&t);
                    let _ = db.set_analysis(audio, AnalysisState::NotAnalyzed);
                }
                if let Some(old) = self.tracks.iter_mut().find(|x| x.path == audio) {
                    *old = LibraryTrack { analysis: AnalysisState::NotAnalyzed, ..t };
                }
                self.ui.notify(trf!("歌詞を保存しました ({})", p.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
                if self.song.as_ref().is_some_and(|s| s.path == audio) {
                    self.start_at = self.song.as_ref().map(|s| s.source.position()).unwrap_or(0.0);
                    self.open(audio.to_path_buf(), true);
                } else {
                    self.refresh_batch();
                }
            }
            Err(e) => self.ui.notify(trf!("歌詞を保存できません: {}", e)),
        }
    }

    /// Visual Score 画面に出す曲。開いた曲があればそれ、無ければ再生中の曲。
    fn score_view_input(&self, t: f64) -> Option<gui::ScoreView<'_>> {
        let (path, score, playing) = match (&self.score_other, &self.song) {
            (Some((p, sc)), _) => (p.as_path(), sc, false),
            (None, Some(s)) => (s.path.as_path(), &s.score, true),
            _ => return None,
        };
        let track = self.tracks.iter().find(|t| t.path == path);
        Some(gui::ScoreView {
            path,
            title: track.map(|t| t.title.as_str()).or(score.meta.title.as_deref()).unwrap_or_else(|| file_stem(path)),
            artist: track.map(|t| t.artist.as_str()).or(score.meta.artist.as_deref()).unwrap_or(""),
            score,
            is_playing_track: playing,
            t,
        })
    }

    fn open_score(&mut self, p: PathBuf) {
        if self.song.as_ref().is_some_and(|s| s.path == p) {
            self.score_other = None;
        } else if let Some(sc) = loader::cached_score(&p) {
            self.score_other = Some((p, sc));
        } else {
            self.ui.notify(tr("まだ解析されていない曲です。再生すると解析します"));
            return;
        }
        self.switch_view(ViewMode::Score);
    }

    fn current_path(&self) -> Option<&Path> {
        self.song.as_ref().map(|s| s.path.as_path()).or(self.pending_path.as_deref())
    }

    /// 前後の曲の候補。Library から再生したときはその表示順、そうでなければライブラリ全体。
    fn play_list(&self) -> Vec<PathBuf> {
        if !self.play_context.is_empty() {
            return self.play_context.clone();
        }
        self.tracks.iter().filter(|t| !self.filter_lyrics || t.lyrics.has_lyrics()).map(|t| t.path.clone()).collect()
    }

    fn play_adjacent(&mut self, step: isize, auto_triggered: bool) {
        // 次の曲はキューを優先する
        if step > 0 && !self.queue.is_empty() {
            let next = self.queue.remove(0);
            self.open(next, false);
            return;
        }
        let list = self.play_list();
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
            self.handle_action(act);
        }
    }

    fn handle_action(&mut self, act: UiAction) {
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

    fn persist_llm_settings(&mut self) {
        self.llm_override.enabled = self.llm_enabled;
        self.cfg.llm = self.llm_override.clone();
        config::save_llm(&self.llm_override, self.llm_changed);
    }

    fn spawn_llm_test(&mut self) {
        let mut cfg = self.llm_override.clone();
        cfg.enabled = true;
        self.llm_test_status = Some(tr("接続を確認しています…").into());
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
                    (Some(t), Some(a)) => format!("{t} — {a} | Lucid"),
                    (Some(t), None) => format!("{t} | Lucid"),
                    _ => format!("{} | Lucid", file_name(&s.path)),
                }
            }
            None => "Lucid".into(),
        }
    }

    fn on_key(&mut self, key: &Key) {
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

    fn toggle_fullscreen(&self) {
        if let Some(w) = &self.window {
            w.set_fullscreen(match w.fullscreen() {
                Some(_) => None,
                None => Some(self.fullscreen_on(w)),
            });
        }
    }

    /// GPU デバイスを失ったら、描画とその上の egui を作り直す。
    fn recover_gpu(&mut self) {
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

    fn frame(&mut self) {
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
        }
        self.handle_actions(gui_actions);
    }
}

fn view_key(v: ViewMode) -> &'static str {
    match v {
        ViewMode::Library => "library",
        ViewMode::Stage => "stage",
        _ => "home",
    }
}

fn parse_view(s: &str) -> ViewMode {
    match s {
        "library" => ViewMode::Library,
        "stage" => ViewMode::Stage,
        _ => ViewMode::Home,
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

fn mmss(t: f64) -> String {
    let s = t.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn file_stem(p: &Path) -> &str {
    p.file_stem().and_then(|s| s.to_str()).unwrap_or("")
}

/// タイトルバー・タスクバー・Alt+Tab に出るアイコンを付ける。
/// Windows では exe に埋め込んだアイコン (build.rs) を画面の拡大率に合った大きさで読む。
fn set_window_icon(w: &Window) {
    #[cfg(windows)]
    {
        use winit::dpi::PhysicalSize;
        use winit::platform::windows::{IconExtWindows, WindowExtWindows};
        use winit::window::Icon;
        let px = |base: f64| {
            let n = (base * w.scale_factor()).round() as u32;
            Some(PhysicalSize::new(n, n))
        };
        if let Ok(small) = Icon::from_resource(1, px(16.0)) {
            w.set_window_icon(Some(small));
        }
        if let Ok(big) = Icon::from_resource(1, px(32.0)) {
            w.set_taskbar_icon(Some(big));
        }
    }
    #[cfg(not(windows))]
    {
        static PNG: &[u8] = include_bytes!("../assets/icon/lucid-64.png");
        if let Ok(img) = image::load_from_memory_with_format(PNG, image::ImageFormat::Png) {
            let img = img.into_rgba8();
            let (iw, ih) = img.dimensions();
            if let Ok(icon) = winit::window::Icon::from_rgba(img.into_raw(), iw, ih) {
                w.set_window_icon(Some(icon));
            }
        }
    }
}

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

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli_offline = args.iter().any(|a| a == "--offline");
    let force = args.iter().any(|a| a == "--reanalyze");
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let start_at = value("--start").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let takes_value = ["--start", "--llm-model", "--llm-endpoint", "--llm-api-key", "--mode", "--theme", "--fx"];

    let cfg = config::load();
    i18n::set_language(&cfg.general.language);
    lucid_core::lyrics::set_search(cfg.lyrics.search());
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
    let theme = value("--theme").and_then(|v| Theme::parse(&v)).or_else(|| Theme::parse(&cfg.visual.theme)).unwrap_or(Theme::Original);
    let fx_level = value("--fx").and_then(|v| FxLevel::parse(&v)).or_else(|| FxLevel::parse(&cfg.visual.fx)).unwrap_or(FxLevel::Normal);

    let initial = args
        .iter()
        .enumerate()
        .find(|(i, a)| !a.starts_with("--") && (*i == 0 || !takes_value.contains(&args[i - 1].as_str())))
        .map(|(_, p)| (PathBuf::from(p), force));
    let default_view = parse_view(&cfg.general.default_view);
    // ファイルを指定して起動したときはそのままステージで見せる
    let start_view = if initial.as_ref().is_some_and(|(p, _)| !p.is_dir()) { ViewMode::Stage } else { default_view };

    let mut visual = VisualState::new();
    visual.set_mode(mode);
    visual.set_theme(theme);
    visual.set_fx_level(fx_level);
    visual.scene_settings = cfg.visual.scene_settings();
    visual.wire_user = cfg.visual.wire_scale();
    visual.bloom_scale = cfg.performance.bloom;
    player::set_buffer_frames(cfg.audio.buffer_frames);
    // 解析キャッシュが上限を超えていたら古いものから消す (起動を待たせないよう裏で)
    let cache_limit = cfg.performance.cache_mb as u64 * 1024 * 1024;
    std::thread::spawn(move || loader::prune_cache(cache_limit));
    // 前回の曲を続きから (一時停止で) 開く
    let resume = (cfg.general.resume_last && initial.is_none())
        .then(|| cfg.general.last_track.clone().filter(|p| p.is_file()).map(|p| (p, cfg.general.last_position)))
        .flatten();

    // ライブラリ DB を開き、v0.1 の単一フォルダ設定があれば移す
    let db = match library_db::default_path().map(|p| LibraryDb::open(&p)) {
        Some(Ok(db)) => Some(db),
        Some(Err(e)) => {
            eprintln!("{e:#}");
            None
        }
        None => None,
    };
    if let (Some(db), Some(folder)) = (&db, cfg.library.folder.clone())
        && db.add_folder(&folder, cfg.library.recursive).is_ok()
    {
        config::update(|c| c.library.folder = None);
    }
    let (tracks, folders, recent) = match &db {
        Some(db) => (db.tracks().unwrap_or_default(), db.folders().unwrap_or_default(), db.recent(12).unwrap_or_default()),
        None => Default::default(),
    };

    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0x5eed_cafe) | 1;

    let event_loop = EventLoop::<AppEvent>::with_user_event().build()?;
    let batch_proxy = event_loop.create_proxy();
    let batch = batch::BatchAnalyzer::new(offline, move |ev| {
        let _ = batch_proxy.send_event(AppEvent::Batch(ev));
    });
    let mut app = App {
        proxy: event_loop.create_proxy(),
        batch,
        output_devices: Vec::new(),
        monitors: Vec::new(),
        score_other: None,
        start_paused: false,
        resume,
        cache_bytes: 0,
        next_frame_at: Instant::now(),
        background_analysis: cfg.library.background_analysis,
        offline,
        llm_enabled,
        llm_override,
        llm_changed: config::LlmChanged::default(),
        generation: Arc::new(AtomicU64::new(0)),
        llm_status: None,
        llm_test_status: None,
        modifiers: ModifiersState::empty(),
        initial,
        start_at,
        window: None,
        renderer: None,
        gui: None,
        visual,
        wire: WireLayer::new(),
        ui: UiState::new(start_view),
        prev_view: if start_view == ViewMode::Stage { ViewMode::Home } else { start_view },
        default_view,
        ui_theme: UiTheme::parse(&cfg.visual.ui_theme),
        mode,
        theme,
        fx_level,
        motion: MotionLevel::parse(&cfg.visual.motion),
        lyric_kinetic: cfg.visual.lyric_kinetic,
        show_hud: cfg.visual.show_hud,
        show_lyrics: cfg.visual.show_lyrics,
        volume: cfg.audio.volume.clamp(0.0, 1.5),
        muted: false,
        volume_dirty: false,
        last_volume_save: Instant::now(),
        repeat: RepeatMode::parse(&cfg.audio.repeat),
        shuffle: cfg.audio.shuffle,
        auto_next: cfg.audio.auto_next,
        db,
        folders,
        tracks,
        recent,
        filter_lyrics: cfg.library.filter_lyrics,
        layout: ui::LibLayout::parse(&cfg.library.layout),
        recursive: cfg.library.recursive,
        scans_in_flight: 0,
        city_art: None,
        city_art_rx: None,
        city_art_sent: true,
        scan_error: None,
        queue: Vec::new(),
        play_context: Vec::new(),
        pending_path: None,
        song: None,
        export_job: None,
        pending_export: None,
        status: None,
        loading: false,
        last_input: Instant::now(),
        focused: true,
        quit_requested: false,
        last_frame: Instant::now(),
        frame_ms: 16.7,
        rng_state: seed,
        desktop_restore: None,
        display: None,
        gpu_retry_at: None,
        cfg,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
