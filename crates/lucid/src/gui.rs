//! 操作画面 (Home / Library / Settings / Mini Player)。egui で描き、映像の上に重ねる。
//!
//! 要件定義書の不変条件 4: 操作画面は「使いやすさ」を優先し、Visual Stage (`ui.rs`) とは明確に分ける。
//! この画面は状態を持たない描画関数の集まりで、操作はすべて `UiAction` としてアプリに返す。

use crate::ui::{LibLayout, SceneParam};
use lucid_core::semantics::SceneId;
use crate::i18n::tr;
use crate::art::ArtCache;
#[path = "gui_score.rs"]
mod score_view;
#[path = "gui_export.rs"]
mod export_view;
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

    // ───────────────────────── Library ─────────────────────────

    fn library(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, out: &mut Vec<UiAction>) {
        if self.show_queue {
            egui::Panel::right("queue")
                .exact_size(300.0)
                .frame(egui::Frame::NONE.fill(pal.panel).inner_margin(Margin::same(16)).stroke(Stroke::new(1.0, pal.line)))
                .show(ui, |ui| queue_panel(ui, input, pal, out));
        }
        egui::CentralPanel::no_frame()
            .frame(egui::Frame::NONE.fill(pal.panel).inner_margin(Margin { left: 24, right: 24, top: 20, bottom: 8 }))
            .show(ui, |ui| {
                // 見出しと操作
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("ライブラリ")).family(bold()).size(24.0).color(pal.text));
                    ui.label(RichText::new(trf!("{} 曲", input.tracks.len())).color(pal.dim));
                    if input.scanning {
                        ui.spinner();
                        ui.label(RichText::new(tr("フォルダを読み込み中")).color(pal.dim));
                    } else if let Some((done, total)) = input.batch_progress {
                        ui.spinner();
                        ui.label(RichText::new(trf!("裏で解析中 {}/{}", done, total)).color(pal.dim))
                            .on_hover_text(tr("未解析の曲を順に解析しています"));
                        if ui.small_button(tr("止める")).on_hover_text(tr("裏での解析をやめる (設定 › ライブラリで再開できます)")).clicked() {
                            out.push(UiAction::ToggleBackgroundAnalysis);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let q = if input.queue.is_empty() { tr("キュー").to_string() } else { trf!("キュー ({})", input.queue.len()) };
                        if ui.selectable_label(self.show_queue, q).clicked() {
                            self.show_queue = !self.show_queue;
                        }
                        if ui.button(tr("再読み込み")).on_hover_text(tr("登録フォルダを読み直す")).clicked() {
                            out.push(UiAction::RescanLibrary);
                        }
                        if ui.button(tr("+ ファイル")).clicked() {
                            out.push(UiAction::AddFiles);
                        }
                        if ui.add(accent_button(pal, tr("+ フォルダ"))).clicked() {
                            out.push(UiAction::PickFolder);
                        }
                    });
                });
                if let Some(e) = input.scan_error {
                    ui.label(RichText::new(e).color(pal.bad));
                }
                ui.add_space(8.0);

                // 検索・並べ替え・絞り込み
                ui.horizontal(|ui| {
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text(tr("曲名・アーティスト・アルバムで検索  (Ctrl+F)"))
                            .desired_width(300.0),
                    );
                    if std::mem::take(&mut self.focus_search) {
                        search.request_focus();
                    }
                    if !self.search.is_empty() && ui.small_button("×").clicked() {
                        self.search.clear();
                    }
                    ui.add_space(12.0);
                    egui::ComboBox::from_id_salt("sort").selected_text(trf!("並べ替え: {}", self.sort.label())).show_ui(ui, |ui| {
                        for k in SortKey::ALL {
                            ui.selectable_value(&mut self.sort, k, k.label());
                        }
                    });
                    if ui.button(if self.sort_desc { "↓" } else { "↑" }).on_hover_text(tr("昇順 / 降順")).clicked() {
                        self.sort_desc = !self.sort_desc;
                    }
                    ui.add_space(12.0);
                    ui.selectable_value(&mut self.state_filter, StateFilter::All, tr("すべて"));
                    ui.selectable_value(&mut self.state_filter, StateFilter::NotAnalyzed, tr("未解析"));
                    ui.selectable_value(&mut self.state_filter, StateFilter::Failed, tr("解析失敗"));
                    if ui.selectable_label(input.filter_lyrics, tr("歌詞ありのみ")).clicked() {
                        out.push(UiAction::ToggleFilterLyrics);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // 右から並ぶので逆順に置く
                        for (l, label) in [(LibLayout::Albums, tr("アルバム")), (LibLayout::Grid, tr("グリッド")), (LibLayout::List, tr("リスト"))] {
                            if ui.selectable_label(input.layout == l, label).clicked() {
                                if input.layout != l {
                                    out.push(UiAction::SetLibraryLayout(l));
                                }
                                if l == LibLayout::Albums {
                                    self.open_album = None;
                                }
                            }
                        }
                    });
                });
                ui.add_space(10.0);

                let rows = self.filtered(input);
                self.visible = rows.iter().map(|&i| input.tracks[i].path.clone()).collect();
                if input.tracks.is_empty() {
                    empty_library(ui, pal, out);
                } else if rows.is_empty() {
                    ui.add_space(40.0);
                    ui.vertical_centered(|ui| ui.label(RichText::new(tr("条件に合う曲がありません")).color(pal.dim)));
                } else if input.layout == LibLayout::Albums {
                    self.albums_view(ui, input, pal, &rows, out);
                } else if input.layout == LibLayout::Grid {
                    self.grid_view(ui, input, pal, &rows, out);
                } else {
                    self.list_view(ui, input, pal, &rows, out);
                }
            });
    }

    fn filtered(&self, input: &GuiInput) -> Vec<usize> {
        let mut rows: Vec<usize> = input
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.matches_query(&self.search))
            .filter(|(_, t)| !input.filter_lyrics || t.lyrics.has_lyrics())
            .filter(|(_, t)| match self.state_filter {
                StateFilter::All => true,
                StateFilter::NotAnalyzed => t.analysis == AnalysisState::NotAnalyzed,
                StateFilter::Failed => t.analysis == AnalysisState::Failed,
            })
            .map(|(i, _)| i)
            .collect();
        let ts = input.tracks;
        let lc = |s: &str| s.to_lowercase();
        match self.sort {
            SortKey::Title => rows.sort_by_cached_key(|&i| lc(&ts[i].title)),
            SortKey::Artist => rows.sort_by_cached_key(|&i| (lc(&ts[i].artist), lc(&ts[i].album), lc(&ts[i].title))),
            SortKey::Album => rows.sort_by_cached_key(|&i| (lc(&ts[i].album), lc(&ts[i].title))),
            SortKey::Duration => rows.sort_by(|&a, &b| ts[a].duration.unwrap_or(0.0).total_cmp(&ts[b].duration.unwrap_or(0.0))),
            // 新しい順を既定にする
            SortKey::Added => rows.sort_by_key(|&i| std::cmp::Reverse(ts[i].added_at)),
            SortKey::LastPlayed => rows.sort_by_key(|&i| std::cmp::Reverse(ts[i].last_played.unwrap_or(0))),
        }
        if self.sort_desc {
            rows.reverse();
        }
        rows
    }

    fn effective_state(&self, input: &GuiInput, t: &LibraryTrack) -> AnalysisState {
        match (input.loading, input.batch_current) {
            (Some((p, _)), _) if p == t.path => AnalysisState::Analyzing,
            (_, Some(p)) if p == t.path => AnalysisState::Analyzing,
            _ => t.analysis,
        }
    }

    fn list_view(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, rows: &[usize], out: &mut Vec<UiAction>) {
        const ROW_H: f32 = 40.0;
        let w = ui.available_width();
        let cols = ListCols::for_width(w);
        // 見出し
        let (head, _) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::hover());
        let p = ui.painter();
        let f = FontId::proportional(12.0);
        p.text(egui::pos2(head.min.x + cols.title, head.center().y), Align2::LEFT_CENTER, tr("曲名"), f.clone(), pal.dim);
        p.text(egui::pos2(head.min.x + cols.artist, head.center().y), Align2::LEFT_CENTER, tr("アーティスト"), f.clone(), pal.dim);
        if cols.album > 0.0 {
            p.text(egui::pos2(head.min.x + cols.album, head.center().y), Align2::LEFT_CENTER, tr("アルバム"), f.clone(), pal.dim);
        }
        p.text(egui::pos2(head.min.x + cols.time, head.center().y), Align2::RIGHT_CENTER, tr("時間"), f.clone(), pal.dim);
        p.text(egui::pos2(head.min.x + cols.format, head.center().y), Align2::LEFT_CENTER, tr("形式"), f.clone(), pal.dim);
        p.text(egui::pos2(head.min.x + cols.state, head.center().y), Align2::LEFT_CENTER, tr("解析"), f, pal.dim);
        ui.painter().hline(head.x_range(), head.max.y, Stroke::new(1.0, pal.line));

        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW_H, rows.len(), |ui, range| {
            for &i in &rows[range] {
                let t = &input.tracks[i];
                let playing = input.now.as_ref().is_some_and(|n| n.path == t.path);
                let selected = self.selected.as_ref() == Some(&t.path);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
                let p = ui.painter_at(rect);
                if selected || resp.hovered() {
                    p.rect_filled(rect.shrink(1.0), CornerRadius::same(pal.radius.min(6)), pal.panel_hi);
                }
                let y = rect.center().y;
                art_or_placeholder(&p, &mut self.art, egui::Rect::from_center_size(egui::pos2(rect.min.x + 18.0, y), Vec2::splat(28.0)), t, pal);
                let tc = if playing { pal.accent } else { pal.text };
                let font = FontId::proportional(14.0);
                clip_text(&p, egui::pos2(rect.min.x + cols.title, y), &t.title, font.clone(), tc, cols.artist - cols.title - 12.0);
                let artist_w = if cols.album > 0.0 { cols.album - cols.artist } else { cols.time - 60.0 - cols.artist } - 12.0;
                clip_text(&p, egui::pos2(rect.min.x + cols.artist, y), &t.artist, font.clone(), pal.dim, artist_w);
                if cols.album > 0.0 {
                    clip_text(&p, egui::pos2(rect.min.x + cols.album, y), &t.album, font.clone(), pal.dim, cols.time - 60.0 - cols.album);
                }
                p.text(egui::pos2(rect.min.x + cols.time, y), Align2::RIGHT_CENTER, t.duration.map(mmss).unwrap_or_default(), font.clone(), pal.dim);
                p.text(egui::pos2(rect.min.x + cols.format, y), Align2::LEFT_CENTER, &t.format, FontId::proportional(12.0), pal.dim);
                let st = self.effective_state(input, t);
                state_badge(&p, egui::pos2(rect.min.x + cols.state, y), st, pal);

                self.track_interactions(&resp, t, out);
            }
        });
    }

    fn grid_view(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, rows: &[usize], out: &mut Vec<UiAction>) {
        const CARD_W: f32 = 168.0;
        const CARD_H: f32 = 228.0;
        const GAP: f32 = 16.0;
        let w = ui.available_width();
        let per_row = (((w + GAP) / (CARD_W + GAP)).floor() as usize).max(1);
        let n_rows = rows.len().div_ceil(per_row);
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, CARD_H + GAP, n_rows, |ui, range| {
            for r in range {
                let (line, _) = ui.allocate_exact_size(Vec2::new(w, CARD_H + GAP), Sense::hover());
                for c in 0..per_row {
                    let Some(&i) = rows.get(r * per_row + c) else { break };
                    let t = &input.tracks[i];
                    let rect = egui::Rect::from_min_size(egui::pos2(line.min.x + c as f32 * (CARD_W + GAP), line.min.y), Vec2::new(CARD_W, CARD_H));
                    let resp = ui.interact(rect, ui.scope_id().with(("card", i)), Sense::click());
                    let p = ui.painter_at(rect);
                    let selected = self.selected.as_ref() == Some(&t.path);
                    if selected || resp.hovered() {
                        p.rect_filled(rect, CornerRadius::same(pal.radius), pal.panel_hi);
                    }
                    let art = egui::Rect::from_min_size(rect.min + Vec2::new(8.0, 8.0), Vec2::splat(CARD_W - 16.0));
                    art_or_placeholder(&p, &mut self.art, art, t, pal);
                    let playing = input.now.as_ref().is_some_and(|n| n.path == t.path);
                    clip_text(&p, egui::pos2(art.min.x, art.max.y + 16.0), &t.title, FontId::proportional(14.0), if playing { pal.accent } else { pal.text }, art.width());
                    clip_text(&p, egui::pos2(art.min.x, art.max.y + 36.0), &t.artist, FontId::proportional(12.5), pal.dim, art.width());
                    state_badge(&p, egui::pos2(art.min.x, art.max.y + 56.0), self.effective_state(input, t), pal);
                    self.track_interactions(&resp, t, out);
                }
            }
        });
    }

    /// アルバムごとのカード。クリックで開くと収録曲の一覧になる。
    fn albums_view(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, rows: &[usize], out: &mut Vec<UiAction>) {
        let albums = group_albums(input.tracks, rows, self.sort_desc);
        if let Some(key) = self.open_album.clone() {
            match albums.iter().find(|a| a.key == key) {
                Some(a) => return self.album_detail(ui, input, pal, a, out),
                // 絞り込みで消えたら一覧に戻る
                None => self.open_album = None,
            }
        }
        // 再生の前後の曲は、アルバム順・収録順に並べる
        self.visible = albums.iter().flat_map(|a| a.tracks.iter().map(|&i| input.tracks[i].path.clone())).collect();

        const CARD_W: f32 = 168.0;
        const CARD_H: f32 = 232.0;
        const GAP: f32 = 16.0;
        let w = ui.available_width();
        let per_row = (((w + GAP) / (CARD_W + GAP)).floor() as usize).max(1);
        let n_rows = albums.len().div_ceil(per_row);
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, CARD_H + GAP, n_rows, |ui, range| {
            for r in range {
                let (line, _) = ui.allocate_exact_size(Vec2::new(w, CARD_H + GAP), Sense::hover());
                for c in 0..per_row {
                    let Some(a) = albums.get(r * per_row + c) else { break };
                    let first = &input.tracks[a.tracks[0]];
                    let rect = egui::Rect::from_min_size(egui::pos2(line.min.x + c as f32 * (CARD_W + GAP), line.min.y), Vec2::new(CARD_W, CARD_H));
                    let resp = ui.interact(rect, ui.scope_id().with(("album", r * per_row + c)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let p = ui.painter_at(rect);
                    if resp.hovered() {
                        p.rect_filled(rect, CornerRadius::same(pal.radius), pal.panel_hi);
                    }
                    let art = egui::Rect::from_min_size(rect.min + Vec2::new(8.0, 8.0), Vec2::splat(CARD_W - 16.0));
                    art_or_placeholder(&p, &mut self.art, art, first, pal);
                    let playing = input.now.as_ref().is_some_and(|n| a.tracks.iter().any(|&i| input.tracks[i].path == n.path));
                    clip_text(&p, egui::pos2(art.min.x, art.max.y + 16.0), &a.title, FontId::proportional(14.0), if playing { pal.accent } else { pal.text }, art.width());
                    clip_text(&p, egui::pos2(art.min.x, art.max.y + 36.0), &a.artist, FontId::proportional(12.5), pal.dim, art.width());
                    p.text(egui::pos2(art.min.x, art.max.y + 56.0), Align2::LEFT_CENTER, trf!("{} 曲", a.tracks.len()), FontId::proportional(12.0), pal.dim);
                    if resp.clicked() {
                        self.open_album = Some(a.key.clone());
                    }
                    if resp.double_clicked() {
                        self.visible = a.tracks.iter().map(|&i| input.tracks[i].path.clone()).collect();
                        out.push(UiAction::PlayInContext(first.path.clone()));
                    }
                    resp.context_menu(|ui| {
                        if ui.button(tr("アルバムを再生")).clicked() {
                            self.visible = a.tracks.iter().map(|&i| input.tracks[i].path.clone()).collect();
                            out.push(UiAction::PlayInContext(first.path.clone()));
                            ui.close();
                        }
                        if ui.button(tr("キューに追加")).clicked() {
                            out.extend(a.tracks.iter().map(|&i| UiAction::QueueAdd(input.tracks[i].path.clone())));
                            ui.close();
                        }
                    });
                }
            }
        });
    }

    fn album_detail(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, a: &Album, out: &mut Vec<UiAction>) {
        self.visible = a.tracks.iter().map(|&i| input.tracks[i].path.clone()).collect();
        let first = &input.tracks[a.tracks[0]];
        if ui.button(tr("← アルバム一覧")).clicked() {
            self.open_album = None;
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let (art, _) = ui.allocate_exact_size(Vec2::splat(140.0), Sense::hover());
            art_or_placeholder(ui.painter(), &mut self.art, art, first, pal);
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(&a.title).family(bold()).size(26.0).color(pal.text));
                ui.label(RichText::new(&a.artist).size(15.0).color(pal.dim));
                let total: f64 = a.tracks.iter().filter_map(|&i| input.tracks[i].duration).sum();
                ui.label(RichText::new(format!("{}  ·  {}", trf!("{} 曲", a.tracks.len()), mmss(total))).color(pal.dim));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.add(accent_button(pal, tr("▶ 再生"))).clicked() {
                        out.push(UiAction::PlayInContext(first.path.clone()));
                    }
                    if ui.button(tr("キューに追加")).clicked() {
                        out.extend(a.tracks.iter().map(|&i| UiAction::QueueAdd(input.tracks[i].path.clone())));
                    }
                });
            });
        });
        ui.add_space(10.0);
        self.list_view(ui, input, pal, &a.tracks, out);
    }

    fn track_interactions(&mut self, resp: &egui::Response, t: &LibraryTrack, out: &mut Vec<UiAction>) {
        if resp.clicked() {
            self.selected = Some(t.path.clone());
        }
        if resp.double_clicked() {
            out.push(UiAction::PlayInContext(t.path.clone()));
        }
        resp.context_menu(|ui| {
            if ui.button(tr("再生")).clicked() {
                out.push(UiAction::PlayInContext(t.path.clone()));
                ui.close();
            }
            if ui.button(tr("次に再生")).clicked() {
                out.push(UiAction::QueuePlayNext(t.path.clone()));
                ui.close();
            }
            if ui.button(tr("キューに追加")).clicked() {
                out.push(UiAction::QueueAdd(t.path.clone()));
                ui.close();
            }
            if ui.button(tr("歌詞を入力・編集…")).clicked() {
                let existing = lucid_core::lyrics::lyric_candidates(&t.path).iter().find_map(|p| lucid_core::lyrics::read_text(p)).unwrap_or_default();
                self.lyrics_editor = Some((t.path.clone(), t.title.clone(), existing));
                ui.close();
            }
            if ui.button(tr("Visual Score を開く")).clicked() {
                out.push(UiAction::OpenScore(t.path.clone()));
                ui.close();
            }
            if ui.button(tr("動画を書き出す…")).clicked() {
                out.push(UiAction::OpenExport(t.path.clone()));
                ui.close();
            }
            ui.separator();
            if ui.button(tr("ライブラリから外す…")).clicked() {
                self.confirm = Some(Confirm::RemoveTrack(t.path.clone(), t.title.clone()));
                ui.close();
            }
        });
    }

    // ───────────────────────── Settings ─────────────────────────

    fn settings(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, out: &mut Vec<UiAction>) {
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

    fn settings_body(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, out: &mut Vec<UiAction>) {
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

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon/lucid-64.png");
/// 独自のタイトルバーの高さ
const TITLE_H: f32 = 32.0;

/// OS の枠の代わりに描くタイトルバー。空いた所をドラッグで移動、ダブルクリックで最大化、
/// 右クリックで Windows のウィンドウメニュー。右端に最小化・最大化・閉じる。
fn title_bar(ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, icon: Option<egui::TextureId>, out: &mut Vec<UiAction>) {
    let ch = input.chrome;
    egui::Panel::top("titlebar")
        .exact_size(TITLE_H)
        .resizable(false)
        .frame(egui::Frame::NONE.fill(pal.panel).stroke(Stroke::new(1.0, pal.line)))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            let bw = 46.0;
            let buttons = egui::Rect::from_min_max(egui::pos2(rect.max.x - bw * 3.0, rect.min.y), rect.max);
            let drag_rect = egui::Rect::from_min_max(rect.min, egui::pos2(buttons.min.x, rect.max.y));
            let drag = ui.interact(drag_rect, egui::Id::unique("titlebar-drag"), Sense::click_and_drag());
            if drag.drag_started_by(egui::PointerButton::Primary) {
                out.push(UiAction::DragWindow);
            }
            if drag.double_clicked() {
                out.push(UiAction::ToggleMaximize);
            }
            if drag.secondary_clicked()
                && let Some(p) = drag.interact_pointer_pos()
            {
                out.push(UiAction::WindowMenu([p.x, p.y]));
            }

            let p = ui.painter();
            let text_c = if ch.focused { pal.text } else { pal.dim };
            let cy = rect.center().y;
            let mut x = rect.min.x + 12.0;
            if let Some(tex) = icon {
                let r = egui::Rect::from_center_size(egui::pos2(x + 9.0, cy), Vec2::splat(18.0));
                let tint = if ch.focused { Color32::WHITE } else { Color32::from_white_alpha(170) };
                p.image(tex, r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
                x += 28.0;
            }
            let name = p.text(egui::pos2(x, cy), Align2::LEFT_CENTER, "Lucid", FontId::new(13.0, bold()), text_c);
            // 再生中の曲名を控えめに添える
            if let Some(n) = &input.now {
                let label = if n.artist.is_empty() { n.title.to_string() } else { format!("{} — {}", n.title, n.artist) };
                let max_w = (drag_rect.max.x - name.max.x - 40.0).max(0.0);
                let galley = p.layout(label, FontId::proportional(12.0), pal.dim, f32::INFINITY);
                if max_w > 60.0 {
                    let clip = egui::Rect::from_min_max(egui::pos2(name.max.x + 14.0, rect.min.y), egui::pos2(name.max.x + 14.0 + max_w, rect.max.y));
                    let fade = galley.size().x > max_w;
                    p.with_clip_rect(clip).galley(egui::pos2(clip.min.x, cy - galley.size().y / 2.0), galley, pal.dim);
                    if fade {
                        // はみ出す分は右端を背景色に溶かす
                        let fr = egui::Rect::from_min_max(egui::pos2(clip.max.x - 32.0, rect.min.y + 1.0), egui::pos2(clip.max.x, rect.max.y - 1.0));
                        let mut mesh = egui::Mesh::default();
                        let bg = pal.panel;
                        mesh.colored_vertex(fr.left_top(), bg.gamma_multiply(0.0));
                        mesh.colored_vertex(fr.right_top(), bg);
                        mesh.colored_vertex(fr.right_bottom(), bg);
                        mesh.colored_vertex(fr.left_bottom(), bg.gamma_multiply(0.0));
                        mesh.add_triangle(0, 1, 2);
                        mesh.add_triangle(0, 2, 3);
                        p.add(mesh);
                    }
                }
            }

            // 最小化・最大化 (元に戻す)・閉じる
            #[derive(Clone, Copy, PartialEq)]
            enum B {
                Min,
                Max,
                Close,
            }
            for (i, b) in [B::Min, B::Max, B::Close].into_iter().enumerate() {
                let r = egui::Rect::from_min_size(egui::pos2(buttons.min.x + bw * i as f32, rect.min.y), Vec2::new(bw, TITLE_H));
                let resp = ui.interact(r, egui::Id::unique(("titlebar-btn", i)), Sense::click());
                let hot = resp.hovered();
                let down = resp.is_pointer_button_down_on();
                if hot || down {
                    let fill = match b {
                        B::Close => Color32::from_rgb(196, 43, 28).gamma_multiply(if down { 0.8 } else { 1.0 }),
                        _ => pal.panel_hi.gamma_multiply(if down { 0.7 } else { 1.0 }),
                    };
                    p.rect_filled(r.shrink2(Vec2::new(0.0, 1.0)), 0.0, fill);
                }
                let c = if b == B::Close && hot { Color32::WHITE } else { text_c };
                let s = Stroke::new(1.1, c);
                let o = r.center();
                let h = 5.0;
                match b {
                    B::Min => {
                        p.line_segment([egui::pos2(o.x - h, o.y), egui::pos2(o.x + h, o.y)], s);
                    }
                    B::Max if ch.maximized => {
                        // 重なった 2 枚の四角 = 元に戻す
                        let back = egui::Rect::from_min_size(egui::pos2(o.x - h + 2.0, o.y - h), Vec2::splat(h * 2.0 - 2.0));
                        let front = egui::Rect::from_min_size(egui::pos2(o.x - h, o.y - h + 2.0), Vec2::splat(h * 2.0 - 2.0));
                        p.line_segment([egui::pos2(back.min.x, back.min.y), egui::pos2(back.max.x, back.min.y)], s);
                        p.line_segment([egui::pos2(back.max.x, back.min.y), egui::pos2(back.max.x, back.max.y)], s);
                        p.rect_stroke(front, CornerRadius::same(1), s, egui::StrokeKind::Middle);
                    }
                    B::Max => {
                        p.rect_stroke(egui::Rect::from_center_size(o, Vec2::splat(h * 2.0)), CornerRadius::same(1), s, egui::StrokeKind::Middle);
                    }
                    B::Close => {
                        p.line_segment([egui::pos2(o.x - h, o.y - h), egui::pos2(o.x + h, o.y + h)], s);
                        p.line_segment([egui::pos2(o.x + h, o.y - h), egui::pos2(o.x - h, o.y + h)], s);
                    }
                }
                let tip = match b {
                    B::Min => tr("最小化"),
                    B::Max if ch.maximized => tr("元に戻す"),
                    B::Max => tr("最大化する"),
                    B::Close => tr("閉じる"),
                };
                let resp = resp.on_hover_text(tip);
                if resp.clicked() {
                    out.push(match b {
                        B::Min => UiAction::MinimizeWindow,
                        B::Max => UiAction::ToggleMaximize,
                        B::Close => UiAction::CloseWindow,
                    });
                }
            }
        });
}

/// 枠のないウィンドウの端と角で、カーソルを変えてドラッグで大きさを変えられるようにする。
fn resize_edges(ui: &mut egui::Ui, chrome: WindowChrome, out: &mut Vec<UiAction>) {
    use winit::window::ResizeDirection as D;
    if !chrome.resizable() {
        return;
    }
    let ctx = ui.ctx().clone();
    let Some(p) = ctx.input(|i| i.pointer.latest_pos()) else { return };
    let screen = ctx.content_rect();
    // 端は細く、角は少し広めに取る (zoom で大きくなりすぎないよう OS の論理ピクセル基準)
    let z = ctx.zoom_factor().max(0.1);
    let (edge, corner) = (5.0 / z, 12.0 / z);
    let (l, r, t, b) = (p.x - screen.min.x, screen.max.x - p.x, p.y - screen.min.y, screen.max.y - p.y);
    let near = |d: f32, w: f32| (0.0..w).contains(&d);
    let dir = if near(t, edge) && near(l, corner) || near(l, edge) && near(t, corner) {
        Some((D::NorthWest, egui::CursorIcon::ResizeNorthWest))
    } else if near(t, edge) && near(r, corner) || near(r, edge) && near(t, corner) {
        Some((D::NorthEast, egui::CursorIcon::ResizeNorthEast))
    } else if near(b, edge) && near(l, corner) || near(l, edge) && near(b, corner) {
        Some((D::SouthWest, egui::CursorIcon::ResizeSouthWest))
    } else if near(b, edge) && near(r, corner) || near(r, edge) && near(b, corner) {
        Some((D::SouthEast, egui::CursorIcon::ResizeSouthEast))
    } else if near(t, edge) {
        Some((D::North, egui::CursorIcon::ResizeNorth))
    } else if near(b, edge) {
        Some((D::South, egui::CursorIcon::ResizeSouth))
    } else if near(l, edge) {
        Some((D::West, egui::CursorIcon::ResizeWest))
    } else if near(r, edge) {
        Some((D::East, egui::CursorIcon::ResizeEast))
    } else {
        None
    };
    let Some((d, cursor)) = dir else { return };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        out.push(UiAction::ResizeWindow(d));
    }
}

