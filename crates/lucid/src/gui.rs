//! 操作画面 (Home / Library / Settings / Mini Player)。egui で描き、映像の上に重ねる。
//!
//! 要件定義書の不変条件 4: 操作画面は「使いやすさ」を優先し、Visual Stage (`ui.rs`) とは明確に分ける。
//! この画面は状態を持たない描画関数の集まりで、操作はすべて `UiAction` としてアプリに返す。

use crate::ui::{LibLayout, SceneParam};
use lucid_core::semantics::SceneId;
use crate::i18n::tr;
use crate::art::ArtCache;
mod score_view;
mod export_view;
mod chrome;
mod library_view;
mod player_bar;
mod settings;
mod stage_panel;
mod widgets;
use chrome::*;
use library_view::*;
use player_bar::*;
use stage_panel::*;
use widgets::*;
pub use export_view::ExportStatus;
pub use score_view::ScoreView;
use crate::config::{VisualConfig, AI_PROVIDERS, GeneralConfig, MotionLevel, PerformanceConfig, RepeatMode, STAGE_DISPLAYS, StageConfig, UiTheme};
use crate::library::{AnalysisState, LibraryTrack, LyricsKind};
use crate::library_db::Folder;
use crate::render::GuiFrame;
use crate::render::text::FontBytes;
use crate::ui::{LlmField, UiAction, ViewMode};
use crate::visual::{FxLevel, Theme, VisualMode};
use egui::{Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, RichText, Sense, Stroke, Vec2};
use lucid_core::VisualScore;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use winit::window::Window;

/// 再生中の曲の情報。
pub struct NowPlaying<'a> {
    pub path: &'a Path,
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub t: f64,
    pub duration: f64,
    pub playing: bool,
    pub score: &'a VisualScore,
}

/// 1 フレーム分の、画面に出すアプリの状態。
pub struct GuiInput<'a> {
    pub view: ViewMode,
    pub ui_theme: UiTheme,
    pub tracks: &'a [LibraryTrack],
    pub folders: &'a [Folder],
    pub recent: &'a [PathBuf],
    pub queue: &'a [PathBuf],
    pub now: Option<NowPlaying<'a>>,
    /// 読み込み中の曲と進捗メッセージ
    pub loading: Option<(&'a Path, &'a str)>,
    pub scanning: bool,
    /// 裏で一括解析している曲と (終わった数, 全体)
    pub batch_current: Option<&'a Path>,
    pub batch_progress: Option<(usize, usize)>,
    pub background_analysis: bool,
    pub import_lyrics_only: bool,
    pub lyrics_dir: Option<&'a Path>,
    pub lyrics_lang: &'a str,
    pub ai_provider: &'a str,
    pub ai_send_music: bool,
    pub perf: &'a PerformanceConfig,
    pub general: &'a GeneralConfig,
    pub buffer_frames: u32,
    /// 選べる GPU と、今使っている GPU
    pub gpus: &'a [String],
    pub gpu_in_use: &'a str,
    /// 解析キャッシュの合計 (バイト)
    pub cache_bytes: u64,
    /// 出力デバイスの一覧 (ID, 表示名) と選んでいるもの (None は既定)
    pub output_devices: &'a [(String, String)],
    pub output_device: Option<&'a str>,
    /// 接続されているディスプレイの名前
    pub monitors: &'a [String],
    /// Visual Score 画面に出す曲 (再生中の曲、または開いた曲)
    pub score_view: Option<ScoreView<'a>>,
    pub scan_error: Option<&'a str>,
    pub volume: f32,
    pub muted: bool,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    pub auto_next: bool,
    pub mode: VisualMode,
    pub theme: Theme,
    pub fx: FxLevel,
    pub motion: MotionLevel,
    pub lyric_kinetic: bool,
    /// 歌詞のワイヤーフレームを描くか・その強さ
    /// 映像の設定 (情景レイヤーなど)
    pub visual_cfg: &'a VisualConfig,
    /// 今の情景 (Scene Layer がオフなら None)
    pub scene: Option<SceneId>,
    pub wire_on: bool,
    pub wire_intensity: f32,
    /// 前景とリングの選択 (設定の文字列: auto / off / 型のキー)
    pub foreground: &'a str,
    pub ring: &'a str,
    pub show_lyrics: bool,
    pub show_hud: bool,
    /// Stage の表示モードと歌詞の位置
    pub stage: &'a StageConfig,
    pub llm_enabled: bool,
    pub llm_endpoint: &'a str,
    pub llm_model: &'a str,
    pub llm_key_display: &'a str,
    pub llm_test_status: Option<&'a str>,
    pub llm_status: Option<&'a str>,
    pub offline: bool,
    pub recursive: bool,
    pub filter_lyrics: bool,
    pub layout: LibLayout,
    pub default_view: ViewMode,
    pub toast: Option<&'a str>,
    /// FPS 表示 (FPS, 1 フレームの ms)。None なら出さない
    pub fps: Option<(f32, f32)>,
    /// 動いている動画の書き出し
    pub export: Option<ExportStatus<'a>>,
    /// ウィンドウの状態 (独自のタイトルバーと端のリサイズに使う)
    pub chrome: WindowChrome,
}

