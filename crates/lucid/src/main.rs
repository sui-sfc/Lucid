//! Lucid: 歌詞と音楽構造を先読みして描く、サイバーパンク・オーディオビジュアライザー。
//!
//! 使い方: `lucid [音声ファイル] [--offline] [--reanalyze] [--start 秒] [--no-llm] [--llm-model 名前] [--llm-endpoint URL] [--mode cyberwire|cybergrid|aurora] [--theme cyberpunk|neontokyo|netrunner|original] [--fx normal|overdrive|minimal]`
//! ファイルはウィンドウへのドラッグ＆ドロップや O キーでも開ける。

// リリースビルドでは Windows のコンソール窓を出さない
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod config;
mod loader;
mod player;
mod render;
mod visual;
mod wire;
mod wire_shapes;

use config::Config;
use loader::{LoadEvent, LoadOptions, Loaded};
use lucid_core::VisualScore;
use lucid_core::lyrics::llm::LlmConfig;
use lucid_core::spectrum::{BANDS, RealtimeSpectrum};
use player::Player;
use render::Renderer;
use render::text::{TextFrame, lyric_at};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use visual::{FxLevel, Theme, VisualMode, VisualState};
use wire::WireLayer;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Fullscreen, Window, WindowId};

const AUDIO_EXTS: [&str; 9] = ["mp3", "flac", "wav", "ogg", "m4a", "aac", "opus", "aiff", "caf"];

struct Song {
    player: Player,
    samples: Arc<Vec<f32>>,
    channels: usize,
    score: VisualScore,
    spectrum: RealtimeSpectrum,
    path: PathBuf,
    from_cache: bool,
}

struct App {
    proxy: EventLoopProxy<LoadEvent>,
    cfg: Config,
    offline: bool,
    llm: Option<LlmConfig>,
    /// 開いた曲の番号 (裏の LLM 解析を古い曲のまま続けないため)
    generation: Arc<AtomicU64>,
    /// 裏で動いている LLM 解析の状況
    llm_status: Option<String>,
    initial: Option<(PathBuf, bool)>,
    /// 最初の曲を再生し始める位置 (秒)
    start_at: f64,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    visual: VisualState,
    wire: WireLayer,
    mode: VisualMode,
    theme: Theme,
    fx_level: FxLevel,
    song: Option<Song>,
    /// 画面中央に出すメッセージ (読み込み中・エラーなど)
    status: Option<String>,
    loading: bool,
    show_hud: bool,
    show_lyrics: bool,
    last_input: Instant,
    last_frame: Instant,
}

impl App {
    fn save_visual_prefs(&mut self) {
        self.cfg.visual.mode = self.mode.key().into();
        self.cfg.visual.theme = self.theme.key().into();
        self.cfg.visual.fx = self.fx_level.key().into();
        config::save_visual(&self.cfg.visual);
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
        self.status = Some(format!("// LOADING SIGNAL\n{}\n解析準備中…", file_name(&path)));
        self.llm_status = None;
        self.generation.fetch_add(1, Ordering::SeqCst);
        let proxy = self.proxy.clone();
        let opts = LoadOptions { offline: self.offline, force, llm: self.llm.clone(), generation: self.generation.clone() };
        loader::spawn(path, opts, move |ev| {
            let _ = proxy.send_event(ev);
        });
    }