fn nav_panel(ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, out: &mut Vec<UiAction>) {
    let id = egui::Id::unique("nav_expanded");
    let hovered = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let k = ui.ctx().animate_bool_with_time(id.with("anim"), hovered, 0.16);
    let width = 64.0 + 120.0 * k;
    let resp = egui::Panel::left("nav")
        .exact_size(width)
        .resizable(false)
        .frame(egui::Frame::NONE.fill(pal.panel).inner_margin(Margin::symmetric(10, 18)).stroke(Stroke::new(1.0, pal.line)))
        .show(ui, |ui| {
            ui.label(RichText::new(if k > 0.5 { "LUCID" } else { "L" }).family(bold()).size(18.0).color(pal.accent));
            ui.add_space(22.0);
            let items = [
                (ViewMode::Home, "🏠", tr("ホーム")),
                (ViewMode::Library, "♫", tr("ライブラリ")),
                (ViewMode::Stage, "◉", tr("ステージ")),
                (ViewMode::Score, "📊", "Visual Score"),
                (ViewMode::Settings, "⚙", tr("設定")),
            ];
            for (v, icon, label) in items {
                let active = input.view == v;
                let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.0), Sense::click());
                let p = ui.painter();
                if active || r.hovered() {
                    p.rect_filled(rect, CornerRadius::same(pal.radius), if active { pal.panel_hi } else { pal.panel_hi.gamma_multiply(0.6) });
                }
                if active {
                    p.rect_filled(egui::Rect::from_min_size(rect.min + Vec2::new(0.0, 10.0), Vec2::new(3.0, 22.0)), CornerRadius::same(2), pal.accent);
                }
                let c = if active { pal.text } else { pal.dim };
                p.text(egui::pos2(rect.min.x + 22.0, rect.center().y), Align2::CENTER_CENTER, icon, FontId::proportional(18.0), c);
                if k > 0.3 {
                    p.text(egui::pos2(rect.min.x + 44.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), c.gamma_multiply(k));
                }
                if r.clicked() {
                    out.push(UiAction::SwitchView(v));
                }
                let r = if k < 0.3 { r.on_hover_text(label) } else { r };
                let _ = r;
            }
        });
    let over = resp.response.contains_pointer() || ui.ctx().pointer_hover_pos().is_some_and(|p| resp.response.rect.contains(p));
    ui.ctx().data_mut(|d| d.insert_temp(id, over));
}