/// ウィンドウの枠の状態。`custom` なら OS の枠を消し、Lucid のタイトルバーを描く。
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowChrome {
    pub custom: bool,
    pub maximized: bool,
    pub focused: bool,
    pub fullscreen: bool,
}

impl WindowChrome {
    /// タイトルバーを出すか (全画面では出さない)
    fn title_bar(&self) -> bool {
        self.custom && !self.fullscreen
    }
    /// 端をつかんで大きさを変えられるか
    fn resizable(&self) -> bool {
        self.custom && !self.fullscreen && !self.maximized
    }
}

pub struct GuiOutput {
    pub actions: Vec<UiAction>,
    /// Home で映像を見せる領域 (物理ピクセル: x, y, w, h)
    pub visual_rect: Option<[f32; 4]>,
    pub frame: GuiFrame,
    /// Stage で操作 UI が見えている度合い (0..1)
    pub stage_chrome: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortKey {
    Title,
    Artist,
    Album,
    Duration,
    Added,
    LastPlayed,
}

impl SortKey {
    const ALL: [SortKey; 6] = [Self::Title, Self::Artist, Self::Album, Self::Duration, Self::Added, Self::LastPlayed];

    fn label(self) -> &'static str {
        match self {
            Self::Title => tr("曲名"),
            Self::Artist => tr("アーティスト"),
            Self::Album => tr("アルバム"),
            Self::Duration => tr("長さ"),
            Self::Added => tr("追加日"),
            Self::LastPlayed => tr("最近再生"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StateFilter {
    All,
    NotAnalyzed,
    Failed,
}

enum Confirm {
    RemoveTrack(PathBuf, String),
    RemoveFolder(PathBuf),
}

/// テーマごとの配色。
#[derive(Clone, Copy)]
struct Pal {
    bg: Color32,
    panel: Color32,
    panel_hi: Color32,
    line: Color32,
    text: Color32,
    dim: Color32,
    accent: Color32,
    ok: Color32,
    warn: Color32,
    bad: Color32,
    radius: u8,
}

impl Pal {
    fn of(t: UiTheme) -> Self {
        match t {
            UiTheme::Standard => Self {
                bg: Color32::from_rgb(10, 11, 14),
                panel: Color32::from_rgba_unmultiplied(16, 17, 21, 238),
                panel_hi: Color32::from_rgb(30, 32, 39),
                line: Color32::from_rgb(40, 43, 52),
                text: Color32::from_rgb(232, 234, 240),
                dim: Color32::from_rgb(140, 146, 160),
                accent: Color32::from_rgb(160, 196, 255),
                ok: Color32::from_rgb(132, 214, 170),
                warn: Color32::from_rgb(236, 200, 120),
                bad: Color32::from_rgb(240, 128, 128),
                radius: 10,
            },
            UiTheme::Cyberpunk => Self {
                bg: Color32::from_rgb(3, 6, 14),
                panel: Color32::from_rgba_unmultiplied(5, 10, 22, 232),
                panel_hi: Color32::from_rgb(12, 26, 44),
                line: Color32::from_rgb(0, 120, 140),
                text: Color32::from_rgb(208, 250, 255),
                dim: Color32::from_rgb(90, 150, 170),
                accent: Color32::from_rgb(0, 240, 255),
                ok: Color32::from_rgb(80, 255, 170),
                warn: Color32::from_rgb(255, 214, 0),
                bad: Color32::from_rgb(255, 70, 110),
                radius: 2,
            },
        }
    }

    fn state_color(&self, s: AnalysisState) -> Color32 {
        match s {
            AnalysisState::NotAnalyzed => self.dim,
            AnalysisState::Analyzing => self.accent,
            AnalysisState::Completed => self.ok,
            AnalysisState::LyricsMissing => self.warn,
            AnalysisState::Failed => self.bad,
        }
    }
}

pub struct Gui {
    ctx: egui::Context,
    /// タイトルバーに出すアプリのアイコン
    app_icon: Option<egui::TextureHandle>,
    /// ウィンドウからの入力 (テストの画面書き出しでは None)
    state: Option<egui_winit::State>,
    applied_theme: Option<UiTheme>,
    search: String,
    focus_search: bool,
    sort: SortKey,
    sort_desc: bool,
    state_filter: StateFilter,
    show_queue: bool,
    selected: Option<PathBuf>,
    confirm: Option<Confirm>,
    llm_edit: [String; 3],
    llm_loaded: bool,
    /// Library に今表示している曲順 (前後の曲・連続再生の順番に使う)
    visible: Vec<PathBuf>,
    art: ArtCache,
    /// Stage でナビゲーションとミニプレイヤーが見えている度合い (0..1)
    stage_chrome: f32,
    last_pointer: Option<egui::Pos2>,
    /// 最後にマウスが動いた時刻 (egui の時計、秒)
    last_move: f64,
    /// 画面の書き出しで Stage の操作 UI を出す / 消すを固定する
    stage_chrome_override: Option<bool>,
    score: score_view::ScoreState,
    /// 歌詞の手入力ダイアログ (曲, 曲名, 本文)
    lyrics_editor: Option<(PathBuf, String, String)>,
    /// 動画の書き出しダイアログ (曲, 曲名, 設定)
    export_dialog: Option<(PathBuf, String, crate::config::ExportConfig)>,
    /// アルバム表示で開いているアルバム
    open_album: Option<(String, PathBuf)>,
    /// 今の画面と、それに切り替えた時刻 (画面遷移のフェード用)
    view_since: (ViewMode, f64),
    fade: bool,
}

const BOLD: &str = "bold";

impl Gui {
    pub fn new(window: &Window, fonts: (Option<FontBytes>, Option<FontBytes>)) -> Self {
        let ctx = egui::Context::default();
        let state = egui_winit::State::new(ctx.clone(), egui::ViewportId::ROOT, window, Some(window.scale_factor() as f32), None, None);
        Self::with_state(ctx, Some(state), fonts)
    }

    /// ウィンドウなしで作る (画面のプレビュー書き出し用)。
    #[cfg(test)]
    pub fn headless(fonts: (Option<FontBytes>, Option<FontBytes>)) -> Self {
        let mut g = Self::with_state(egui::Context::default(), None, fonts);
        g.fade = false;
        g
    }

    fn with_state(ctx: egui::Context, state: Option<egui_winit::State>, fonts: (Option<FontBytes>, Option<FontBytes>)) -> Self {
        install_fonts(&ctx, fonts);
        // 拡大率は設定 (文字の大きさ) で決めるので、egui 標準の Ctrl +/- による拡大は使わない
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        Self {
            ctx,
            app_icon: None,
            state,
            applied_theme: None,
            search: String::new(),
            focus_search: false,
            sort: SortKey::Title,
            sort_desc: false,
            state_filter: StateFilter::All,
            show_queue: false,
            selected: None,
            confirm: None,
            llm_edit: Default::default(),
            llm_loaded: false,
            visible: Vec::new(),
            art: ArtCache::new(),
            stage_chrome: 0.0,
            last_pointer: None,
            last_move: 0.0,
            stage_chrome_override: None,
            score: Default::default(),
            lyrics_editor: None,
            export_dialog: None,
            open_album: None,
            view_since: (ViewMode::Home, f64::NEG_INFINITY),
            fade: true,
        }
    }

    /// ウィンドウのイベントを渡す。egui が使った (アプリ側で処理しない) なら true。
    pub fn on_window_event(&mut self, window: &Window, event: &winit::event::WindowEvent) -> bool {
        self.state.as_mut().is_some_and(|s| s.on_window_event(window, event).consumed)
    }

    /// 文字入力欄にフォーカスがあるか (アプリのショートカットを止めるため)。
    /// 操作画面の拡大率 (egui の論理ピクセル 1 つが、OS の論理ピクセルいくつになるか)
    pub fn zoom(&self) -> f32 {
        self.ctx.zoom_factor()
    }

    /// 文字入力欄にフォーカスがあるか。ボタンなどがフォーカスを持っているだけならショートカットを効かせる
    pub fn wants_keyboard(&self) -> bool {
        self.ctx.text_edit_focused()
    }

    pub fn focus_search(&mut self) {
        self.focus_search = true;
    }

    /// Library に表示中の曲順。表示したことが無ければ空。
    pub fn visible_order(&self) -> &[PathBuf] {
        &self.visible
    }

    pub fn run(&mut self, window: &Window, input: &GuiInput) -> GuiOutput {
        // 文字の大きさ (大中小 × ウィンドウの大きさ) を反映する
        let logical = window.inner_size().to_logical::<f32>(window.scale_factor());
        let zoom = input.general.ui_zoom((logical.width, logical.height));
        if (self.ctx.zoom_factor() - zoom).abs() > 0.005 {
            self.ctx.set_zoom_factor(zoom);
        }
        let raw = match &mut self.state {
            Some(s) => s.take_egui_input(window),
            None => egui::RawInput::default(),
        };
        let (out, platform) = self.run_raw(raw, input);
        if let Some(s) = &mut self.state {
            s.handle_platform_output(window, platform);
        }
        out
    }

    /// 入力を受け取って 1 フレーム分の画面を作る。
    pub fn run_raw(&mut self, raw: egui::RawInput, input: &GuiInput) -> (GuiOutput, egui::PlatformOutput) {
        if self.applied_theme != Some(input.ui_theme) {
            apply_style(&self.ctx, input.ui_theme);
            self.applied_theme = Some(input.ui_theme);
        }
        if !self.llm_loaded {
            self.llm_edit = [input.llm_endpoint.to_string(), input.llm_model.to_string(), String::new()];
            self.llm_loaded = true;
        }
        let mut actions = Vec::new();
        let mut visual_rect = None;
        let ctx = self.ctx.clone();
        self.art.begin_frame(&ctx);
        let full = ctx.run_ui(raw, |ui| {
            self.build(ui, input, &mut actions, &mut visual_rect);
        });
        let ppp = full.pixels_per_point;
        let primitives = self.ctx.tessellate(full.shapes, ppp);
        let visual_rect = visual_rect.map(|r: egui::Rect| [r.min.x * ppp, r.min.y * ppp, r.width() * ppp, r.height() * ppp]);
        let out = GuiOutput {
            actions,
            visual_rect,
            frame: GuiFrame { primitives, textures: full.textures_delta, pixels_per_point: ppp },
            stage_chrome: if input.view == ViewMode::Stage { self.stage_chrome } else { 0.0 },
        };
        (out, full.platform_output)
    }

    fn build(&mut self, ui: &mut egui::Ui, input: &GuiInput, out: &mut Vec<UiAction>, visual_rect: &mut Option<egui::Rect>) {
        let pal = Pal::of(input.ui_theme);
        if input.view == ViewMode::Stage {
            // Stage でも同じナビゲーションとミニプレイヤーを重ねる。操作がなければフェードアウトする
            let desktop = input.stage.display == "desktop";
            if self.stage_chrome(ui, input) {
                if desktop {
                    desktop_bar(ui, input, &pal, self.stage_chrome, out);
                } else {
                    if input.chrome.title_bar() {
                        let icon = self.app_icon(ui.ctx());
                        title_bar(ui, input, &pal, icon, out);
                    }
                    nav_panel(ui, input, &pal, out);
                    mini_player(ui, input, &pal, &mut self.art, out);
                    stage_quick_panel(ui, input, &pal, self.stage_chrome, out);
                }
            }
            // Desktop モードは枠のない小窓なので、映像をドラッグしてウィンドウを動かす
            if desktop {
                let (pressed, over_ui) = ui.ctx().input(|i| (i.pointer.primary_pressed(), i.pointer.latest_pos()));
                if pressed && over_ui.is_some_and(|p| ui.ctx().layer_id_at(p).is_none_or(|l| l.order == egui::Order::Background)) {
                    out.push(UiAction::DragWindow);
                }
            }
            if let Some(msg) = input.toast {
                toast(ui, &pal, msg);
            }
            fps_badge(ui, input.fps);
            resize_edges(ui, input.chrome, out);
            return;
        }
        if input.chrome.title_bar() {
            let icon = self.app_icon(ui.ctx());
            title_bar(ui, input, &pal, icon, out);
        }
        nav_panel(ui, input, &pal, out);
        mini_player(ui, input, &pal, &mut self.art, out);
        // 画面を切り替えたら中身を短くフェードインする (要件定義書 8.10)
        let now = ui.ctx().input(|i| i.time);
        if self.view_since.0 != input.view {
            self.view_since = (input.view, now);
        }
        let k = ((now - self.view_since.1) / 0.18).clamp(0.0, 1.0) as f32;
        if k < 1.0 && self.fade {
            ui.multiply_opacity(k * (2.0 - k));
            ui.ctx().request_repaint();
        }
        match input.view {
            ViewMode::Home => *visual_rect = Some(self.home(ui, input, &pal, out)),
            ViewMode::Library => self.library(ui, input, &pal, out),
            ViewMode::Settings => self.settings(ui, input, &pal, out),
            ViewMode::Score => score_view::score_page(ui, &mut self.score, input.score_view.as_ref(), &pal, out),
            ViewMode::Stage => {}
        }
        self.confirm_dialog(ui, &pal, out);
        self.lyrics_dialog(ui, &pal, out);
        self.export_dialog(ui, &pal, out);
        if let Some(e) = &input.export {
            export_view::progress_card(ui, &pal, e, out);
        }
        if let Some(msg) = input.toast {
            toast(ui, &pal, msg);
        }
        fps_badge(ui, input.fps);
        resize_edges(ui, input.chrome, out);
    }

    /// タイトルバー用のアイコン (初回だけ PNG を読んで GPU に送る)
    fn app_icon(&mut self, ctx: &egui::Context) -> Option<egui::TextureId> {
        if self.app_icon.is_none() {
            let img = image::load_from_memory(APP_ICON_PNG).ok()?.into_rgba8();
            let (w, h) = img.dimensions();
            let ci = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
            self.app_icon = Some(ctx.load_texture("app-icon", ci, egui::TextureOptions::LINEAR));
        }
        self.app_icon.as_ref().map(|t| t.id())
    }

    /// Stage の操作 UI の表示度合いを更新し、描くなら true。
    /// マウスを動かしてから 3 秒、または左端・下端にカーソルがある間、または停止中に表示する。
    fn stage_chrome(&mut self, ui: &mut egui::Ui, input: &GuiInput) -> bool {
        let (pos, now) = ui.ctx().input(|i| (i.pointer.latest_pos(), i.time));
        if pos != self.last_pointer {
            self.last_pointer = pos;
            self.last_move = now;
        }
        let screen = ui.max_rect();
        let near_edge = pos.is_some_and(|p| {
            p.x < 90.0 || p.y > screen.max.y - 100.0 || (p.x > screen.max.x - 420.0 && p.y < 80.0) || (input.chrome.title_bar() && p.y < TITLE_H)
        });
        let playing = input.now.as_ref().is_some_and(|n| n.playing);
        // Immersive は UI を最小にするため、画面の端にカーソルを寄せたときだけ出す
        let moved = input.stage.display != "immersive" && now - self.last_move < 3.0;
        let menu_open = egui::Popup::is_any_open(ui.ctx());
        let want = self.stage_chrome_override.unwrap_or(near_edge || moved || menu_open || !playing);
        self.stage_chrome = match self.stage_chrome_override {
            Some(_) => f32::from(want),
            None => ui.ctx().animate_bool_with_time(egui::Id::unique("stage-chrome"), want, if want { 0.15 } else { 0.6 }),
        };
        if self.stage_chrome < 0.01 {
            // 映像だけを見ているときはカーソルも隠す
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            return false;
        }
        ui.multiply_opacity(self.stage_chrome);
        true
    }

    #[cfg(test)]
    pub fn set_open_album(&mut self, key: Option<(String, PathBuf)>) {
        self.open_album = key;
    }

    #[cfg(test)]
    pub fn set_stage_chrome_override(&mut self, on: Option<bool>) {
        self.stage_chrome_override = on;
    }

    // ───────────────────────── Home ─────────────────────────

    fn home(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, out: &mut Vec<UiAction>) -> egui::Rect {
        let resp = egui::CentralPanel::no_frame().show(ui, |ui| {
            let full = ui.max_rect();
            // 右側: 最近再生した曲
            let side_w = 300.0f32.min(full.width() * 0.32);
            let side = egui::Rect::from_min_size(egui::pos2(full.max.x - side_w - 20.0, full.min.y + 20.0), Vec2::new(side_w, full.height() - 40.0));
            if full.width() > 820.0 {
                ui.scope_builder(egui::UiBuilder::new().max_rect(side), |ui| {
                    card_frame(pal).show(ui, |ui| {
                        ui.set_width(side_w - 32.0);
                        ui.label(RichText::new(tr("最近再生した曲")).color(pal.dim).size(13.0));
                        ui.add_space(6.0);
                        if input.recent.is_empty() {
                            ui.label(RichText::new(tr("まだありません")).color(pal.dim));
                        }
                        for p in input.recent.iter().take(8) {
                            let t = input.tracks.iter().find(|t| &t.path == p);
                            let (title, artist) = t.map(|t| (t.title.as_str(), t.artist.as_str())).unwrap_or((file_label(p), ""));
                            let r = track_row_compact(ui, pal, title, artist);
                            if r.clicked() {
                                out.push(UiAction::PlayTrack(p.clone()));
                            }
                        }
                        ui.add_space(8.0);
                        if ui.button(tr("ライブラリを開く  →")).clicked() {
                            out.push(UiAction::SwitchView(ViewMode::Library));
                        }
                    });
                });
            }

            // 左下: 再生中の曲
            let info = egui::Rect::from_min_max(egui::pos2(full.min.x + 28.0, full.max.y - 170.0), egui::pos2(side.min.x - 20.0, full.max.y - 20.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(info).layout(Layout::bottom_up(Align::Min)), |ui| {
                if let Some(now) = &input.now {
                    let m = &now.score.music;
                    let sec = now.score.section_at(now.t).map(|s| score_view::section_name(s.kind)).unwrap_or_default();
                    let scene = input.scene.map(|sc| format!("  ·  {}", tr(sc.label_ja()))).unwrap_or_default();
                    ui.label(
                        RichText::new(format!(
                            "{}  ·  {:.0} BPM  ·  {}{}{scene}",
                            m.key.name(),
                            m.bpm,
                            input.mode.label(),
                            if sec.is_empty() { String::new() } else { format!("  ·  {sec}") }
                        ))
                        .color(pal.dim)
                        .size(13.0),
                    );
                    if !now.album.is_empty() {
                        ui.label(RichText::new(now.album).color(pal.dim).size(14.0));
                    }
                    ui.label(RichText::new(now.artist).color(pal.text).size(18.0));
                    ui.label(RichText::new(now.title).family(bold()).color(pal.text).size(34.0));
                } else if let Some((p, msg)) = input.loading {
                    ui.label(RichText::new(msg).color(pal.dim));
                    ui.label(RichText::new(file_label(p)).family(bold()).color(pal.text).size(26.0));
                    ui.label(RichText::new(tr("読み込み中")).color(pal.accent));
                } else {
                    ui.horizontal(|ui| {
                        if ui.add(accent_button(pal, tr("フォルダを追加"))).clicked() {
                            out.push(UiAction::PickFolder);
                        }
                        if ui.button(tr("ファイルを開く")).clicked() {
                            out.push(UiAction::OpenFile);
                        }
                    });
                    ui.label(RichText::new(tr("音楽ファイルやフォルダをウィンドウにドロップしても追加できます")).color(pal.dim));
                    ui.label(RichText::new("See what you feel.").family(bold()).color(pal.text).size(34.0));
                }
            });
            full
        });
        resp.inner
    }


    fn lyrics_dialog(&mut self, ui: &mut egui::Ui, pal: &Pal, out: &mut Vec<UiAction>) {
        let Some((path, title, text)) = &mut self.lyrics_editor else { return };
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::unique("lyrics-editor")).show(ui.ctx(), |ui| {
            ui.set_width(560.0);
            ui.label(RichText::new(trf!("歌詞: {}", title)).family(bold()).size(17.0).color(pal.text));
            ui.label(
                RichText::new(tr("[mm:ss.xx] の時刻を付けると再生に合わせて表示します (LRC 形式)。時刻が無ければ曲全体の雰囲気の解析にだけ使います。"))
                    .color(pal.dim)
                    .size(12.5),
            );
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(text).desired_width(f32::INFINITY).desired_rows(16).hint_text(tr("[00:12.50] 最初の行\n[00:18.20] 次の行")));
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add(accent_button(pal, tr("保存して解析し直す"))).clicked() {
                    out.push(UiAction::SaveLyrics(path.clone(), text.clone()));
                    close = true;
                }
                if ui.button(tr("キャンセル")).clicked() {
                    close = true;
                }
            });
        });
        if close || modal.should_close() {
            self.lyrics_editor = None;
        }
    }

    fn confirm_dialog(&mut self, ui: &mut egui::Ui, pal: &Pal, out: &mut Vec<UiAction>) {
        let Some(c) = &self.confirm else { return };
        let (msg, action) = match c {
            Confirm::RemoveTrack(p, title) => (trf!("「{}」をライブラリから外しますか？\nファイルは削除されません。", title), UiAction::RemoveTrack(p.clone())),
            Confirm::RemoveFolder(p) => (
                trf!("フォルダの登録を外しますか？\n{}\nこのフォルダの曲はライブラリから外れます。ファイルは削除されません。", p.display()),
                UiAction::RemoveFolder(p.clone()),
            ),
        };
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::unique("confirm")).show(ui.ctx(), |ui| {
            ui.set_max_width(420.0);
            ui.label(RichText::new(msg).color(pal.text));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.add(accent_button(pal, tr("外す"))).clicked() {
                    out.push(action);
                    close = true;
                }
                if ui.button(tr("キャンセル")).clicked() {
                    close = true;
                }
            });
        });
        if close || modal.should_close() {
            self.confirm = None;
        }
    }
}

// ───────────────────────── 共通部品 ─────────────────────────



