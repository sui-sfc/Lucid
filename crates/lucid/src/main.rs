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
/// `App` のメソッドを機能ごとに分けたもの (中身は `app/*.rs`)
mod app {
    mod actions;
    mod events;
    mod export_ops;
    mod frame;
    mod library_ops;
    mod playback;
    mod window;
}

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