fn stage_display_help(k: &str) -> &'static str {
    match k {
        "immersive" => tr("操作 UI と解析情報を隠し、画面の端にカーソルを寄せたときだけ出す"),
        "fullscreen" => tr("ステージを開くと全画面にする"),
        "desktop" => tr("小さな常時最前面のウィンドウにする。映像をドラッグで移動"),
        _ => tr("マウスを動かすと操作 UI を出す"),
    }
}

/// Stage 右上: 表示モード・映像・設定への入口 (要件定義書 8.6)。
fn stage_quick_panel(ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, alpha: f32, out: &mut Vec<UiAction>) {
    egui::Area::new(egui::Id::unique("stage-quick"))
        .anchor(egui::Align2::RIGHT_TOP, Vec2::new(-16.0, 16.0 + if input.chrome.title_bar() { TITLE_H } else { 0.0 }))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .show(ui.ctx(), |ui| {
            ui.multiply_opacity(alpha);
            egui::Frame::NONE
                .fill(pal.panel.gamma_multiply(0.92))
                .stroke(Stroke::new(1.0, pal.line))
                .corner_radius(CornerRadius::same(pal.radius))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.menu_button(trf!("映像: {}", input.mode.label()), |ui| {
                            if ui.checkbox(&mut input.visual_cfg.scene_layer.clone(), tr("情景")).clicked() {
                                out.push(UiAction::ToggleSceneLayer);
                            }
                            if input.visual_cfg.scene_layer {
                                let auto = SceneId::parse(input.visual_cfg.scene.trim()).is_none();
                                if ui.selectable_label(auto, tr("自動 (曲ごとに選ぶ)")).clicked() {
                                    out.push(UiAction::SetDefaultScene("auto".into()));
                                }
                                for sc in SceneId::ALL.into_iter().filter(|s| s.auto_selectable()) {
                                    if ui.selectable_label(input.visual_cfg.scene == sc.key(), tr(sc.label_ja())).clicked() {
                                        out.push(UiAction::SetDefaultScene(sc.key().into()));
                                    }
                                }
                            }
                            ui.separator();
                            for m in [VisualMode::CyberWire, VisualMode::CyberGrid, VisualMode::Aurora, VisualMode::ScanCity] {
                                if ui.selectable_label(input.mode == m, m.label()).clicked() {
                                    out.push(UiAction::SetMode(m));
                                }
                            }
                            ui.separator();
                            for t in [Theme::Original, Theme::Cyberpunk, Theme::NeonTokyo, Theme::Matrix] {
                                if ui.selectable_label(input.theme == t, t.label()).clicked() {
                                    out.push(UiAction::SetTheme(t));
                                }
                            }
                            ui.separator();
                            for f in [FxLevel::Minimal, FxLevel::Normal, FxLevel::Overdrive] {
                                if ui.selectable_label(input.fx == f, f.label()).clicked() {
                                    out.push(UiAction::SetFx(f));
                                }
                            }
                        });
                        ui.menu_button(tr("前景"), |ui| {
                            let fg_on = foreground_on(input);
                            ui.vertical(|ui| foreground_choices(ui, input.foreground, fg_on, out));
                            ui.separator();
                            let mut v = input.wire_intensity;
                            if ui.add_enabled(fg_on, egui::Slider::new(&mut v, 0.0..=1.5).text(tr("強さ")).custom_formatter(|x, _| format!("{:.0}%", x * 100.0))).changed() {
                                out.push(UiAction::SetWireIntensity(v));
                            }
                        });
                        ui.menu_button(tr("リング"), |ui| {
                            ui.vertical(|ui| ring_choices(ui, input.ring, out));
                        });
                        ui.menu_button(tr("歌詞"), |ui| {
                            if ui.checkbox(&mut input.show_lyrics.clone(), tr("表示する")).clicked() {
                                out.push(UiAction::ToggleLyrics);
                            }
                            if ui.checkbox(&mut input.visual_cfg.show_next_lyric.clone(), tr("次の歌詞")).clicked() {
                                out.push(UiAction::ToggleNextLyric);
                            }
                            if ui.checkbox(&mut input.lyric_kinetic.clone(), tr("展開に合わせた演出")).clicked() {
                                out.push(UiAction::ToggleLyricKinetic);
                            }
                            ui.separator();
                            for (k, l) in [("bottom", tr("下部")), ("center", tr("中央"))] {
                                if ui.selectable_label(input.stage.lyrics_position == k, l).clicked() {
                                    out.push(UiAction::SetLyricsPosition(k.into()));
                                }
                            }
                        });
                        let cur = STAGE_DISPLAYS.iter().find(|(k, _)| *k == input.stage.display).map_or(tr("標準"), |d| tr(d.1));
                        ui.menu_button(trf!("表示: {}", cur), |ui| {
                            for (k, l) in STAGE_DISPLAYS {
                                if ui.selectable_label(input.stage.display == k, tr(l)).on_hover_text(stage_display_help(k)).clicked() {
                                    out.push(UiAction::SetStageDisplay(k.into()));
                                }
                            }
                            ui.separator();
                            if ui.checkbox(&mut input.show_hud.clone(), tr("解析情報 (HUD)")).clicked() {
                                out.push(UiAction::ToggleHud);
                            }
                        });
                        if icon_button(ui, pal, "⚙", false, tr("設定")).clicked() {
                            out.push(UiAction::SwitchView(ViewMode::Settings));
                        }
                    });
                });
        });
}