    fn on_loaded(&mut self, l: Loaded) {
        self.loading = false;
        let player = Player::new(l.samples.clone(), l.channels, l.sample_rate);
        player.seek(std::mem::take(&mut self.start_at));
        player.set_playing(true);
        self.visual.reset_for(&l.score);
        self.status = None;
        self.song = Some(Song {
            spectrum: RealtimeSpectrum::new(l.sample_rate as f32),
            player,
            samples: l.samples,
            channels: l.channels,
            score: l.score,
            path: l.path,
            from_cache: l.from_cache,
        });
        self.last_input = Instant::now();
        if let Some(w) = &self.window {
            w.set_title(&self.title());
        }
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
            None => "LUCID // CYBER AUDIO VISUALIZER".into(),
        }
    }

    fn open_dialog(&mut self) {
        let picked = rfd::FileDialog::new().add_filter("音声ファイル", &AUDIO_EXTS).set_title("曲を開く").pick_file();
        if let Some(p) = picked {
            self.open(p, false);
        }
    }

    fn on_key(&mut self, key: &Key, el: &ActiveEventLoop) {
        self.last_input = Instant::now();
        let song = self.song.as_ref();
        match key {
            Key::Named(NamedKey::Space) => {
                if let Some(s) = song {
                    s.player.set_playing(!s.player.is_playing());
                }
            }
            Key::Named(NamedKey::ArrowLeft) => {
                if let Some(s) = song {
                    s.player.seek(s.player.position() - 5.0);
                }
            }
            Key::Named(NamedKey::ArrowRight) => {
                if let Some(s) = song {
                    s.player.seek(s.player.position() + 5.0);
                }
            }
            Key::Named(NamedKey::ArrowUp) => {
                if let Some(s) = song {
                    s.player.set_volume(s.player.volume() + 0.1);
                }
            }
            Key::Named(NamedKey::ArrowDown) => {
                if let Some(s) = song {
                    s.player.set_volume(s.player.volume() - 0.1);
                }
            }
            Key::Named(NamedKey::F11) => self.toggle_fullscreen(),
            Key::Named(NamedKey::Escape) => match &self.window {
                Some(w) if w.fullscreen().is_some() => w.set_fullscreen(None),
                _ => el.exit(),
            },
            Key::Character(c) => match c.to_lowercase().as_str() {
                "f" => self.toggle_fullscreen(),
                "o" => self.open_dialog(),
                "h" => self.show_hud = !self.show_hud,
                "l" => self.show_lyrics = !self.show_lyrics,
                "v" => {
                    self.mode = self.mode.next();
                    self.visual.set_mode(self.mode);
                    self.save_visual_prefs();
                }
                "t" => {
                    self.theme = self.theme.next();
                    self.visual.set_theme(self.theme);
                    self.save_visual_prefs();
                }
                "g" => {
                    self.fx_level = self.fx_level.next();
                    self.visual.set_fx_level(self.fx_level);
                    self.save_visual_prefs();
                }
                "r" => {
                    if let Some(p) = self.song.as_ref().map(|s| s.path.clone()) {
                        self.open(p, true);
                    }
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
        let Some(renderer) = self.renderer.as_mut() else { return };
        let size = renderer.size();

        let mut text = TextFrame::default();
        let mut spectrum = [0.0f32; BANDS];
        let mut song_t = 0.0;
        match self.song.as_mut() {
            Some(s) => {
                let t = s.player.position();
                let playing = s.player.is_playing();
                let frame_pos = (t * s.player.sample_rate as f64) as usize;
                let bands = *s.spectrum.update(&s.samples, s.channels, frame_pos, if playing { dt } else { dt * 0.3 });
                spectrum = bands;
                song_t = t;
                self.visual.update(Some(&s.score), t, dt, size, playing, &bands);
                if self.show_lyrics {
                    let (lyric, next) = lyric_at(&s.score, t);
                    text.lyric = lyric;
                    text.next_line = next;
                }
                let idle = self.last_input.elapsed() > Duration::from_secs(5);
                if self.show_hud && (!idle || !playing) {
                    text.hud = Some(hud(s, t, playing, self.mode, self.theme, self.fx_level, &self.visual.globals, self.llm_status.as_deref()));
                }
                if !playing && t < 0.01 {
                    text.center = Some("[ SPACE ] TO INITIATE PLAYBACK".into());
                }
            }
            None => {
                self.visual.update(None, 0.0, dt, size, false, &[0.0; BANDS]);
                text.center = Some(self.status.clone().unwrap_or_else(|| {
                    "L U C I D  //  CYBER AUDIO VISUALIZER\n\n音声ファイルをドラッグ＆ドロップ、または [O] キーで開く\n[V] モード切替   [T] テーマ切替   [G] グリッチ強度\n同名の .lrc があれば歌詞と演出を同期します".into()
                }));
            }
        }
        text.beat_pulse = self.visual.globals.beat[1];
        let mc = self.visual.globals.col_main;
        let ac = self.visual.globals.col_accent;
        text.main_col = [mc[0], mc[1], mc[2]];
        text.accent = [ac[0], ac[1], ac[2]];

        let g = &self.visual.globals;
        let frame = wire::Frame {
            song_t,
            vt: g.res_time[2],
            g,
            aspect: size.0 / size.1.max(1.0),
            spectrum: &spectrum,
            wire_alpha: self.visual.wire_mode,
            show_hud_frame: self.show_hud,
        };
        self.wire.update(self.song.as_ref().map(|s| &s.score), &frame);
        renderer.render(&self.visual, &self.wire.segs, &text);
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
                    let parts: Vec<String> = w.sketch.iter().map(|p| if p.count > 1 { format!("{}×{}", p.shape.name(), p.count) } else { p.shape.name().into() }).collect();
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
        "[LUCID // {} // {} // FX:{}]\n{title}{artist}\n{} {} / {}   VOL {:.0}%{}\nKEY {} · {bpm} · SEC {section} · CHORD {chord}{mod_info}{prog_info}\nTENS {}  VOCAL {}  PERC {}  NOISE {}   SYNC {:.0}%  HARM {:.0}%\nMOOD V:{:+.2} A:{:.2}   {lyrics}{wire}{}\n\n[Space] 再生 [←→] 5秒 [↑↓] 音量 [V] モード [T] テーマ [G] FX [F] 全画面 [O] 開く [L] 歌詞 [H] HUD [R] 再解析",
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

fn file_name(p: &std::path::Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

impl ApplicationHandler<LoadEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("LUCID // CYBER AUDIO VISUALIZER")
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0))
            .with_min_inner_size(winit::dpi::LogicalSize::new(320.0, 200.0));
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
        if let Some((p, force)) = self.initial.take() {
            self.open(p, force);
        }
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, ev: LoadEvent) {
        match ev {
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
                self.status = Some(format!("// SIGNAL ERROR\n読み込みに失敗しました\n{e}"));
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => {
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(s.width, s.height);
                }
            }
            WindowEvent::DroppedFile(p) => self.open(p, false),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => self.on_key(&event.logical_key, el),
            WindowEvent::CursorMoved { .. } => self.last_input = Instant::now(),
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

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let offline = args.iter().any(|a| a == "--offline");
    let force = args.iter().any(|a| a == "--reanalyze");
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let start_at = value("--start").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let takes_value = ["--start", "--llm-model", "--llm-endpoint", "--mode", "--theme", "--fx"];
    let mut cfg = config::load();
    if let Some(m) = value("--llm-model") {
        cfg.llm.model = Some(m);
    }
    if let Some(e) = value("--llm-endpoint") {
        cfg.llm.endpoint = Some(e);
    }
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

    let llm = (cfg.llm.enabled && !args.iter().any(|a| a == "--no-llm")).then_some(cfg.llm.clone());
    let initial = args
        .iter()
        .enumerate()
        .find(|(i, a)| !a.starts_with("--") && (*i == 0 || !takes_value.contains(&args[i - 1].as_str())))
        .map(|(_, p)| (PathBuf::from(p), force));

    let mut visual = VisualState::new();
    visual.set_mode(mode);
    visual.set_theme(theme);
    visual.set_fx_level(fx_level);

    let event_loop = EventLoop::<LoadEvent>::with_user_event().build()?;
    let mut app = App {
        proxy: event_loop.create_proxy(),
        cfg,
        offline,
        llm,
        generation: Arc::new(AtomicU64::new(0)),
        llm_status: None,
        initial,
        start_at,
        window: None,
        renderer: None,
        visual,
        wire: WireLayer::new(),
        mode,
        theme,
        fx_level,
        song: None,
        status: None,
        loading: false,
        show_hud: true,
        show_lyrics: true,
        last_input: Instant::now(),
        last_frame: Instant::now(),
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