/// Desktop モードの小窓に重ねる最小限の操作。
fn desktop_bar(ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, alpha: f32, out: &mut Vec<UiAction>) {
    egui::Area::new(egui::Id::unique("desktop-bar"))
        .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -10.0))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .show(ui.ctx(), |ui| {
            ui.multiply_opacity(alpha);
            egui::Frame::NONE
                .fill(pal.panel.gamma_multiply(0.9))
                .stroke(Stroke::new(1.0, pal.line))
                .corner_radius(CornerRadius::same(pal.radius))
                .inner_margin(Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let playing = input.now.as_ref().is_some_and(|n| n.playing);
                        if icon_button(ui, pal, "⏮", false, tr("前の曲")).clicked() {
                            out.push(UiAction::PrevTrack);
                        }
                        if icon_button(ui, pal, if playing { "⏸" } else { "▶" }, true, tr("再生 / 一時停止")).clicked() {
                            out.push(UiAction::TogglePlay);
                        }
                        if icon_button(ui, pal, "⏭", false, tr("次の曲")).clicked() {
                            out.push(UiAction::NextTrack);
                        }
                        if icon_button(ui, pal, "⛶", false, tr("Standard 表示に戻す")).clicked() {
                            out.push(UiAction::SetStageDisplay("standard".into()));
                        }
                        if icon_button(ui, pal, "✕", false, tr("ステージを閉じる")).clicked() {
                            out.push(UiAction::ExitStage);
                        }
                    });
                });
        });
}

fn mini_player(ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, arts: &mut ArtCache, out: &mut Vec<UiAction>) {
    egui::Panel::bottom("mini_player")
        .exact_size(76.0)
        .resizable(false)
        .frame(egui::Frame::NONE.fill(pal.panel).inner_margin(Margin::symmetric(16, 10)).stroke(Stroke::new(1.0, pal.line)))
        .show(ui, |ui| {
            let full = ui.max_rect();
            let w = full.width();
            let left_w = (w * 0.28).clamp(180.0, 340.0);
            let right_w = (w * 0.22).clamp(170.0, 260.0);
            // 左: 曲情報
            let left = egui::Rect::from_min_size(full.min, Vec2::new(left_w, full.height()));
            ui.scope_builder(egui::UiBuilder::new().max_rect(left).layout(Layout::left_to_right(Align::Center)), |ui| {
                let (art, _) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::hover());
                if let Some(now) = &input.now {
                    if let Some(tex) = arts.get(now.path) {
                        paint_texture(ui.painter(), art, tex, pal);
                    } else {
                        let seed = hash_str(now.album).wrapping_add(hash_str(now.artist));
                        art_seeded(ui.painter(), art, seed, now.title, pal);
                    }
                    ui.vertical(|ui| {
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(RichText::new(now.title).family(bold()).color(pal.text).size(15.0)).truncate());
                        ui.add(egui::Label::new(RichText::new(now.artist).color(pal.dim).size(13.0)).truncate());
                    });
                } else {
                    ui.painter().rect_filled(art, CornerRadius::same(pal.radius.min(8)), pal.panel_hi);
                    if let Some((p, msg)) = input.loading {
                        ui.vertical(|ui| {
                            ui.add_space(4.0);
                            ui.add(egui::Label::new(RichText::new(file_label(p)).color(pal.text)).truncate());
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.add(egui::Label::new(RichText::new(msg).color(pal.dim).size(12.0)).truncate());
                                if ui.small_button(tr("やめる")).on_hover_text(tr("読み込みと解析をやめる")).clicked() {
                                    out.push(UiAction::CancelLoad);
                                }
                            });
                        });
                    } else {
                        ui.add(egui::Label::new(RichText::new(tr("再生していません")).color(pal.dim)).truncate());
                    }
                }
            });

            // 中央: 操作とシークバー
            let mid = egui::Rect::from_min_max(egui::pos2(full.min.x + left_w + 16.0, full.min.y), egui::pos2(full.max.x - right_w - 16.0, full.max.y));
            ui.scope_builder(egui::UiBuilder::new().max_rect(mid).layout(Layout::top_down(Align::Center)), |ui| {
                ui.horizontal(|ui| {
                    let bw = 5.0 * 34.0 + 4.0 * ui.spacing().item_spacing.x;
                    ui.add_space(((ui.available_width() - bw) * 0.5).max(0.0));
                    if icon_button(ui, pal, "⇄", input.shuffle, tr("シャッフル")).clicked() {
                        out.push(UiAction::ToggleShuffle);
                    }
                    if icon_button(ui, pal, "⏮", false, tr("前の曲")).clicked() {
                        out.push(UiAction::PrevTrack);
                    }
                    let playing = input.now.as_ref().is_some_and(|n| n.playing);
                    if icon_button(ui, pal, if playing { "⏸" } else { "▶" }, true, tr("再生 / 一時停止 (Space)")).clicked() {
                        out.push(UiAction::TogglePlay);
                    }
                    if icon_button(ui, pal, "⏹", false, tr("停止 (先頭に戻る)")).clicked() {
                        out.push(UiAction::Stop);
                    }
                    if icon_button(ui, pal, "⏭", false, tr("次の曲")).clicked() {
                        out.push(UiAction::NextTrack);
                    }
                    let rep = match input.repeat {
                        RepeatMode::One => "🔂",
                        _ => "🔁",
                    };
                    if icon_button(ui, pal, rep, input.repeat != RepeatMode::Off, tr("リピート")).clicked() {
                        out.push(UiAction::CycleRepeat);
                    }
                });
                ui.horizontal(|ui| {
                    let (t, dur) = input.now.as_ref().map(|n| (n.t, n.duration)).unwrap_or((0.0, 0.0));
                    ui.label(RichText::new(mmss(t)).color(pal.dim).size(12.0));
                    let tw = ui.available_width() - 48.0;
                    ui.spacing_mut().slider_width = tw.max(60.0);
                    let mut v = t as f32;
                    let max = (dur as f32).max(0.001);
                    let r = ui.add_enabled(dur > 0.0, egui::Slider::new(&mut v, 0.0..=max).show_value(false));
                    if r.drag_stopped() || (r.changed() && !r.dragged()) {
                        out.push(UiAction::SeekTo(v as f64));
                    }
                    ui.label(RichText::new(mmss(dur)).color(pal.dim).size(12.0));
                });
            });

            // 右: 音量とステージ
            let right = egui::Rect::from_min_size(egui::pos2(full.max.x - right_w, full.min.y), Vec2::new(right_w, full.height()));
            ui.scope_builder(egui::UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)), |ui| {
                if input.view == ViewMode::Stage {
                    if ui.add(accent_button(pal, tr("戻る"))).on_hover_text(tr("元の画面に戻る (Esc / Tab)")).clicked() {
                        out.push(UiAction::ExitStage);
                    }
                } else if ui.add(accent_button(pal, tr("ステージ ⛶"))).on_hover_text(tr("映像だけを表示 (Ctrl+3)")).clicked() {
                    out.push(UiAction::SwitchView(ViewMode::Stage));
                }
                ui.spacing_mut().slider_width = 90.0;
                let mut v = input.volume;
                if ui.add(egui::Slider::new(&mut v, 0.0..=1.5).show_value(false)).changed() {
                    out.push(UiAction::SetVolume(v));
                }
                let icon = if input.muted || input.volume <= 0.001 { "🔇" } else { "🔊" };
                if icon_button(ui, pal, icon, false, tr("ミュート (M)")).clicked() {
                    out.push(UiAction::ToggleMute);
                }
            });
        });
}

fn queue_panel(ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, out: &mut Vec<UiAction>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr("再生キュー")).family(bold()).size(16.0).color(pal.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !input.queue.is_empty() && ui.small_button(tr("すべて消す")).clicked() {
                out.push(UiAction::QueueClear);
            }
        });
    });
    ui.add_space(6.0);
    if input.queue.is_empty() {
        ui.label(RichText::new(tr("曲を右クリックして「キューに追加」で、次に流す曲を並べられます")).color(pal.dim).size(12.5));
        return;
    }
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for (i, p) in input.queue.iter().enumerate() {
            let t = input.tracks.iter().find(|t| &t.path == p);
            let (title, artist) = t.map(|t| (t.title.as_str(), t.artist.as_str())).unwrap_or((file_label(p), ""));
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{}", i + 1)).color(pal.dim).size(12.0));
                ui.vertical(|ui| {
                    ui.set_width(190.0);
                    ui.add(egui::Label::new(RichText::new(title).color(pal.text)).truncate());
                    ui.add(egui::Label::new(RichText::new(artist).color(pal.dim).size(12.0)).truncate());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("×").on_hover_text(tr("キューから外す")).clicked() {
                        out.push(UiAction::QueueRemove(i));
                    }
                    if i > 0 && ui.small_button("↑").on_hover_text(tr("前へ")).clicked() {
                        out.push(UiAction::QueueMoveUp(i));
                    }
                });
            });
        }
    });
}

fn empty_library(ui: &mut egui::Ui, pal: &Pal, out: &mut Vec<UiAction>) {
    ui.add_space(60.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(tr("ライブラリは空です")).family(bold()).size(20.0).color(pal.text));
        ui.add_space(6.0);
        ui.label(RichText::new(tr("音楽フォルダを追加すると、曲と歌詞ファイル (.lrc / .txt) を読み込みます")).color(pal.dim));
        ui.add_space(14.0);
        if ui.add(accent_button(pal, tr("フォルダを追加"))).clicked() {
            out.push(UiAction::PickFolder);
        }
    });
}

/// 画面上端の中央に FPS と 1 フレームの時間を小さく出す (確認用)
fn fps_badge(ui: &mut egui::Ui, fps: Option<(f32, f32)>) {
    let Some((f, ms)) = fps else { return };
    egui::Area::new(egui::Id::unique("fps-badge")).anchor(Align2::CENTER_TOP, Vec2::new(0.0, 6.0)).interactable(false).order(egui::Order::Foreground).show(
        ui.ctx(),
        |ui| {
            egui::Frame::NONE.fill(egui::Color32::from_black_alpha(160)).inner_margin(Margin::symmetric(8, 3)).corner_radius(4.0).show(ui, |ui| {
                ui.label(RichText::new(format!("{f:5.1} FPS  {ms:5.2} ms")).monospace().size(12.0).color(egui::Color32::from_rgb(170, 255, 170)));
            });
        },
    );
}

fn toast(ui: &mut egui::Ui, pal: &Pal, msg: &str) {
    egui::Area::new(egui::Id::unique("toast")).anchor(Align2::RIGHT_TOP, Vec2::new(-20.0, 20.0)).interactable(false).show(ui.ctx(), |ui| {
        card_frame(pal).show(ui, |ui| {
            ui.label(RichText::new(msg).color(pal.text));
        });
    });
}

#[derive(Clone, Copy)]
struct ListCols {
    title: f32,
    artist: f32,
    album: f32,
    time: f32,
    format: f32,
    state: f32,
}

impl ListCols {
    fn for_width(w: f32) -> Self {
        let state = w - 96.0;
        let format = state - 64.0;
        let time = format - 16.0;
        let title = 44.0;
        let span = time - 60.0 - title;
        if w > 900.0 {
            Self { title, artist: title + span * 0.42, album: title + span * 0.70, time, format, state }
        } else {
            Self { title, artist: title + span * 0.55, album: 0.0, time, format, state }
        }
    }
}

fn section(ui: &mut egui::Ui, pal: &Pal, title: &str) {
    ui.add_space(18.0);
    ui.label(RichText::new(title).family(bold()).size(16.0).color(pal.accent));
    ui.add_space(2.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.min.y, Stroke::new(1.0, pal.line));
    ui.add_space(8.0);
}

fn setting_row(ui: &mut egui::Ui, pal: &Pal, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::new(200.0, 24.0), Sense::hover());
        ui.painter().text(egui::pos2(r.min.x, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), pal.text);
        add(ui);
    });
    ui.add_space(4.0);
}

fn toggle_row(ui: &mut egui::Ui, pal: &Pal, label: &str, on: bool, action: UiAction, out: &mut Vec<UiAction>) {
    ui.horizontal(|ui| {
        let mut v = on;
        if ui.checkbox(&mut v, RichText::new(label).color(pal.text)).changed() {
            out.push(action);
        }
    });
    ui.add_space(2.0);
}

fn card_frame(pal: &Pal) -> egui::Frame {
    egui::Frame::NONE
        .fill(pal.panel)
        .stroke(Stroke::new(1.0, pal.line))
        .corner_radius(CornerRadius::same(pal.radius))
        .inner_margin(Margin::same(16))
}

fn accent_button(pal: &Pal, text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(pal.bg).family(bold())).fill(pal.accent).corner_radius(CornerRadius::same(pal.radius.min(8)))
}

fn icon_button(ui: &mut egui::Ui, pal: &Pal, icon: &str, active: bool, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    let p = ui.painter();
    if r.hovered() {
        p.circle_filled(rect.center(), 17.0, pal.panel_hi);
    }
    let c = if active { pal.accent } else if r.hovered() { pal.text } else { pal.dim };
    p.text(rect.center(), Align2::CENTER_CENTER, icon, FontId::proportional(18.0), c);
    r.on_hover_text(tip)
}

fn track_row_compact(ui: &mut egui::Ui, pal: &Pal, title: &str, artist: &str) -> egui::Response {
    let w = ui.available_width();
    let (rect, r) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::click());
    let p = ui.painter_at(rect);
    if r.hovered() {
        p.rect_filled(rect, CornerRadius::same(pal.radius.min(6)), pal.panel_hi);
    }
    clip_text(&p, egui::pos2(rect.min.x + 8.0, rect.min.y + 13.0), title, FontId::proportional(14.0), pal.text, w - 16.0);
    clip_text(&p, egui::pos2(rect.min.x + 8.0, rect.min.y + 30.0), artist, FontId::proportional(12.0), pal.dim, w - 16.0);
    r
}

fn state_badge(p: &egui::Painter, left_center: egui::Pos2, s: AnalysisState, pal: &Pal) {
    let c = pal.state_color(s);
    p.circle_filled(left_center + Vec2::new(4.0, 0.0), 3.5, c);
    p.text(left_center + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, s.label(), FontId::proportional(12.0), c);
}

/// アルバムアート。まだ読めていないか無い曲は色と頭文字の代用表示。
/// ライブラリのアルバム。同じフォルダにある同じアルバム名の曲をまとめる (同名の別アルバムを混ぜないため)。
struct Album {
    key: (String, PathBuf),
    title: String,
    artist: String,
    /// 収録順 (タグのディスク・トラック番号、無ければファイル名順)
    tracks: Vec<usize>,
}

fn group_albums(tracks: &[LibraryTrack], rows: &[usize], desc: bool) -> Vec<Album> {
    let mut map: std::collections::HashMap<(String, PathBuf), Vec<usize>> = std::collections::HashMap::new();
    for &i in rows {
        let t = &tracks[i];
        let dir = t.path.parent().map(Path::to_path_buf).unwrap_or_default();
        map.entry((t.album.trim().to_string(), dir)).or_default().push(i);
    }
    let mut albums: Vec<Album> = map
        .into_iter()
        .map(|(key, mut ids)| {
            // タグのトラック番号順。番号の無い曲はファイル名順で後ろに並べる
            ids.sort_by_cached_key(|&i| {
                (tracks[i].track_no.unwrap_or(u32::MAX), tracks[i].path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default())
            });
            let a0 = &tracks[ids[0]].artist;
            let artist = if ids.iter().all(|&i| &tracks[i].artist == a0) { a0.clone() } else { tr("複数のアーティスト").to_string() };
            let title = if key.0.is_empty() {
                key.1.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| tr("アルバム名なし").to_string())
            } else {
                key.0.clone()
            };
            Album { key, title, artist, tracks: ids }
        })
        .collect();
    albums.sort_by_cached_key(|a| (a.title.to_lowercase(), a.artist.to_lowercase()));
    if desc {
        albums.reverse();
    }
    albums
}

fn art_or_placeholder(p: &egui::Painter, arts: &mut ArtCache, rect: egui::Rect, t: &LibraryTrack, pal: &Pal) {
    match arts.get(&t.path) {
        Some(tex) => paint_texture(p, rect, tex, pal),
        None => art_placeholder(p, rect, t, pal),
    }
}

/// 正方形の枠に画像を中央で切り抜いて貼る。
fn paint_texture(p: &egui::Painter, rect: egui::Rect, tex: egui::TextureId, pal: &Pal) {
    let size = p.ctx().tex_manager().read().meta(tex).map(|m| m.resolution).unwrap_or([1, 1]);
    let (w, h) = (size[0].max(1) as f32, size[1].max(1) as f32);
    let uv = if w > h {
        let m = (1.0 - h / w) * 0.5;
        egui::Rect::from_min_max(egui::pos2(m, 0.0), egui::pos2(1.0 - m, 1.0))
    } else {
        let m = (1.0 - w / h) * 0.5;
        egui::Rect::from_min_max(egui::pos2(0.0, m), egui::pos2(1.0, 1.0 - m))
    };
    let radius = CornerRadius::same(pal.radius.min(8));
    p.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(tex, uv));
}

/// アルバムアートの代わり: アルバム (なければアーティスト) ごとに決まる色のグラデーションと頭文字。
fn art_placeholder(p: &egui::Painter, rect: egui::Rect, t: &LibraryTrack, pal: &Pal) {
    let key = if t.album.is_empty() { &t.artist } else { &t.album };
    art_seeded(p, rect, hash_str(key), &t.title, pal);
    if t.lyrics == LyricsKind::None {
        return;
    }
    // 歌詞ファイルありの印
    let r = rect.width() * 0.12;
    p.circle_filled(rect.right_bottom() - Vec2::splat(r * 1.6), r.min(5.0), pal.text.gamma_multiply(0.8));
}

fn art_seeded(p: &egui::Painter, rect: egui::Rect, seed: u64, title: &str, pal: &Pal) {
    let hue = (seed % 360) as f32 / 360.0;
    let a: Color32 = egui::ecolor::Hsva::new(hue, 0.45, 0.42, 1.0).into();
    let b: Color32 = egui::ecolor::Hsva::new((hue + 0.12) % 1.0, 0.55, 0.22, 1.0).into();
    let radius = CornerRadius::same(pal.radius.min(8));
    p.rect_filled(rect, radius, b);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), a);
    mesh.colored_vertex(rect.right_top(), b);
    mesh.colored_vertex(rect.left_bottom(), b);
    mesh.colored_vertex(rect.right_bottom(), b.gamma_multiply(0.7));
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    p.add(mesh);
    let initial: String = title.chars().find(|c| !c.is_whitespace()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
    p.text(rect.center(), Align2::CENTER_CENTER, initial, FontId::new(rect.height() * 0.42, FontFamily::Name(BOLD.into())), Color32::from_white_alpha(200));
}

/// 幅を超える文字列は末尾を「…」にして 1 行で描く。
fn clip_text(p: &egui::Painter, left_center: egui::Pos2, text: &str, font: FontId, color: Color32, max_w: f32) {
    if max_w <= 8.0 {
        return;
    }
    let mut job = egui::text::LayoutJob::single_section(text.to_string(), egui::TextFormat::simple(font, color));
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
    let galley = p.layout_job(job);
    p.galley(egui::pos2(left_center.x, left_center.y - galley.size().y * 0.5), galley, color);
}

fn hash_str(s: &str) -> u64 {
    // FNV-1a
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

fn bold() -> FontFamily {
    FontFamily::Name(BOLD.into())
}

fn mmss(t: f64) -> String {
    let s = t.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn file_label(p: &Path) -> &str {
    p.file_stem().and_then(|s| s.to_str()).unwrap_or("")
}

fn install_fonts(ctx: &egui::Context, (regular, bold_face): (Option<FontBytes>, Option<FontBytes>)) {
    let mut defs = egui::FontDefinitions::default();
    let mut bold_list: Vec<String> = Vec::new();
    if let Some(f) = regular {
        defs.font_data.insert("jp".into(), Arc::new(egui::FontData::from_blob(Arc::new(f.data), f.index)));
        defs.families.entry(FontFamily::Proportional).or_default().insert(0, "jp".into());
        defs.families.entry(FontFamily::Monospace).or_default().push("jp".into());
        bold_list.push("jp".into());
    }
    if let Some(f) = bold_face {
        defs.font_data.insert("jp-bold".into(), Arc::new(egui::FontData::from_blob(Arc::new(f.data), f.index)));
        bold_list.insert(0, "jp-bold".into());
    }
    let fallback = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for f in fallback {
        if !bold_list.contains(&f) {
            bold_list.push(f);
        }
    }
    defs.families.insert(FontFamily::Name(BOLD.into()), bold_list);
    ctx.set_fonts(defs);
}

fn apply_style(ctx: &egui::Context, theme: UiTheme) {
    let pal = Pal::of(theme);
    let mut v = egui::Visuals::dark();
    v.panel_fill = pal.panel;
    v.window_fill = pal.panel.to_opaque();
    v.window_stroke = Stroke::new(1.0, pal.line);
    v.window_corner_radius = CornerRadius::same(pal.radius.saturating_add(2));
    v.extreme_bg_color = pal.bg;
    v.faint_bg_color = pal.panel_hi;
    v.override_text_color = Some(pal.text);
    v.hyperlink_color = pal.accent;
    v.selection.bg_fill = pal.accent.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, pal.accent);
    let r = CornerRadius::same(pal.radius.min(8));
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.line);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.dim);
    v.widgets.inactive.weak_bg_fill = pal.panel_hi;
    v.widgets.inactive.bg_fill = pal.panel_hi;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.hovered.weak_bg_fill = pal.panel_hi.gamma_multiply(1.4);
    v.widgets.hovered.bg_fill = pal.panel_hi.gamma_multiply(1.4);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.accent.gamma_multiply(0.6));
    v.widgets.active.weak_bg_fill = pal.accent.gamma_multiply(0.3);
    v.widgets.active.bg_fill = pal.accent;
    v.widgets.active.bg_stroke = Stroke::new(1.0, pal.accent);
    if theme == UiTheme::Cyberpunk {
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.line);
    }
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(12.0, 5.0);
        s.spacing.interact_size.y = 26.0;
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.0));
    });
}

/// 前景を描くか (W キーのオフと「なし」のどちらでも消える)。
fn foreground_on(input: &GuiInput) -> bool {
    input.wire_on && input.foreground != "off"
}

/// 前景の型の選択肢 (自動 = 曲ごとに Visual Score が選ぶ、最後の「なし」で消す)。
fn foreground_choices(ui: &mut egui::Ui, current: &str, on: bool, out: &mut Vec<UiAction>) {
    use lucid_core::semantics::ForegroundStyle;
    if ui.selectable_label(on && current == "auto", tr("自動")).on_hover_text(tr("曲の雰囲気に合わせて選ぶ")).clicked() {
        out.push(UiAction::SetForeground("auto".into()));
    }
    for f in ForegroundStyle::ALL {
        if ui.selectable_label(on && current == f.key(), tr(f.label_ja())).clicked() {
            out.push(UiAction::SetForeground(f.key().into()));
        }
    }
    if ui.selectable_label(!on, tr("なし")).clicked() {
        out.push(UiAction::SetForeground("off".into()));
    }
}

/// 中央リングの型の選択肢。
fn ring_choices(ui: &mut egui::Ui, current: &str, out: &mut Vec<UiAction>) {
    use lucid_core::semantics::RingStyle;
    if ui.selectable_label(current == "auto", tr("自動")).on_hover_text(tr("曲ごとに選び、サビで切り替える")).clicked() {
        out.push(UiAction::SetRing("auto".into()));
    }
    for r in RingStyle::ALL {
        if ui.selectable_label(current == r.key(), tr(r.label_ja())).clicked() {
            out.push(UiAction::SetRing(r.key().into()));
        }
    }
    if ui.selectable_label(current == "off", tr("なし")).clicked() {
        out.push(UiAction::SetRing("off".into()));
    }
}
