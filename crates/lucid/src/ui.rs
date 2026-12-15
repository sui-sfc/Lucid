//! サイバーパンク・ホログラム音楽デッキ UI (`DECK` / `STAGE` / `CONFIG`)。
//!
//! 外部 GUI クレートを増やさず、専用 WGSL シェーダー (`ui.wgsl`) の面取りパネル・発光ゲージと
//! `glyphon` のクリッピング対応テキストだけで、背景の 3D HDR サイバーパンク空間と完全に融合する
//! インタラクティブな音楽再生＆設定コンソールを構成する。

use crate::config::{MotionLevel, RepeatMode};
use crate::library::{LibraryTrack, LyricsKind};
use crate::render::UiRect;
use crate::render::text::{UiAlign, UiLabel};
use crate::visual::{FxLevel, Globals, Theme, VisualMode};
use lucid_core::VisualScore;
use lucid_core::score::SectionKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    /// メイン画面: 左にライブラリ一覧、右に透過ライブビジュアライザー窓＋テレメトリ
    Deck,
    /// フルスクリーン没入ビジュアライザー (マウス移動で上部タブ＆下部ドックがフェードイン)
    Stage,
    /// システム設定コンソール (ビジュアル・音量/再生・ライブラリ・解析/LLM を GUI から操作)
    Config,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlmField {
    Endpoint,
    Model,
    ApiKey,
}

#[derive(Debug, Clone)]
pub enum UiAction {
    SwitchView(ViewMode),
    PlayTrack(PathBuf),
    TogglePlay,
    PrevTrack,
    NextTrack,
    SeekTo(f64),
    SetVolume(f32),
    ToggleMute,
    PickFolder,
    OpenFile,
    RescanLibrary,
    ToggleLyricsOnly,
    ToggleRecursive,
    SetMode(VisualMode),
    SetTheme(Theme),
    SetFx(FxLevel),
    SetMotion(MotionLevel),
    ToggleLyricKinetic,
    ToggleLyrics,
    ToggleHud,
    CycleRepeat,
    ToggleShuffle,
    ToggleAutoNext,
    ToggleLlm,
    FocusLlmField(Option<LlmField>),
    PasteLlmField(LlmField),
    ClearLlmField(LlmField),
    TestLlmConnection,
    ToggleOffline,
    Reanalyze,
    FocusSearch(bool),
    ClearSearch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragTarget {
    Seek,
    DockVolume,
    ConfigVolume,
    Scrollbar,
}

#[derive(Clone)]
struct HitBox {
    rect: [f32; 4],
    clip: [f32; 4],
    kind: HitKind,
}

#[derive(Clone)]
enum HitKind {
    Action(UiAction),
    Drag(DragTarget),
}

/// UI 描画とヒットテストに必要なアプリ側の現在状態スナップショット。
pub struct UiContext<'a> {
    pub width: f32,
    pub height: f32,
    pub dt: f32,
    pub time: f32,
    pub mode: VisualMode,
    pub theme: Theme,
    pub fx: FxLevel,
    pub motion: MotionLevel,
    pub lyric_kinetic: bool,
    pub show_hud: bool,
    pub show_lyrics: bool,
    pub volume: f32,
    pub muted: bool,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    pub auto_next: bool,
    pub llm_enabled: bool,
    pub llm_endpoint_raw: &'a str,
    pub llm_model_raw: &'a str,
    pub llm_api_key_display: &'a str,
    pub llm_test_status: Option<&'a str>,
    pub llm_status: Option<&'a str>,
    pub offline: bool,
    pub library_folder: Option<&'a Path>,
    pub lyrics_only: bool,
    pub recursive: bool,
    pub scanning: bool,
    pub scan_error: Option<&'a str>,
    pub tracks: &'a [LibraryTrack],
    pub total_audio: usize,
    pub hidden_without_lyrics: usize,
    pub current_path: Option<&'a Path>,
    pub current_score: Option<&'a VisualScore>,
    pub current_lyric_line: Option<&'a str>,
    pub playing: bool,
    pub loading: bool,
    pub status_msg: Option<&'a str>,
    pub song_t: f64,
    pub song_duration: f64,
    pub globals: &'a Globals,
    pub spectrum: &'a [f32; 64],
}

/// テーマ連動の UI ネオンパレット (sRGB 0..1)。
struct Palette {
    primary: [f32; 3],
    secondary: [f32; 3],
    gold: [f32; 3],
    panel_bg: [f32; 4],
    card_bg: [f32; 4],
    card_hover: [f32; 4],
    card_active: [f32; 4],
    text_hi: [u8; 4],
    text_mid: [u8; 4],
    text_dim: [u8; 4],
}

impl Palette {
    fn for_theme(t: Theme) -> Self {
        match t {
            Theme::Cyberpunk => Self {
                primary: [0.08, 0.92, 1.0],
                secondary: [1.0, 0.22, 0.62],
                gold: [1.0, 0.84, 0.28],
                panel_bg: [0.03, 0.05, 0.10, 0.82],
                card_bg: [0.06, 0.09, 0.17, 0.78],
                card_hover: [0.09, 0.16, 0.28, 0.88],
                card_active: [0.08, 0.22, 0.34, 0.92],
                text_hi: [240, 249, 255, 250],
                text_mid: [162, 208, 232, 225],
                text_dim: [110, 145, 175, 190],
            },
            Theme::NeonTokyo => Self {
                primary: [1.0, 0.24, 0.64],
                secondary: [0.16, 0.92, 1.0],
                gold: [1.0, 0.86, 0.24],
                panel_bg: [0.07, 0.03, 0.09, 0.84],
                card_bg: [0.12, 0.05, 0.16, 0.80],
                card_hover: [0.20, 0.08, 0.26, 0.88],
                card_active: [0.26, 0.09, 0.28, 0.92],
                text_hi: [255, 242, 250, 250],
                text_mid: [232, 178, 212, 225],
                text_dim: [168, 120, 155, 190],
            },
            Theme::Matrix => Self {
                primary: [0.14, 0.98, 0.52],
                secondary: [0.68, 1.0, 0.28],
                gold: [0.95, 0.92, 0.36],
                panel_bg: [0.02, 0.06, 0.04, 0.84],
                card_bg: [0.04, 0.11, 0.07, 0.80],
                card_hover: [0.07, 0.20, 0.12, 0.88],
                card_active: [0.09, 0.25, 0.14, 0.92],
                text_hi: [232, 255, 240, 250],
                text_mid: [148, 226, 178, 225],
                text_dim: [96, 160, 122, 190],
            },
            Theme::Original => Self {
                primary: [0.36, 0.84, 1.0],
                secondary: [0.68, 0.48, 1.0],
                gold: [1.0, 0.84, 0.38],
                panel_bg: [0.04, 0.06, 0.12, 0.78],
                card_bg: [0.07, 0.11, 0.20, 0.75],
                card_hover: [0.12, 0.18, 0.32, 0.85],
                card_active: [0.14, 0.22, 0.38, 0.90],
                text_hi: [242, 248, 255, 250],
                text_mid: [176, 206, 236, 225],
                text_dim: [122, 150, 182, 190],
            },
        }
    }

    fn primary_u8(&self, a: u8) -> [u8; 4] {
        [f2u(self.primary[0]), f2u(self.primary[1]), f2u(self.primary[2]), a]
    }

    fn secondary_u8(&self, a: u8) -> [u8; 4] {
        [f2u(self.secondary[0]), f2u(self.secondary[1]), f2u(self.secondary[2]), a]
    }

    fn gold_u8(&self, a: u8) -> [u8; 4] {
        [f2u(self.gold[0]), f2u(self.gold[1]), f2u(self.gold[2]), a]
    }
}

pub struct UiState {
    pub view: ViewMode,
    pub cursor: (f32, f32),
    pub mouse_down: bool,
    pub search: String,
    pub search_focused: bool,
    pub llm_focus: Option<LlmField>,
    pub scroll: f32,
    pub target_scroll: f32,
    max_scroll: f32,
    dragging: Option<DragTarget>,
    seek_bar_rect: [f32; 4],
    dock_vol_rect: [f32; 4],
    config_vol_rect: [f32; 4],
    list_area_rect: [f32; 4],
    scrollbar_rect: [f32; 4],
    hits: Vec<HitBox>,
    /// Stage モード時の下部ドック＆上部バーの自動表示フェード (0..1)
    pub stage_chrome_alpha: f32,
    pub last_mouse_move: Instant,
    /// DECK モード時のライブ窓中心への 3D ワイヤー補間係数 (0=Stage中央, 1=Deck窓内)
    wire_deck_blend: f32,
    /// 最後に計算された Deck ライブ窓の中心 (NDC) とスケール
    deck_viewport_ndc: ([f32; 2], f32),
    toast: Option<(String, Instant)>,
}

impl UiState {
    pub fn new(start_in_stage: bool) -> Self {
        Self {
            view: if start_in_stage { ViewMode::Stage } else { ViewMode::Deck },
            cursor: (-1000.0, -1000.0),
            mouse_down: false,
            search: String::new(),
            search_focused: false,
            llm_focus: None,
            scroll: 0.0,
            target_scroll: 0.0,
            max_scroll: 0.0,
            dragging: None,
            seek_bar_rect: [0.0; 4],
            dock_vol_rect: [0.0; 4],
            config_vol_rect: [0.0; 4],
            list_area_rect: [0.0; 4],
            scrollbar_rect: [0.0; 4],
            hits: Vec::with_capacity(128),
            stage_chrome_alpha: if start_in_stage { 0.0 } else { 1.0 },
            last_mouse_move: Instant::now() - Duration::from_secs(10),
            wire_deck_blend: if start_in_stage { 0.0 } else { 1.0 },
            deck_viewport_ndc: ([0.42, 0.25], 0.48),
            toast: None,
        }
    }

    pub fn notify(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub fn set_view(&mut self, v: ViewMode) {
        self.view = v;
        if v != ViewMode::Deck {
            self.search_focused = false;
        }
        if v != ViewMode::Config {
            self.llm_focus = None;
        }
        if v == ViewMode::Stage {
            self.last_mouse_move = Instant::now();
        }
    }

    /// 現在のビューに応じた 3D ワイヤーの投影オフセット (NDC) とスケールを返す。
    pub fn wire_viewport_transform(&self) -> ([f32; 2], f32) {
        let b = smoothstep(self.wire_deck_blend);
        let (off, sc) = self.deck_viewport_ndc;
        ([off[0] * b, off[1] * b], 1.0 + (sc - 1.0) * b)
    }

    pub fn on_cursor_moved(&mut self, x: f32, y: f32, song_duration: f64) -> Option<UiAction> {
        self.cursor = (x, y);
        self.last_mouse_move = Instant::now();
        match self.dragging {
            Some(DragTarget::Seek) if song_duration > 0.0 => {
                let t = slider_frac(x, self.seek_bar_rect) as f64 * song_duration;
                Some(UiAction::SeekTo(t))
            }
            Some(DragTarget::DockVolume) => {
                let v = slider_frac(x, self.dock_vol_rect) * 1.5;
                Some(UiAction::SetVolume(v))
            }
            Some(DragTarget::ConfigVolume) => {
                let v = slider_frac(x, self.config_vol_rect) * 1.5;
                Some(UiAction::SetVolume(v))
            }
            Some(DragTarget::Scrollbar) => {
                let f = vslider_frac(y, self.scrollbar_rect);
                self.target_scroll = (f * self.max_scroll).clamp(0.0, self.max_scroll);
                self.scroll = self.target_scroll;
                None
            }
            _ => None,
        }
    }

    pub fn on_mouse_button(&mut self, pressed: bool, song_duration: f64) -> Vec<UiAction> {
        self.mouse_down = pressed;
        self.last_mouse_move = Instant::now();
        let mut actions = Vec::new();
        if !pressed {
            self.dragging = None;
            return actions;
        }
        let (mx, my) = self.cursor;
        // 後から積んだ要素 (前面) を優先してヒットテスト
        let mut matched_search = false;
        let mut matched_llm_field = false;
        for h in self.hits.iter().rev() {
            if pt_in(mx, my, h.rect) && pt_in_bounds(mx, my, h.clip) {
                match &h.kind {
                    HitKind::Action(a) => {
                        if matches!(a, UiAction::FocusSearch(true)) {
                            matched_search = true;
                        }
                        if matches!(a, UiAction::FocusLlmField(Some(_))) {
                            matched_llm_field = true;
                        }
                        actions.push(a.clone());
                    }
                    HitKind::Drag(target) => {
                        self.dragging = Some(*target);
                        match target {
                            DragTarget::Seek if song_duration > 0.0 => {
                                let t = slider_frac(mx, self.seek_bar_rect) as f64 * song_duration;
                                actions.push(UiAction::SeekTo(t));
                            }
                            DragTarget::DockVolume => {
                                actions.push(UiAction::SetVolume(slider_frac(mx, self.dock_vol_rect) * 1.5));
                            }
                            DragTarget::ConfigVolume => {
                                actions.push(UiAction::SetVolume(slider_frac(mx, self.config_vol_rect) * 1.5));
                            }
                            DragTarget::Scrollbar => {
                                let f = vslider_frac(my, self.scrollbar_rect);
                                self.target_scroll = (f * self.max_scroll).clamp(0.0, self.max_scroll);
                                self.scroll = self.target_scroll;
                            }
                            _ => {}
                        }
                    }
                }
                break;
            }
        }
        if !matched_search && self.search_focused {
            self.search_focused = false;
        }
        if !matched_llm_field && self.llm_focus.is_some() {
            actions.push(UiAction::FocusLlmField(None));
        }
        actions
    }

    pub fn on_scroll(&mut self, delta_px: f32) {
        self.last_mouse_move = Instant::now();
        if self.view == ViewMode::Deck {
            let (mx, my) = self.cursor;
            if pt_in(mx, my, self.list_area_rect) || self.list_area_rect[2] <= 0.0 {
                self.target_scroll = (self.target_scroll - delta_px).clamp(0.0, self.max_scroll);
            }
        }
    }

    /// 1 フレーム分の UI 矩形群 (`UiRect`) と UI ラベル群 (`UiLabel`) を構築する。
    pub fn build(&mut self, ctx: &UiContext) -> (Vec<UiRect>, Vec<UiLabel>) {
        self.hits.clear();
        let w = ctx.width.max(320.0);
        let h = ctx.height.max(240.0);
        let full_clip = [0.0, 0.0, w, h];
        let full_clip_i = [0, 0, w as i32, h as i32];
        let pal = Palette::for_theme(ctx.theme);

        // 3D ワイヤーの Deck 透過窓へのスムーズ移動補間
        let want_deck_wire = if self.view == ViewMode::Deck { 1.0 } else { 0.0 };
        self.wire_deck_blend += (want_deck_wire - self.wire_deck_blend) * (1.0 - (-ctx.dt * 7.5).exp());

        // Stage モード時の自動フェードイン・アウト
        let hover_chrome = self.cursor.1 < 64.0 || self.cursor.1 > h - 108.0 || self.dragging.is_some();
        let want_chrome = match self.view {
            ViewMode::Stage => {
                if hover_chrome || self.last_mouse_move.elapsed() < Duration::from_secs_f32(3.5) || !ctx.playing {
                    1.0
                } else {
                    0.0
                }
            }
            ViewMode::Deck | ViewMode::Config => 1.0,
        };
        let fade_speed = if want_chrome > self.stage_chrome_alpha { 11.0 } else { 4.0 };
        self.stage_chrome_alpha += (want_chrome - self.stage_chrome_alpha) * (1.0 - (-ctx.dt * fade_speed).exp());

        // スクロールの滑らか補間
        self.scroll += (self.target_scroll - self.scroll) * (1.0 - (-ctx.dt * 16.0).exp());

        let mut rects = Vec::with_capacity(220);
        let mut labels = Vec::with_capacity(140);

        let chrome_a = self.stage_chrome_alpha;
        if chrome_a > 0.02 {
            self.build_top_bar(ctx, &pal, w, h, chrome_a, full_clip, full_clip_i, &mut rects, &mut labels);
            self.build_bottom_dock(ctx, &pal, w, h, chrome_a, full_clip, full_clip_i, &mut rects, &mut labels);
        }

        match self.view {
            ViewMode::Deck => {
                self.build_deck(ctx, &pal, w, h, full_clip, full_clip_i, &mut rects, &mut labels);
            }
            ViewMode::Config => {
                self.build_config(ctx, &pal, w, h, full_clip, full_clip_i, &mut rects, &mut labels);
            }
            ViewMode::Stage => {}
        }

        // トースト通知 (右上)
        if let Some((msg, at)) = &self.toast {
            let age = at.elapsed().as_secs_f32();
            if age < 2.6 {
                let a = (1.0 - ((age - 1.9) / 0.7).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                let tw = (msg.chars().count() as f32 * 9.5 + 34.0).clamp(150.0, 380.0);
                let tx = w - tw - 20.0;
                let ty = 60.0;
                rects.push(UiRect {
                    rect: [tx, ty, tw, 30.0],
                    clip: full_clip,
                    fill: [pal.panel_bg[0], pal.panel_bg[1], pal.panel_bg[2], 0.92 * a],
                    border: [pal.primary[0], pal.primary[1], pal.primary[2], 0.9 * a],
                    params: [7.0, 1.4, 0.5, 10.0],
                });
                labels.push(UiLabel {
                    text: msg.clone(),
                    x: tx + 12.0,
                    y: ty + 7.0,
                    width: tw - 24.0,
                    size: 12.5,
                    color: pal.primary_u8((245.0 * a) as u8),
                    bold: true,
                    align: UiAlign::Center,
                    clip: full_clip_i,
                });
            } else {
                self.toast = None;
            }
        }

        (rects, labels)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_top_bar(
        &mut self,
        ctx: &UiContext,
        pal: &Palette,
        w: f32,
        _h: f32,
        alpha: f32,
        clip: [f32; 4],
        clip_i: [i32; 4],
        rects: &mut Vec<UiRect>,
        labels: &mut Vec<UiLabel>,
    ) {
        let bar = [16.0, 10.0, w - 32.0, 42.0];
        rects.push(UiRect {
            rect: bar,
            clip,
            fill: scale_a(pal.panel_bg, alpha * 0.94),
            border: [pal.primary[0], pal.primary[1], pal.primary[2], 0.42 * alpha],
            params: [10.0, 1.2, 0.45, 6.0],
        });

        // 左端アクセントバー + ブランドロゴ
        rects.push(UiRect {
            rect: [bar[0] + 10.0, bar[1] + 9.0, 4.0, 24.0],
            clip,
            fill: [pal.primary[0], pal.primary[1], pal.primary[2], 0.95 * alpha],
            border: [pal.primary[0], pal.primary[1], pal.primary[2], 0.8 * alpha],
            params: [0.0, 0.0, 0.0, 8.0],
        });
        labels.push(UiLabel {
            text: "LUCID // NEURAL DECK".into(),
            x: bar[0] + 22.0,
            y: bar[1] + 12.0,
            width: 210.0,
            size: 14.5,
            color: pal.primary_u8((250.0 * alpha) as u8),
            bold: true,
            align: UiAlign::Left,
            clip: clip_i,
        });

        // ビュー切替タブ 3 つ
        let tabs = [
            ("01 DECK", ViewMode::Deck),
            ("02 STAGE", ViewMode::Stage),
            ("03 CONFIG", ViewMode::Config),
        ];
        let mut tx = bar[0] + 236.0;
        let tab_w = 104.0;
        for (lbl, vm) in tabs {
            let r = [tx, bar[1] + 6.0, tab_w, 30.0];
            let active = self.view == vm;
            let hov = self.hovered(r, clip);
            self.push_button(
                r,
                clip,
                clip_i,
                lbl,
                12.5,
                active,
                hov,
                alpha,
                pal.primary,
                pal,
                UiAction::SwitchView(vm),
                rects,
                labels,
            );
            tx += tab_w + 8.0;
        }

        // 右側: 現在のテーマ・モードのステータス + [+ FOLDER] + [OPEN]
        let btn_open = [bar[0] + bar[2] - 102.0, bar[1] + 6.0, 92.0, 30.0];
        let btn_folder = [btn_open[0] - 114.0, bar[1] + 6.0, 106.0, 30.0];
        self.push_button(
            btn_folder,
            clip,
            clip_i,
            "+ FOLDER",
            12.0,
            ctx.library_folder.is_none(),
            self.hovered(btn_folder, clip),
            alpha,
            pal.secondary,
            pal,
            UiAction::PickFolder,
            rects,
            labels,
        );
        self.push_button(
            btn_open,
            clip,
            clip_i,
            "OPEN FILE",
            12.0,
            false,
            self.hovered(btn_open, clip),
            alpha,
            pal.primary,
            pal,
            UiAction::OpenFile,
            rects,
            labels,
        );

        let chip_right = btn_folder[0] - 14.0;
        if chip_right > tx + 110.0 {
            let badge_txt = format!("{} · {} · FX:{}", ctx.mode.label(), ctx.theme.label(), ctx.fx.label());
            labels.push(UiLabel {
                text: badge_txt,
                x: tx + 8.0,
                y: bar[1] + 14.0,
                width: (chip_right - tx - 8.0).max(40.0),
                size: 11.5,
                color: with_a(pal.text_dim, (205.0 * alpha) as u8),
                bold: false,
                align: UiAlign::Right,
                clip: clip_i,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_bottom_dock(
        &mut self,
        ctx: &UiContext,
        pal: &Palette,
        w: f32,
        h: f32,
        alpha: f32,
        clip: [f32; 4],
        clip_i: [i32; 4],
        rects: &mut Vec<UiRect>,
        labels: &mut Vec<UiLabel>,
    ) {
        let dock = [16.0, h - 84.0, w - 32.0, 74.0];
        rects.push(UiRect {
            rect: dock,
            clip,
            fill: scale_a(pal.panel_bg, alpha * 0.95),
            border: [pal.primary[0], pal.primary[1], pal.primary[2], 0.45 * alpha],
            params: [10.0, 1.2, 0.45, 7.0],
        });

        // 上段: インタラクティブ先読みネオンシークバー
        let sb_x = dock[0] + 18.0;
        let sb_w = dock[2] - 36.0;
        let sb_y = dock[1] + 10.0;
        let sb_hit = [sb_x, sb_y - 5.0, sb_w, 18.0];
        self.seek_bar_rect = [sb_x, sb_y, sb_w, 6.0];
        self.hits.push(HitBox { rect: sb_hit, clip, kind: HitKind::Drag(DragTarget::Seek) });

        // シーク背景トラック
        rects.push(UiRect {
            rect: [sb_x, sb_y, sb_w, 6.0],
            clip,
            fill: [0.10, 0.14, 0.24, 0.85 * alpha],
            border: [pal.primary[0], pal.primary[1], pal.primary[2], 0.22 * alpha],
            params: [2.0, 0.8, 0.0, 0.0],
        });

        // 曲構造セクション先読み色帯 (Climax=セカンダリ, Build=ゴールド, その他=プライマリ薄)
        if let Some(score) = ctx.current_score {
            let dur = score.music.duration.max(0.01);
            for sec in &score.music.sections {
                let x0 = sb_x + (sec.start / dur).clamp(0.0, 1.0) as f32 * sb_w;
                let x1 = sb_x + (sec.end / dur).clamp(0.0, 1.0) as f32 * sb_w;
                if x1 - x0 < 1.5 {
                    continue;
                }
                let col = match sec.kind {
                    SectionKind::Climax => [pal.secondary[0], pal.secondary[1], pal.secondary[2], 0.45 * alpha],
                    SectionKind::Build => [pal.gold[0], pal.gold[1], pal.gold[2], 0.36 * alpha],
                    _ => [pal.primary[0], pal.primary[1], pal.primary[2], 0.16 * alpha],
                };
                rects.push(UiRect {
                    rect: [x0, sb_y + 1.0, (x1 - x0 - 1.0).max(1.0), 4.0],
                    clip,
                    fill: col,
                    border: [0.0; 4],
                    params: [0.0, 0.0, 0.0, 0.0],
                });
            }
        }

        let prog = if ctx.song_duration > 0.01 { (ctx.song_t / ctx.song_duration).clamp(0.0, 1.0) as f32 } else { 0.0 };
        if prog > 0.001 {
            rects.push(UiRect {
                rect: [sb_x, sb_y, sb_w * prog, 6.0],
                clip,
                fill: [pal.primary[0], pal.primary[1], pal.primary[2], 0.92 * alpha],
                border: [pal.primary[0], pal.primary[1], pal.primary[2], 0.95 * alpha],
                params: [2.0, 0.8, 0.0, 6.0],
            });
        }
        let knob_x = sb_x + sb_w * prog;
        let sb_hov = self.hovered(sb_hit, clip) || self.dragging == Some(DragTarget::Seek);
        let ks = if sb_hov { 14.0 } else { 10.0 };
        rects.push(UiRect {
            rect: [knob_x - ks * 0.5, sb_y + 3.0 - ks * 0.5, ks, ks],
            clip,
            fill: [1.0, 1.0, 1.0, 0.96 * alpha],
            border: [pal.secondary[0], pal.secondary[1], pal.secondary[2], 0.95 * alpha],
            params: [3.0, 1.4, 0.0, 8.0],
        });

        // 下段: 左 (曲名・時間) / 中央 (再生ボタン群) / 右 (音量スライダー + ビュー切替)
        let row_y = dock[1] + 24.0;
        let left_w = (dock[2] * 0.30).clamp(160.0, 360.0);
        let (title, sub) = current_track_display(ctx);
        labels.push(UiLabel {
            text: truncate_px(&title, left_w - 10.0, 13.5),
            x: dock[0] + 18.0,
            y: row_y + 2.0,
            width: left_w,
            size: 13.5,
            color: with_a(pal.text_hi, (245.0 * alpha) as u8),
            bold: true,
            align: UiAlign::Left,
            clip: clip_i,
        });
        let time_str = if ctx.song_duration > 0.0 {
            format!("{} / {}  ·  {}", mmss(ctx.song_t), mmss(ctx.song_duration), sub)
        } else {
            sub
        };
        labels.push(UiLabel {
            text: truncate_px(&time_str, left_w - 6.0, 11.5),
            x: dock[0] + 18.0,
            y: row_y + 21.0,
            width: left_w,
            size: 11.5,
            color: with_a(pal.text_mid, (210.0 * alpha) as u8),
            bold: false,
            align: UiAlign::Left,
            clip: clip_i,
        });

        // 中央: [SHF] [|<] [▶/❚❚] [>|] [RPT]
        let cx = dock[0] + dock[2] * 0.5;
        let play_r = [cx - 32.0, row_y + 3.0, 64.0, 34.0];
        let prev_r = [play_r[0] - 48.0, row_y + 6.0, 40.0, 28.0];
        let next_r = [play_r[0] + play_r[2] + 8.0, row_y + 6.0, 40.0, 28.0];
        let shf_r = [prev_r[0] - 58.0, row_y + 7.0, 50.0, 26.0];
        let rpt_r = [next_r[0] + next_r[2] + 8.0, row_y + 7.0, 66.0, 26.0];

        self.push_button(
            shf_r,
            clip,
            clip_i,
            "SHF",
            11.0,
            ctx.shuffle,
            self.hovered(shf_r, clip),
            alpha,
            pal.secondary,
            pal,
            UiAction::ToggleShuffle,
            rects,
            labels,
        );
        self.push_button(
            prev_r,
            clip,
            clip_i,
            "|<",
            12.5,
            false,
            self.hovered(prev_r, clip),
            alpha,
            pal.primary,
            pal,
            UiAction::PrevTrack,
            rects,
            labels,
        );
        self.push_button(
            play_r,
            clip,
            clip_i,
            if ctx.playing { "❚❚" } else { "▶" },
            15.5,
            ctx.playing,
            self.hovered(play_r, clip),
            alpha,
            pal.primary,
            pal,
            UiAction::TogglePlay,
            rects,
            labels,
        );
        self.push_button(
            next_r,
            clip,
            clip_i,
            ">|",
            12.5,
            false,
            self.hovered(next_r, clip),
            alpha,
            pal.primary,
            pal,
            UiAction::NextTrack,
            rects,
            labels,
        );
        let rpt_lbl = format!("RPT:{}", ctx.repeat.label());
        self.push_button(
            rpt_r,
            clip,
            clip_i,
            &rpt_lbl,
            10.5,
            ctx.repeat != RepeatMode::Off,
            self.hovered(rpt_r, clip),
            alpha,
            pal.secondary,
            pal,
            UiAction::CycleRepeat,
            rects,
            labels,
        );

        // 右側: ミュートボタン + ネオン音量スライダー + パーセント表示 + ステージ切替ボタン
        let right_edge = dock[0] + dock[2] - 16.0;
        let stage_btn = [right_edge - 82.0, row_y + 6.0, 82.0, 28.0];
        let (sv_lbl, sv_target) = if self.view == ViewMode::Stage {
            ("DECK", ViewMode::Deck)
        } else {
            ("STAGE", ViewMode::Stage)
        };
        self.push_button(
            stage_btn,
            clip,
            clip_i,
            sv_lbl,
            11.5,
            self.view == ViewMode::Stage,
            self.hovered(stage_btn, clip),
            alpha,
            pal.secondary,
            pal,
            UiAction::SwitchView(sv_target),
            rects,
            labels,
        );

        let vol_pct_w = 42.0;
        let vol_pct_x = stage_btn[0] - vol_pct_w - 8.0;
        let vol_bar_w = (dock[2] * 0.13).clamp(90.0, 155.0);
        let vol_bar_x = vol_pct_x - vol_bar_w - 6.0;
        let mute_btn = [vol_bar_x - 48.0, row_y + 7.0, 42.0, 26.0];

        let eff_vol = if ctx.muted { 0.0 } else { ctx.volume };
        self.push_button(
            mute_btn,
            clip,
            clip_i,
            if ctx.muted || ctx.volume <= 0.001 { "MUTE" } else { "VOL" },
            10.5,
            ctx.muted,
            self.hovered(mute_btn, clip),
            alpha,
            if ctx.muted { pal.secondary } else { pal.primary },
            pal,
            UiAction::ToggleMute,
            rects,
            labels,
        );

        let vol_r = [vol_bar_x, row_y + 12.0, vol_bar_w, 16.0];
        self.dock_vol_rect = vol_r;
        self.draw_segmented_slider(
            vol_r,
            clip,
            (eff_vol / 1.5).clamp(0.0, 1.0),
            15,
            alpha,
            pal.primary,
            pal.secondary,
            DragTarget::DockVolume,
            rects,
        );

        labels.push(UiLabel {
            text: format!("{:.0}%", eff_vol * 100.0),
            x: vol_pct_x,
            y: row_y + 13.0,
            width: vol_pct_w,
            size: 11.5,
            color: pal.primary_u8((235.0 * alpha) as u8),
            bold: true,
            align: UiAlign::Right,
            clip: clip_i,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn build_deck(
        &mut self,
        ctx: &UiContext,
        pal: &Palette,
        w: f32,
        h: f32,
        clip: [f32; 4],
        clip_i: [i32; 4],
        rects: &mut Vec<UiRect>,
        labels: &mut Vec<UiLabel>,
    ) {
        let top_y = 62.0;
        let bot_y = h - 94.0;
        let avail_h = (bot_y - top_y).max(180.0);
        let gap = 14.0;
        let left_w = ((w - 32.0 - gap) * 0.56).clamp(320.0, 780.0);
        let right_x = 16.0 + left_w + gap;
        let right_w = (w - 16.0 - right_x).max(240.0);

        // === 左パネル: NEURAL LIBRARY ===
        let lib_panel = [16.0, top_y, left_w, avail_h];
        rects.push(UiRect {
            rect: lib_panel,
            clip,
            fill: pal.panel_bg,
            border: [pal.primary[0], pal.primary[1], pal.primary[2], 0.45],
            params: [12.0, 1.3, 0.5, 7.0],
        });

        // ヘッダー行
        labels.push(UiLabel {
            text: "// NEURAL LIBRARY".into(),
            x: lib_panel[0] + 16.0,
            y: lib_panel[1] + 12.0,
            width: 210.0,
            size: 14.0,
            color: pal.primary_u8(245),
            bold: true,
            align: UiAlign::Left,
            clip: clip_i,
        });

        let filtered: Vec<&LibraryTrack> = ctx.tracks.iter().filter(|t| t.matches_query(&self.search)).collect();
        let count_txt = if ctx.scanning {
            "SCANNING FOLDER...".into()
        } else if ctx.library_folder.is_none() {
            "NO FOLDER MOUNTED".into()
        } else if ctx.lyrics_only && ctx.hidden_without_lyrics > 0 {
            format!("{} TRACKS · {} LYRICS-LESS HIDDEN", filtered.len(), ctx.hidden_without_lyrics)
        } else {
            format!("{} / {} TRACKS", filtered.len(), ctx.total_audio)
        };
        labels.push(UiLabel {
            text: count_txt,
            x: lib_panel[0] + 220.0,
            y: lib_panel[1] + 13.0,
            width: (lib_panel[2] - 236.0).max(60.0),
            size: 11.5,
            color: pal.text_mid,
            bold: false,
            align: UiAlign::Right,
            clip: clip_i,
        });

        // ツールバー行: フォルダパス + [RESCAN] + [LYRICS ONLY: ON/OFF]
        let tb_y = lib_panel[1] + 38.0;
        let lyr_btn_w = 132.0;
        let rescan_w = 72.0;
        let lyr_r = [lib_panel[0] + lib_panel[2] - 14.0 - lyr_btn_w, tb_y, lyr_btn_w, 28.0];
        let rescan_r = [lyr_r[0] - 8.0 - rescan_w, tb_y, rescan_w, 28.0];
        let folder_w = (rescan_r[0] - (lib_panel[0] + 14.0) - 8.0).max(80.0);
        let folder_r = [lib_panel[0] + 14.0, tb_y, folder_w, 28.0];

        let folder_txt = ctx
            .library_folder
            .map(|p| shorten_path(p, folder_w - 20.0))
            .unwrap_or_else(|| "クリックして音楽フォルダを選択…".into());
        self.push_button(
            folder_r,
            clip,
            clip_i,
            &folder_txt,
            11.5,
            false,
            self.hovered(folder_r, clip),
            1.0,
            pal.primary,
            pal,
            UiAction::PickFolder,
            rects,
            labels,
        );
        self.push_button(
            rescan_r,
            clip,
            clip_i,
            "RESCAN",
            11.0,
            ctx.scanning,
            self.hovered(rescan_r, clip),
            1.0,
            pal.primary,
            pal,
            UiAction::RescanLibrary,
            rects,
            labels,
        );
        self.push_button(
            lyr_r,
            clip,
            clip_i,
            if ctx.lyrics_only { "LYRICS ONLY: ON" } else { "ALL AUDIO: ON" },
            11.0,
            ctx.lyrics_only,
            self.hovered(lyr_r, clip),
            1.0,
            if ctx.lyrics_only { pal.primary } else { pal.gold },
            pal,
            UiAction::ToggleLyricsOnly,
            rects,
            labels,
        );

        // 検索ボックス行
        let sr_y = tb_y + 36.0;
        let has_q = !self.search.is_empty();
        let clr_w = if has_q { 30.0 } else { 0.0 };
        let sr_r = [lib_panel[0] + 14.0, sr_y, lib_panel[2] - 28.0 - clr_w - if has_q { 6.0 } else { 0.0 }, 28.0];
        let sr_hov = self.hovered(sr_r, clip);
        let sr_border = if self.search_focused {
            [pal.primary[0], pal.primary[1], pal.primary[2], 0.95]
        } else if sr_hov {
            [pal.primary[0], pal.primary[1], pal.primary[2], 0.55]
        } else {
            [pal.primary[0], pal.primary[1], pal.primary[2], 0.28]
        };
        rects.push(UiRect {
            rect: sr_r,
            clip,
            fill: [0.02, 0.04, 0.09, 0.85],
            border: sr_border,
            params: [6.0, if self.search_focused { 1.5 } else { 1.0 }, 0.25, if self.search_focused { 7.0 } else { 0.0 }],
        });
        self.hits.push(HitBox { rect: sr_r, clip, kind: HitKind::Action(UiAction::FocusSearch(true)) });

        let blink = if self.search_focused && ((ctx.time * 2.2) as i32 % 2 == 0) { "_" } else { "" };
        let sr_label = if self.search.is_empty() && !self.search_focused {
            "SEARCH  //  曲名・アーティスト・LRC で絞り込み ( / キー )".into()
        } else {
            format!("SEARCH > {}{blink}", self.search)
        };
        labels.push(UiLabel {
            text: sr_label,
            x: sr_r[0] + 10.0,
            y: sr_r[1] + 7.0,
            width: sr_r[2] - 20.0,
            size: 12.0,
            color: if self.search.is_empty() && !self.search_focused { pal.text_dim } else { pal.text_hi },
            bold: false,
            align: UiAlign::Left,
            clip: clip_i,
        });
        if has_q {
            let clr_r = [sr_r[0] + sr_r[2] + 6.0, sr_y, 30.0, 28.0];
            self.push_button(
                clr_r,
                clip,
                clip_i,
                "×",
                13.0,
                false,
                self.hovered(clr_r, clip),
                1.0,
                pal.secondary,
                pal,
                UiAction::ClearSearch,
                rects,
                labels,
            );
        }

        // トラック一覧領域
        let list_y = sr_y + 38.0;
        let list_h = (lib_panel[1] + lib_panel[3] - list_y - 12.0).max(60.0);
        let list_w = lib_panel[2] - 28.0;
        let list_rect = [lib_panel[0] + 14.0, list_y, list_w, list_h];
        self.list_area_rect = list_rect;
        let list_clip = [list_rect[0], list_rect[1], list_rect[0] + list_rect[2], list_rect[1] + list_rect[3]];
        let list_clip_i = [list_clip[0] as i32, list_clip[1] as i32, list_clip[2] as i32, list_clip[3] as i32];

        let row_h = 54.0;
        let row_pitch = 60.0;
        let total_content_h = filtered.len() as f32 * row_pitch;
        self.max_scroll = (total_content_h - list_h + 8.0).max(0.0);
        self.target_scroll = self.target_scroll.clamp(0.0, self.max_scroll);
        self.scroll = self.scroll.clamp(0.0, self.max_scroll);

        if ctx.library_folder.is_none() {
            // 初回フォルダ未選択時のサイバーマウント案内
            let cy = list_y + list_h * 0.24;
            labels.push(UiLabel {
                text: "NO MUSIC DIRECTORY MOUNTED".into(),
                x: list_rect[0] + 16.0,
                y: cy,
                width: list_w - 32.0,
                size: 16.0,
                color: pal.primary_u8(245),
                bold: true,
                align: UiAlign::Center,
                clip: list_clip_i,
            });
            labels.push(UiLabel {
                text: "音楽フォルダを選択すると、同名の .lrc / .txt 歌詞がある楽曲を\n自動検出してサイバーライブラリを構築します (フォルダの D&D も対応)".into(),
                x: list_rect[0] + 20.0,
                y: cy + 30.0,
                width: list_w - 40.0,
                size: 12.5,
                color: pal.text_mid,
                bold: false,
                align: UiAlign::Center,
                clip: list_clip_i,
            });
            let bw = 246.0;
            let b1 = [list_rect[0] + (list_w - bw) * 0.5, cy + 84.0, bw, 40.0];
            self.push_button(
                b1,
                list_clip,
                list_clip_i,
                "+ SELECT MUSIC FOLDER",
                13.5,
                true,
                self.hovered(b1, list_clip),
                1.0,
                pal.primary,
                pal,
                UiAction::PickFolder,
                rects,
                labels,
            );
            let b2 = [list_rect[0] + (list_w - 190.0) * 0.5, cy + 136.0, 190.0, 32.0];
            self.push_button(
                b2,
                list_clip,
                list_clip_i,
                "OPEN SINGLE TRACK",
                12.0,
                false,
                self.hovered(b2, list_clip),
                1.0,
                pal.secondary,
                pal,
                UiAction::OpenFile,
                rects,
                labels,
            );
        } else if let Some(err) = ctx.scan_error {
            labels.push(UiLabel {
                text: format!("// SCAN ERROR\n{err}"),
                x: list_rect[0] + 16.0,
                y: list_y + list_h * 0.35,
                width: list_w - 32.0,
                size: 13.0,
                color: pal.secondary_u8(240),
                bold: true,
                align: UiAlign::Center,
                clip: list_clip_i,
            });
        } else if filtered.is_empty() {
            let cy = list_y + list_h * 0.28;
            let msg = if ctx.scanning {
                "フォルダをスキャンしています…".into()
            } else if !self.search.is_empty() {
                format!("「{}」に一致する曲が見つかりません", self.search)
            } else if ctx.lyrics_only && ctx.hidden_without_lyrics > 0 {
                format!(
                    "歌詞ファイル (.lrc / .txt) 付きの曲が見つかりません\n(歌詞なしの音声ファイルが {} 曲あります)",
                    ctx.hidden_without_lyrics
                )
            } else {
                "このフォルダに対応音声ファイルが見つかりませんでした".into()
            };
            labels.push(UiLabel {
                text: msg,
                x: list_rect[0] + 16.0,
                y: cy,
                width: list_w - 32.0,
                size: 13.0,
                color: pal.text_mid,
                bold: false,
                align: UiAlign::Center,
                clip: list_clip_i,
            });
            if ctx.lyrics_only && ctx.hidden_without_lyrics > 0 && self.search.is_empty() {
                let bw = 240.0;
                let btn = [list_rect[0] + (list_w - bw) * 0.5, cy + 56.0, bw, 36.0];
                self.push_button(
                    btn,
                    list_clip,
                    list_clip_i,
                    "SHOW ALL AUDIO FILES",
                    12.5,
                    true,
                    self.hovered(btn, list_clip),
                    1.0,
                    pal.gold,
                    pal,
                    UiAction::ToggleLyricsOnly,
                    rects,
                    labels,
                );
            }
        } else {
            let has_sb = self.max_scroll > 1.0;
            let card_w = list_w - if has_sb { 14.0 } else { 0.0 };
            for (idx, tr) in filtered.iter().enumerate() {
                let y = list_y + idx as f32 * row_pitch - self.scroll;
                if y + row_h < list_y - 4.0 || y > list_y + list_h + 4.0 {
                    continue;
                }
                let card = [list_rect[0], y, card_w, row_h];
                let is_curr = ctx.current_path.is_some_and(|p| p == tr.path.as_path());
                let hov = self.hovered(card, list_clip);
                let fill = if is_curr {
                    pal.card_active
                } else if hov {
                    pal.card_hover
                } else {
                    pal.card_bg
                };
                let border = if is_curr {
                    [pal.primary[0], pal.primary[1], pal.primary[2], 0.92]
                } else if hov {
                    [pal.primary[0], pal.primary[1], pal.primary[2], 0.62]
                } else {
                    [pal.primary[0], pal.primary[1], pal.primary[2], 0.20]
                };
                rects.push(UiRect {
                    rect: card,
                    clip: list_clip,
                    fill,
                    border,
                    params: [8.0, if is_curr { 1.5 } else { 1.0 }, if is_curr || hov { 0.45 } else { 0.2 }, if is_curr { 8.0 } else { 0.0 }],
                });
                self.hits.push(HitBox {
                    rect: card,
                    clip: list_clip,
                    kind: HitKind::Action(UiAction::PlayTrack(tr.path.clone())),
                });

                // 左端インジケータ: 再生中はライブ 3 本スペクトルバー、通常は連番
                if is_curr {
                    rects.push(UiRect {
                        rect: [card[0] + 1.0, card[1] + 6.0, 3.5, card[3] - 12.0],
                        clip: list_clip,
                        fill: [pal.secondary[0], pal.secondary[1], pal.secondary[2], 0.95],
                        border: [pal.secondary[0], pal.secondary[1], pal.secondary[2], 0.9],
                        params: [0.0, 0.0, 0.0, 6.0],
                    });
                    for k in 0..3 {
                        let s = if ctx.playing {
                            (ctx.spectrum[4 + k * 7] * 0.8 + 0.2 + 0.15 * (ctx.time * 8.0 + k as f32 * 1.9).sin().abs()).clamp(0.18, 1.0)
                        } else {
                            0.28 + 0.12 * k as f32
                        };
                        let bh = 22.0 * s;
                        rects.push(UiRect {
                            rect: [card[0] + 14.0 + k as f32 * 6.0, card[1] + 38.0 - bh, 4.0, bh],
                            clip: list_clip,
                            fill: [pal.primary[0], pal.primary[1], pal.primary[2], 0.95],
                            border: [0.0; 4],
                            params: [0.0, 0.0, 0.0, 4.0],
                        });
                    }
                } else {
                    labels.push(UiLabel {
                        text: format!("{:02}", idx + 1),
                        x: card[0] + 10.0,
                        y: card[1] + 19.0,
                        width: 28.0,
                        size: 12.0,
                        color: if hov { pal.primary_u8(235) } else { pal.text_dim },
                        bold: true,
                        align: UiAlign::Center,
                        clip: list_clip_i,
                    });
                }

                // 右端: 時間 + 歌詞バッジ ([LRC]/[TXT]/[AUDIO]) + キャッシュ光点
                let dur_w = 46.0;
                let dur_x = card[0] + card[2] - dur_w - 10.0;
                let badge_w = 46.0;
                let badge_x = dur_x - badge_w - 8.0;
                let badge_col = match tr.lyrics {
                    LyricsKind::Lrc => pal.primary,
                    LyricsKind::Txt => pal.gold,
                    LyricsKind::None => [0.55, 0.62, 0.72],
                };
                rects.push(UiRect {
                    rect: [badge_x, card[1] + 16.0, badge_w, 21.0],
                    clip: list_clip,
                    fill: [badge_col[0] * 0.16, badge_col[1] * 0.16, badge_col[2] * 0.16, 0.85],
                    border: [badge_col[0], badge_col[1], badge_col[2], 0.75],
                    params: [4.0, 1.0, 0.0, 3.0],
                });
                labels.push(UiLabel {
                    text: tr.lyrics.badge().into(),
                    x: badge_x,
                    y: card[1] + 20.0,
                    width: badge_w,
                    size: 10.5,
                    color: [f2u(badge_col[0]), f2u(badge_col[1]), f2u(badge_col[2]), 245],
                    bold: true,
                    align: UiAlign::Center,
                    clip: list_clip_i,
                });
                if tr.cached {
                    rects.push(UiRect {
                        rect: [badge_x - 11.0, card[1] + 24.0, 5.0, 5.0],
                        clip: list_clip,
                        fill: [pal.secondary[0], pal.secondary[1], pal.secondary[2], 0.9],
                        border: [pal.secondary[0], pal.secondary[1], pal.secondary[2], 0.9],
                        params: [1.0, 0.5, 0.0, 4.0],
                    });
                }
                labels.push(UiLabel {
                    text: tr.duration.map(mmss).unwrap_or_else(|| "--:--".into()),
                    x: dur_x,
                    y: card[1] + 19.0,
                    width: dur_w,
                    size: 12.0,
                    color: pal.text_mid,
                    bold: false,
                    align: UiAlign::Right,
                    clip: list_clip_i,
                });

                // 中央テキスト: 曲名 & アーティスト
                let text_x = card[0] + 44.0;
                let text_w = (badge_x - text_x - 16.0).max(80.0);
                labels.push(UiLabel {
                    text: truncate_px(&tr.title, text_w, 14.0),
                    x: text_x,
                    y: card[1] + 8.0,
                    width: text_w,
                    size: 14.0,
                    color: if is_curr { pal.primary_u8(255) } else { pal.text_hi },
                    bold: true,
                    align: UiAlign::Left,
                    clip: list_clip_i,
                });
                let sub = if tr.subdir.is_empty() {
                    if tr.lyric_lines > 0 {
                        format!("{}  ·  {}L", tr.artist, tr.lyric_lines)
                    } else {
                        tr.artist.clone()
                    }
                } else {
                    format!("{}  ·  /{}", tr.artist, tr.subdir)
                };
                labels.push(UiLabel {
                    text: truncate_px(&sub, text_w, 11.5),
                    x: text_x,
                    y: card[1] + 29.0,
                    width: text_w,
                    size: 11.5,
                    color: pal.text_dim,
                    bold: false,
                    align: UiAlign::Left,
                    clip: list_clip_i,
                });
            }

            // スクロールバー
            if has_sb {
                let sb_r = [list_rect[0] + list_w - 8.0, list_y, 8.0, list_h];
                self.scrollbar_rect = sb_r;
                self.hits.push(HitBox { rect: [sb_r[0] - 4.0, sb_r[1], 16.0, sb_r[3]], clip: list_clip, kind: HitKind::Drag(DragTarget::Scrollbar) });
                rects.push(UiRect {
                    rect: sb_r,
                    clip: list_clip,
                    fill: [0.06, 0.10, 0.18, 0.65],
                    border: [pal.primary[0], pal.primary[1], pal.primary[2], 0.25],
                    params: [2.0, 0.8, 0.0, 0.0],
                });
                let thumb_h = ((list_h / total_content_h) * list_h).clamp(28.0, list_h);
                let frac = (self.scroll / self.max_scroll).clamp(0.0, 1.0);
                let thumb_y = list_y + frac * (list_h - thumb_h);
                rects.push(UiRect {
                    rect: [sb_r[0] + 1.0, thumb_y, 6.0, thumb_h],
                    clip: list_clip,
                    fill: [pal.primary[0], pal.primary[1], pal.primary[2], 0.85],
                    border: [pal.primary[0], pal.primary[1], pal.primary[2], 0.9],
                    params: [2.0, 0.6, 0.0, 5.0],
                });
            }
        }

        // === 右パネル: LIVE STAGE VIEWPORT + TELEMETRY + QUICK CONTROLS ===
        let vp_h = (avail_h * 0.50).clamp(140.0, 360.0);
        let quick_h = 84.0;
        let tele_h = (avail_h - vp_h - quick_h - 20.0).max(100.0);

        // 1) 透過ライブ・ビジュアライザー窓 (背後の 3D ワイヤーがここへ投影される！)
        let vp = [right_x, top_y, right_w, vp_h];
        let vp_cx_ndc = ((vp[0] + vp[2] * 0.5) / w) * 2.0 - 1.0;
        let vp_cy_ndc = 1.0 - ((vp[1] + vp[3] * 0.46) / h) * 2.0;
        let vp_scale = (vp[3] / h * 0.72).clamp(0.26, 0.44);
        self.deck_viewport_ndc = ([vp_cx_ndc, vp_cy_ndc], vp_scale);

        let vp_hov = self.hovered(vp, clip);
        rects.push(UiRect {
            rect: vp,
            clip,
            fill: [pal.panel_bg[0], pal.panel_bg[1], pal.panel_bg[2], if vp_hov { 0.14 } else { 0.08 }],
            border: [pal.primary[0], pal.primary[1], pal.primary[2], if vp_hov { 0.95 } else { 0.65 }],
            params: [10.0, if vp_hov { 2.0 } else { 1.5 }, -1.0, 0.0],
        });
        self.hits.push(HitBox { rect: vp, clip, kind: HitKind::Action(UiAction::SwitchView(ViewMode::Stage)) });

        labels.push(UiLabel {
            text: if vp_hov { "LIVE HOLOGRAM  //  CLICK TO ENTER STAGE" } else { "LIVE STAGE VIEWPORT" }.into(),
            x: vp[0] + 14.0,
            y: vp[1] + 10.0,
            width: vp[2] - 28.0,
            size: 11.5,
            color: pal.primary_u8(if vp_hov { 250 } else { 195 }),
            bold: true,
            align: UiAlign::Left,
            clip: clip_i,
        });
        if let Some(line) = ctx.current_lyric_line {
            // 窓の下部にライブ歌詞 1 行プレビュー
            let ly_bg = [vp[0] + 12.0, vp[1] + vp[3] - 38.0, vp[2] - 24.0, 28.0];
            rects.push(UiRect {
                rect: ly_bg,
                clip,
                fill: [0.02, 0.04, 0.09, 0.68],
                border: [pal.secondary[0], pal.secondary[1], pal.secondary[2], 0.45],
                params: [6.0, 1.0, 0.3, 4.0],
            });
            labels.push(UiLabel {
                text: truncate_px(line, ly_bg[2] - 18.0, 13.0),
                x: ly_bg[0] + 9.0,
                y: ly_bg[1] + 6.0,
                width: ly_bg[2] - 18.0,
                size: 13.0,
                color: pal.text_hi,
                bold: true,
                align: UiAlign::Center,
                clip: clip_i,
            });
        } else if let Some(msg) = ctx.status_msg {
            labels.push(UiLabel {
                text: msg.replace('\n', " · "),
                x: vp[0] + 16.0,
                y: vp[1] + vp[3] - 32.0,
                width: vp[2] - 32.0,
                size: 11.5,
                color: pal.gold_u8(230),
                bold: true,
                align: UiAlign::Center,
                clip: clip_i,
            });
        }

        // 2) NOW PLAYING テレメトリカード
        let tele = [right_x, vp[1] + vp[3] + 10.0, right_w, tele_h];
        rects.push(UiRect {
            rect: tele,
            clip,
            fill: pal.panel_bg,
            border: [pal.primary[0], pal.primary[1], pal.primary[2], 0.38],
            params: [10.0, 1.1, 0.45, 5.0],
        });
        let (now_title, now_sub) = current_track_display(ctx);
        labels.push(UiLabel {
            text: truncate_px(&now_title, tele[2] - 28.0, 15.5),
            x: tele[0] + 14.0,
            y: tele[1] + 11.0,
            width: tele[2] - 28.0,
            size: 15.5,
            color: pal.text_hi,
            bold: true,
            align: UiAlign::Left,
            clip: clip_i,
        });
        labels.push(UiLabel {
            text: truncate_px(&now_sub, tele[2] - 28.0, 11.5),
            x: tele[0] + 14.0,
            y: tele[1] + 32.0,
            width: tele[2] - 28.0,
            size: 11.5,
            color: pal.text_mid,
            bold: false,
            align: UiAlign::Left,
            clip: clip_i,
        });

        // 音楽解析サマリ行 (BPM / KEY / 進行 / 歌詞解析)
        let meta_line = if let Some(sc) = ctx.current_score {
            let m = &sc.music;
            let bpm = if m.bpm > 0.0 { format!("{:.0} BPM ({}/4)", m.bpm, m.beats_per_bar.max(1)) } else { "NO BPM".into() };
            let prog = if m.summary.progressions.is_empty() {
                String::new()
            } else {
                format!(" · {}", m.summary.progressions[0])
            };
            let chord = sc.chord_at(ctx.song_t).map(|(_, c)| format!(" · {}", c.name())).unwrap_or_default();
            format!("KEY {} · {bpm}{chord}{prog}", m.key.name())
        } else if ctx.loading {
            "SIGNAL ANALYZING...".into()
        } else {
            "READY // SELECT TRACK FROM LIBRARY OR DROP AUDIO".into()
        };
        labels.push(UiLabel {
            text: truncate_px(&meta_line, tele[2] - 28.0, 11.5),
            x: tele[0] + 14.0,
            y: tele[1] + 53.0,
            width: tele[2] - 28.0,
            size: 11.5,
            color: pal.primary_u8(230),
            bold: true,
            align: UiAlign::Left,
            clip: clip_i,
        });

        // リアルタイム GPU テレメトリバー 4 本 (TENS / VOCAL / PERC / NOISE)
        let bars_y = tele[1] + 78.0;
        if bars_y + 24.0 < tele[1] + tele[3] {
            let metrics = [
                ("TENS", ctx.globals.cyber[3], pal.secondary),
                ("VOCAL", ctx.globals.cyber[2], pal.primary),
                ("PERC", ctx.globals.cyber[1], pal.gold),
                ("NOISE", ctx.globals.cyber[0], [0.72, 0.56, 1.0]),
            ];
            let cell_w = (tele[2] - 28.0 - 24.0) / 4.0;
            for (i, (name, val, col)) in metrics.iter().enumerate() {
                let bx = tele[0] + 14.0 + i as f32 * (cell_w + 8.0);
                labels.push(UiLabel {
                    text: format!("{name} {:>3.0}%", val.clamp(0.0, 1.0) * 100.0),
                    x: bx,
                    y: bars_y,
                    width: cell_w,
                    size: 10.0,
                    color: pal.text_dim,
                    bold: true,
                    align: UiAlign::Left,
                    clip: clip_i,
                });
                rects.push(UiRect {
                    rect: [bx, bars_y + 15.0, cell_w, 6.0],
                    clip,
                    fill: [0.08, 0.12, 0.22, 0.8],
                    border: [col[0], col[1], col[2], 0.28],
                    params: [2.0, 0.6, 0.0, 0.0],
                });
                let fw = (cell_w * val.clamp(0.0, 1.0)).max(2.0);
                rects.push(UiRect {
                    rect: [bx, bars_y + 15.0, fw, 6.0],
                    clip,
                    fill: [col[0], col[1], col[2], 0.92],
                    border: [col[0], col[1], col[2], 0.9],
                    params: [2.0, 0.6, 0.0, 4.0],
                });
            }
        }
        if let Some(ls) = ctx.llm_status.filter(|s| !s.is_empty())
            && bars_y + 38.0 < tele[1] + tele[3]
        {
            labels.push(UiLabel {
                text: truncate_px(ls, tele[2] - 28.0, 10.5),
                x: tele[0] + 14.0,
                y: tele[1] + tele[3] - 20.0,
                width: tele[2] - 28.0,
                size: 10.5,
                color: pal.gold_u8(215),
                bold: false,
                align: UiAlign::Left,
                clip: clip_i,
            });
        }

        // 3) クイックビジュアル・コントロールバー (モード & テーマ即切替)
        let quick = [right_x, tele[1] + tele[3] + 10.0, right_w, quick_h];
        rects.push(UiRect {
            rect: quick,
            clip,
            fill: pal.panel_bg,
            border: [pal.primary[0], pal.primary[1], pal.primary[2], 0.35],
            params: [10.0, 1.0, 0.35, 4.0],
        });

        let r1_y = quick[1] + 10.0;
        let lbl_w = 54.0;
        labels.push(UiLabel {
            text: "MODE".into(),
            x: quick[0] + 12.0,
            y: r1_y + 6.0,
            width: lbl_w,
            size: 10.5,
            color: pal.text_dim,
            bold: true,
            align: UiAlign::Left,
            clip: clip_i,
        });
        let m_area_x = quick[0] + 64.0;
        let m_area_w = quick[2] - 76.0;
        let modes = [
            ("WIRE", VisualMode::CyberWire),
            ("GRID", VisualMode::CyberGrid),
            ("AURORA", VisualMode::Aurora),
        ];
        let mw = (m_area_w - 12.0) / 3.0;
        for (i, (l, m)) in modes.iter().enumerate() {
            let r = [m_area_x + i as f32 * (mw + 6.0), r1_y, mw, 26.0];
            self.push_button(
                r,
                clip,
                clip_i,
                l,
                11.0,
                ctx.mode == *m,
                self.hovered(r, clip),
                1.0,
                pal.primary,
                pal,
                UiAction::SetMode(*m),
                rects,
                labels,
            );
        }

        let r2_y = quick[1] + 46.0;
        labels.push(UiLabel {
            text: "THEME".into(),
            x: quick[0] + 12.0,
            y: r2_y + 6.0,
            width: lbl_w,
            size: 10.5,
            color: pal.text_dim,
            bold: true,
            align: UiAlign::Left,
            clip: clip_i,
        });
        let themes = [
            ("CYBER", Theme::Cyberpunk),
            ("TOKYO", Theme::NeonTokyo),
            ("NET", Theme::Matrix),
            ("ORIG", Theme::Original),
        ];
        let tw = (m_area_w - 18.0) / 4.0;
        for (i, (l, t)) in themes.iter().enumerate() {
            let r = [m_area_x + i as f32 * (tw + 6.0), r2_y, tw, 26.0];
            self.push_button(
                r,
                clip,
                clip_i,
                l,
                10.5,
                ctx.theme == *t,
                self.hovered(r, clip),
                1.0,
                pal.secondary,
                pal,
                UiAction::SetTheme(*t),
                rects,
                labels,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_config(
        &mut self,
        ctx: &UiContext,
        pal: &Palette,
        w: f32,
        h: f32,
        clip: [f32; 4],
        clip_i: [i32; 4],
        rects: &mut Vec<UiRect>,
        labels: &mut Vec<UiLabel>,
    ) {
        let top_y = 64.0;
        let bot_y = h - 96.0;
        let margin_x = (w * 0.05).clamp(20.0, 72.0);
        let grid_w = (w - margin_x * 2.0).max(520.0);
        let grid_h = (bot_y - top_y).max(320.0);
        let gap = 16.0;
        let col_w = (grid_w - gap) * 0.5;
        let row_h = (grid_h - gap) * 0.5;

        let c1 = [margin_x, top_y, col_w, row_h];
        let c2 = [margin_x + col_w + gap, top_y, col_w, row_h];
        let c3 = [margin_x, top_y + row_h + gap, col_w, row_h];
        let c4 = [margin_x + col_w + gap, top_y + row_h + gap, col_w, row_h];

        // === 01 // VISUAL ENGINE ===
        self.draw_config_card(c1, "01 // VISUAL ENGINE", pal, clip, clip_i, rects, labels);
        let mut y = c1[1] + 40.0;
        let x0 = c1[0] + 18.0;
        let cw = c1[2] - 36.0;

        self.config_row_label("DISPLAY MODE", x0, y, cw, pal, clip_i, labels);
        let modes = [
            ("CYBER WIRE", VisualMode::CyberWire),
            ("CYBER GRID", VisualMode::CyberGrid),
            ("AURORA", VisualMode::Aurora),
        ];
        let mw = (cw - 16.0) / 3.0;
        for (i, (l, m)) in modes.iter().enumerate() {
            let r = [x0 + i as f32 * (mw + 8.0), y + 15.0, mw, 25.0];
            self.push_button(r, clip, clip_i, l, 11.0, ctx.mode == *m, self.hovered(r, clip), 1.0, pal.primary, pal, UiAction::SetMode(*m), rects, labels);
        }
        y += 45.0;

        self.config_row_label("COLOR THEME", x0, y, cw, pal, clip_i, labels);
        let themes = [
            ("CYBERPUNK", Theme::Cyberpunk),
            ("NEON TOKYO", Theme::NeonTokyo),
            ("NETRUNNER", Theme::Matrix),
            ("ORIGINAL", Theme::Original),
        ];
        let tw = (cw - 24.0) / 4.0;
        for (i, (l, t)) in themes.iter().enumerate() {
            let r = [x0 + i as f32 * (tw + 8.0), y + 15.0, tw, 25.0];
            self.push_button(r, clip, clip_i, l, 10.5, ctx.theme == *t, self.hovered(r, clip), 1.0, pal.secondary, pal, UiAction::SetTheme(*t), rects, labels);
        }
        y += 45.0;

        self.config_row_label("WIRE MOTION & POST FX", x0, y, cw, pal, clip_i, labels);
        let motions = [
            ("CALM", MotionLevel::Calm),
            ("BALANCED", MotionLevel::Balanced),
            ("DYNAMIC", MotionLevel::Dynamic),
        ];
        for (i, (l, ml)) in motions.iter().enumerate() {
            let r = [x0 + i as f32 * (mw + 8.0), y + 15.0, mw, 24.0];
            self.push_button(r, clip, clip_i, l, 10.5, ctx.motion == *ml, self.hovered(r, clip), 1.0, pal.primary, pal, UiAction::SetMotion(*ml), rects, labels);
        }
        y += 43.0;

        let fxs = [
            ("FX: MINIMAL", FxLevel::Minimal),
            ("FX: NORMAL", FxLevel::Normal),
            ("FX: OVERDRIVE", FxLevel::Overdrive),
        ];
        for (i, (l, f)) in fxs.iter().enumerate() {
            let r = [x0 + i as f32 * (mw + 8.0), y, mw, 24.0];
            self.push_button(r, clip, clip_i, l, 10.5, ctx.fx == *f, self.hovered(r, clip), 1.0, pal.gold, pal, UiAction::SetFx(*f), rects, labels);
        }
        y += 30.0;

        if y + 25.0 <= c1[1] + c1[3] - 6.0 {
            let r_kin = [x0, y, mw, 25.0];
            let r_lyr = [x0 + mw + 8.0, y, mw, 25.0];
            let r_hud = [x0 + (mw + 8.0) * 2.0, y, mw, 25.0];
            self.push_button(
                r_kin,
                clip,
                clip_i,
                if ctx.lyric_kinetic { "LYRIC: CUT-IN" } else { "LYRIC: CLASSIC" },
                10.5,
                ctx.lyric_kinetic,
                self.hovered(r_kin, clip),
                1.0,
                pal.secondary,
                pal,
                UiAction::ToggleLyricKinetic,
                rects,
                labels,
            );
            self.push_button(
                r_lyr,
                clip,
                clip_i,
                if ctx.show_lyrics { "LYRICS: ON" } else { "LYRICS: OFF" },
                10.5,
                ctx.show_lyrics,
                self.hovered(r_lyr, clip),
                1.0,
                pal.primary,
                pal,
                UiAction::ToggleLyrics,
                rects,
                labels,
            );
            self.push_button(
                r_hud,
                clip,
                clip_i,
                if ctx.show_hud { "HUD: ON" } else { "HUD: OFF" },
                10.5,
                ctx.show_hud,
                self.hovered(r_hud, clip),
                1.0,
                pal.primary,
                pal,
                UiAction::ToggleHud,
                rects,
                labels,
            );
        }

        // === 02 // AUDIO & PLAYBACK ===
        self.draw_config_card(c2, "02 // AUDIO & PLAYBACK", pal, clip, clip_i, rects, labels);
        let mut y = c2[1] + 42.0;
        let x0 = c2[0] + 18.0;
        let cw = c2[2] - 36.0;

        let eff_vol = if ctx.muted { 0.0 } else { ctx.volume };
        self.config_row_label(&format!("MASTER VOLUME  (SAVED AUTOMATICALLY) — {:.0}%", eff_vol * 100.0), x0, y, cw, pal, clip_i, labels);
        let vol_r = [x0, y + 18.0, cw, 22.0];
        self.config_vol_rect = vol_r;
        self.draw_segmented_slider(vol_r, clip, (eff_vol / 1.5).clamp(0.0, 1.0), 24, 1.0, pal.primary, pal.secondary, DragTarget::ConfigVolume, rects);

        y += 48.0;
        let presets = [("MUTE", -1.0f32), ("50%", 0.5), ("85%", 0.85), ("100%", 1.0), ("125%", 1.25)];
        let pw = (cw - 32.0) / 5.0;
        for (i, (l, v)) in presets.iter().enumerate() {
            let r = [x0 + i as f32 * (pw + 8.0), y, pw, 26.0];
            let (act, is_on) = if *v < 0.0 {
                (UiAction::ToggleMute, ctx.muted)
            } else {
                (UiAction::SetVolume(*v), !ctx.muted && (ctx.volume - *v).abs() < 0.03)
            };
            self.push_button(r, clip, clip_i, l, 11.0, is_on, self.hovered(r, clip), 1.0, pal.primary, pal, act, rects, labels);
        }
        y += 38.0;

        self.config_row_label("REPEAT & QUEUE", x0, y, cw, pal, clip_i, labels);
        let bw3 = (cw - 16.0) / 3.0;
        let r_rep = [x0, y + 17.0, bw3, 28.0];
        let r_shf = [x0 + bw3 + 8.0, y + 17.0, bw3, 28.0];
        let r_aut = [x0 + (bw3 + 8.0) * 2.0, y + 17.0, bw3, 28.0];
        self.push_button(
            r_rep,
            clip,
            clip_i,
            &format!("REPEAT: {}", ctx.repeat.label()),
            11.0,
            ctx.repeat != RepeatMode::Off,
            self.hovered(r_rep, clip),
            1.0,
            pal.secondary,
            pal,
            UiAction::CycleRepeat,
            rects,
            labels,
        );
        self.push_button(
            r_shf,
            clip,
            clip_i,
            if ctx.shuffle { "SHUFFLE: ON" } else { "SHUFFLE: OFF" },
            11.0,
            ctx.shuffle,
            self.hovered(r_shf, clip),
            1.0,
            pal.secondary,
            pal,
            UiAction::ToggleShuffle,
            rects,
            labels,
        );
        self.push_button(
            r_aut,
            clip,
            clip_i,
            if ctx.auto_next { "AUTO NEXT: ON" } else { "AUTO NEXT: OFF" },
            11.0,
            ctx.auto_next,
            self.hovered(r_aut, clip),
            1.0,
            pal.primary,
            pal,
            UiAction::ToggleAutoNext,
            rects,
            labels,
        );
        y += 54.0;
        let kb_h = (c2[1] + c2[3] - y - 12.0).min(46.0);
        if kb_h >= 34.0 {
            rects.push(UiRect {
                rect: [x0, y, cw, kb_h],
                clip,
                fill: [0.02, 0.04, 0.09, 0.72],
                border: [pal.primary[0], pal.primary[1], pal.primary[2], 0.22],
                params: [5.0, 0.9, 0.15, 0.0],
            });
            labels.push(UiLabel {
                text: "SHORTCUTS: [Tab] DECK/STAGE  [Space] 再生  [↑/↓] 音量  [M] ミュート\n[[]/[]] 前後曲  [/] ライブラリ検索  [V/T/G] 表現切替  [,] 設定".into(),
                x: x0 + 10.0,
                y: y + 7.0,
                width: cw - 20.0,
                size: 10.5,
                color: pal.text_dim,
                bold: false,
                align: UiAlign::Left,
                clip: clip_i,
            });
        }

        // === 03 // LIBRARY & SCANNER ===
        self.draw_config_card(c3, "03 // LIBRARY & SCANNER", pal, clip, clip_i, rects, labels);
        let mut y = c3[1] + 44.0;
        let x0 = c3[0] + 18.0;
        let cw = c3[2] - 36.0;

        self.config_row_label("MOUNTED MUSIC FOLDER", x0, y, cw, pal, clip_i, labels);
        let path_box = [x0, y + 18.0, cw, 28.0];
        rects.push(UiRect {
            rect: path_box,
            clip,
            fill: [0.02, 0.04, 0.09, 0.85],
            border: [pal.primary[0], pal.primary[1], pal.primary[2], 0.30],
            params: [5.0, 1.0, 0.2, 0.0],
        });
        let p_str = ctx
            .library_folder
            .map(|p| shorten_path(p, cw - 20.0))
            .unwrap_or_else(|| "未設定 — 下のボタンから音楽フォルダを指定してください".into());
        labels.push(UiLabel {
            text: p_str,
            x: path_box[0] + 10.0,
            y: path_box[1] + 7.0,
            width: cw - 20.0,
            size: 11.5,
            color: pal.text_hi,
            bold: false,
            align: UiAlign::Left,
            clip: clip_i,
        });
        y += 54.0;

        let hw = (cw - 10.0) * 0.5;
        let r_pick = [x0, y, hw, 30.0];
        let r_scan = [x0 + hw + 10.0, y, hw, 30.0];
        self.push_button(r_pick, clip, clip_i, "CHANGE FOLDER", 11.5, true, self.hovered(r_pick, clip), 1.0, pal.primary, pal, UiAction::PickFolder, rects, labels);
        self.push_button(r_scan, clip, clip_i, "RESCAN NOW", 11.5, ctx.scanning, self.hovered(r_scan, clip), 1.0, pal.secondary, pal, UiAction::RescanLibrary, rects, labels);
        y += 42.0;

        self.config_row_label("SCAN FILTER (既定: 歌詞ありファイルのみ読み込み)", x0, y, cw, pal, clip_i, labels);
        let r_lo = [x0, y + 18.0, hw, 32.0];
        let r_rec = [x0 + hw + 10.0, y + 18.0, hw, 32.0];
        self.push_button(
            r_lo,
            clip,
            clip_i,
            if ctx.lyrics_only { "LYRICS ONLY: ON" } else { "LYRICS ONLY: OFF (ALL)" },
            11.5,
            ctx.lyrics_only,
            self.hovered(r_lo, clip),
            1.0,
            if ctx.lyrics_only { pal.primary } else { pal.gold },
            pal,
            UiAction::ToggleLyricsOnly,
            rects,
            labels,
        );
        self.push_button(
            r_rec,
            clip,
            clip_i,
            if ctx.recursive { "SUBFOLDERS: ON" } else { "SUBFOLDERS: OFF" },
            11.5,
            ctx.recursive,
            self.hovered(r_rec, clip),
            1.0,
            pal.primary,
            pal,
            UiAction::ToggleRecursive,
            rects,
            labels,
        );
        y += 58.0;
        if y + 18.0 <= c3[1] + c3[3] - 6.0 {
            labels.push(UiLabel {
                text: format!("INDEXED: {} 曲表示中 / 全 {} 曲 (歌詞なし非表示: {} 曲)", ctx.tracks.len(), ctx.total_audio, ctx.hidden_without_lyrics),
                x: x0,
                y,
                width: cw,
                size: 11.0,
                color: pal.text_dim,
                bold: false,
                align: UiAlign::Left,
                clip: clip_i,
            });
        }

        // === 04 // ANALYSIS & AI / LLM ===
        self.draw_config_card(c4, "04 // ANALYSIS & AI / LLM", pal, clip, clip_i, rects, labels);
        let mut y = c4[1] + 40.0;
        let x0 = c4[0] + 18.0;
        let cw = c4[2] - 36.0;

        let hw = (cw - 10.0) * 0.5;
        let r_llm = [x0, y, hw, 28.0];
        let r_net = [x0 + hw + 10.0, y, hw, 28.0];
        self.push_button(
            r_llm,
            clip,
            clip_i,
            if ctx.llm_enabled { "AI / LLM: ENABLED" } else { "AI / LLM: OFF" },
            11.0,
            ctx.llm_enabled,
            self.hovered(r_llm, clip),
            1.0,
            pal.primary,
            pal,
            UiAction::ToggleLlm,
            rects,
            labels,
        );
        self.push_button(
            r_net,
            clip,
            clip_i,
            if ctx.offline { "LRCLIB NET: OFFLINE" } else { "LRCLIB NET: ONLINE" },
            11.0,
            !ctx.offline,
            self.hovered(r_net, clip),
            1.0,
            pal.secondary,
            pal,
            UiAction::ToggleOffline,
            rects,
            labels,
        );
        y += 35.0;

        // 編集可能な URL / MODEL / API KEY 入力行 (クリックで編集、PASTE / Ctrl+V で貼付、× でクリア)
        let blink = (ctx.time * 2.4).sin() > 0.0;
        let fields: [(&str, LlmField, &str, &str); 3] = [
            ("URL", LlmField::Endpoint, ctx.llm_endpoint_raw, "AUTO (Local) / https://.../v1"),
            ("MODEL", LlmField::Model, ctx.llm_model_raw, "AUTO (qwen / gemma / llama)"),
            ("KEY", LlmField::ApiKey, ctx.llm_api_key_display, "(NONE / Bearer or ENV)"),
        ];
        let lbl_w = 48.0;
        let paste_w = 50.0;
        let clr_w = 24.0;
        let input_x = x0 + lbl_w + 4.0;
        let input_w = (cw - lbl_w - 4.0 - paste_w - clr_w - 10.0).max(120.0);

        for (tag, field, val, placeholder) in fields {
            let focused = self.llm_focus == Some(field);
            labels.push(UiLabel {
                text: tag.into(),
                x: x0,
                y: y + 7.0,
                width: lbl_w,
                size: 10.5,
                color: if focused { pal.primary_u8(255) } else { pal.text_dim },
                bold: true,
                align: UiAlign::Left,
                clip: clip_i,
            });
            let box_r = [input_x, y, input_w, 26.0];
            let hov = self.hovered(box_r, clip);
            rects.push(UiRect {
                rect: box_r,
                clip,
                fill: if focused {
                    [0.04, 0.11, 0.20, 0.94]
                } else if hov {
                    [0.03, 0.07, 0.14, 0.86]
                } else {
                    [0.02, 0.04, 0.09, 0.80]
                },
                border: if focused {
                    [pal.primary[0], pal.primary[1], pal.primary[2], 0.92]
                } else {
                    [pal.primary[0], pal.primary[1], pal.primary[2], if hov { 0.48 } else { 0.24 }]
                },
                params: [5.0, if focused { 1.4 } else { 1.0 }, if focused { 0.5 } else { 0.15 }, 0.0],
            });
            self.hits.push(HitBox {
                rect: box_r,
                clip,
                kind: HitKind::Action(UiAction::FocusLlmField(Some(field))),
            });

            let is_empty = val.is_empty() || (field == LlmField::ApiKey && val == "(NONE)");
            let disp = if focused {
                let shown = if field == LlmField::ApiKey && val == "(NONE)" { "" } else { val };
                let tail = truncate_head(shown, 34);
                if blink { format!("{tail}|") } else { tail }
            } else if is_empty {
                placeholder.to_string()
            } else {
                truncate_px(val, (box_r[2] - 14.0).max(40.0), 11.0)
            };
            labels.push(UiLabel {
                text: disp,
                x: box_r[0] + 8.0,
                y: box_r[1] + 6.0,
                width: (box_r[2] - 14.0).max(40.0),
                size: 11.0,
                color: if focused || !is_empty { pal.text_hi } else { pal.text_dim },
                bold: false,
                align: UiAlign::Left,
                clip: [
                    box_r[0] as i32,
                    box_r[1] as i32,
                    (box_r[0] + box_r[2]) as i32,
                    (box_r[1] + box_r[3]) as i32,
                ],
            });

            let r_paste = [input_x + input_w + 5.0, y, paste_w, 26.0];
            self.push_button(
                r_paste,
                clip,
                clip_i,
                "PASTE",
                10.0,
                false,
                self.hovered(r_paste, clip),
                1.0,
                pal.primary,
                pal,
                UiAction::PasteLlmField(field),
                rects,
                labels,
            );
            let r_clr = [r_paste[0] + paste_w + 5.0, y, clr_w, 26.0];
            self.push_button(
                r_clr,
                clip,
                clip_i,
                "×",
                11.0,
                false,
                self.hovered(r_clr, clip),
                0.9,
                pal.secondary,
                pal,
                UiAction::ClearLlmField(field),
                rects,
                labels,
            );
            y += 32.0;
        }

        y += 4.0;
        let test_w = (cw * 0.34).clamp(110.0, 170.0);
        let r_test = [x0, y, test_w, 28.0];
        let r_re = [x0 + test_w + 8.0, y, cw - test_w - 8.0, 28.0];
        self.push_button(
            r_test,
            clip,
            clip_i,
            "TEST API",
            11.0,
            false,
            self.hovered(r_test, clip),
            if ctx.llm_enabled { 1.0 } else { 0.45 },
            pal.primary,
            pal,
            UiAction::TestLlmConnection,
            rects,
            labels,
        );
        self.push_button(
            r_re,
            clip,
            clip_i,
            if ctx.current_path.is_some() {
                "FORCE REANALYZE CURRENT TRACK"
            } else {
                "FORCE REANALYZE (NO TRACK)"
            },
            11.0,
            false,
            ctx.current_path.is_some() && self.hovered(r_re, clip),
            if ctx.current_path.is_some() { 1.0 } else { 0.45 },
            pal.gold,
            pal,
            UiAction::Reanalyze,
            rects,
            labels,
        );
        y += 34.0;

        let status_line = ctx
            .llm_test_status
            .or(ctx.llm_status)
            .unwrap_or("URL / MODEL / KEY はクリック編集 または PASTE / Ctrl+V で貼付・自動保存");
        labels.push(UiLabel {
            text: truncate_px(status_line, cw, 10.5),
            x: x0,
            y,
            width: cw,
            size: 10.5,
            color: if ctx.llm_test_status.is_some_and(|s| s.starts_with("OK")) {
                pal.primary_u8(245)
            } else if ctx.llm_test_status.is_some_and(|s| s.starts_with("ERR")) {
                pal.secondary_u8(245)
            } else {
                pal.text_dim
            },
            bold: ctx.llm_test_status.is_some(),
            align: UiAlign::Left,
            clip: clip_i,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_config_card(
        &self,
        r: [f32; 4],
        title: &str,
        pal: &Palette,
        clip: [f32; 4],
        clip_i: [i32; 4],
        rects: &mut Vec<UiRect>,
        labels: &mut Vec<UiLabel>,
    ) {
        rects.push(UiRect {
            rect: r,
            clip,
            fill: pal.panel_bg,
            border: [pal.primary[0], pal.primary[1], pal.primary[2], 0.45],
            params: [12.0, 1.2, 0.48, 6.0],
        });
        rects.push(UiRect {
            rect: [r[0] + 14.0, r[1] + 34.0, r[2] - 28.0, 1.5],
            clip,
            fill: [pal.primary[0], pal.primary[1], pal.primary[2], 0.35],
            border: [0.0; 4],
            params: [0.0, 0.0, 0.0, 0.0],
        });
        labels.push(UiLabel {
            text: title.into(),
            x: r[0] + 16.0,
            y: r[1] + 11.0,
            width: r[2] - 32.0,
            size: 13.5,
            color: pal.primary_u8(245),
            bold: true,
            align: UiAlign::Left,
            clip: clip_i,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn config_row_label(&self, text: &str, x: f32, y: f32, w: f32, pal: &Palette, clip_i: [i32; 4], labels: &mut Vec<UiLabel>) {
        labels.push(UiLabel {
            text: text.into(),
            x,
            y,
            width: w,
            size: 10.5,
            color: pal.text_dim,
            bold: true,
            align: UiAlign::Left,
            clip: clip_i,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_segmented_slider(
        &mut self,
        r: [f32; 4],
        clip: [f32; 4],
        frac: f32,
        segs: usize,
        alpha: f32,
        col_low: [f32; 3],
        col_high: [f32; 3],
        target: DragTarget,
        rects: &mut Vec<UiRect>,
    ) {
        let hit = [r[0] - 4.0, r[1] - 4.0, r[2] + 8.0, r[3] + 8.0];
        self.hits.push(HitBox { rect: hit, clip, kind: HitKind::Drag(target) });
        let hov = self.hovered(hit, clip) || self.dragging == Some(target);
        rects.push(UiRect {
            rect: r,
            clip,
            fill: [0.02, 0.05, 0.11, 0.85 * alpha],
            border: [col_low[0], col_low[1], col_low[2], (if hov { 0.85 } else { 0.35 }) * alpha],
            params: [4.0, 1.0, 0.0, if hov { 5.0 } else { 0.0 }],
        });
        let pad = 3.0;
        let inner_w = (r[2] - pad * 2.0).max(8.0);
        let gap = 2.5;
        let sw = ((inner_w - gap * (segs.saturating_sub(1)) as f32) / segs as f32).max(2.0);
        let lit = (frac.clamp(0.0, 1.0) * segs as f32).round() as usize;
        for i in 0..segs {
            let sx = r[0] + pad + i as f32 * (sw + gap);
            let t = i as f32 / (segs.saturating_sub(1)).max(1) as f32;
            let active = i < lit;
            let c = if active {
                // 100% (2/3 地点) を超えるブースト域はセカンダリ色へグラデーション
                let mix = ((t - 0.65) / 0.35).clamp(0.0, 1.0);
                [
                    col_low[0] + (col_high[0] - col_low[0]) * mix,
                    col_low[1] + (col_high[1] - col_low[1]) * mix,
                    col_low[2] + (col_high[2] - col_low[2]) * mix,
                    0.95 * alpha,
                ]
            } else {
                [0.14, 0.20, 0.30, 0.42 * alpha]
            };
            rects.push(UiRect {
                rect: [sx, r[1] + pad, sw, (r[3] - pad * 2.0).max(4.0)],
                clip,
                fill: c,
                border: [0.0; 4],
                params: [1.0, 0.0, 0.0, if active { 3.0 } else { 0.0 }],
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_button(
        &mut self,
        r: [f32; 4],
        clip: [f32; 4],
        clip_i: [i32; 4],
        text: &str,
        size: f32,
        active: bool,
        hovered: bool,
        alpha: f32,
        accent: [f32; 3],
        pal: &Palette,
        action: UiAction,
        rects: &mut Vec<UiRect>,
        labels: &mut Vec<UiLabel>,
    ) {
        let fill = if active {
            [accent[0] * 0.22, accent[1] * 0.22, accent[2] * 0.22, 0.90 * alpha]
        } else if hovered {
            [accent[0] * 0.14, accent[1] * 0.14, accent[2] * 0.14, 0.85 * alpha]
        } else {
            scale_a(pal.card_bg, alpha)
        };
        let border = if active {
            [accent[0], accent[1], accent[2], 0.96 * alpha]
        } else if hovered {
            [accent[0], accent[1], accent[2], 0.72 * alpha]
        } else {
            [accent[0], accent[1], accent[2], 0.30 * alpha]
        };
        rects.push(UiRect {
            rect: r,
            clip,
            fill,
            border,
            params: [6.0, if active { 1.5 } else { 1.0 }, if active || hovered { 0.4 } else { 0.15 }, if active { 7.0 } else if hovered { 4.0 } else { 0.0 }],
        });
        let text_col = if active {
            [f2u(accent[0] * 0.4 + 0.6), f2u(accent[1] * 0.4 + 0.6), f2u(accent[2] * 0.4 + 0.6), (255.0 * alpha) as u8]
        } else if hovered {
            with_a(pal.text_hi, (250.0 * alpha) as u8)
        } else {
            with_a(pal.text_mid, (225.0 * alpha) as u8)
        };
        let ty = r[1] + ((r[3] - size * 1.25) * 0.5).max(1.0);
        labels.push(UiLabel {
            text: text.to_string(),
            x: r[0] + 4.0,
            y: ty,
            width: (r[2] - 8.0).max(8.0),
            size,
            color: text_col,
            bold: active || hovered,
            align: UiAlign::Center,
            clip: clip_i,
        });
        self.hits.push(HitBox { rect: r, clip, kind: HitKind::Action(action) });
    }

    fn hovered(&self, r: [f32; 4], clip: [f32; 4]) -> bool {
        pt_in(self.cursor.0, self.cursor.1, r) && pt_in_bounds(self.cursor.0, self.cursor.1, clip)
    }
}

fn current_track_display(ctx: &UiContext) -> (String, String) {
    if let Some(sc) = ctx.current_score {
        let title = sc
            .meta
            .title
            .clone()
            .or_else(|| ctx.current_path.and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "UNTITLED".into());
        let artist = sc.meta.artist.clone().unwrap_or_else(|| "LUCID SIGNAL".into());
        return (title, artist);
    }
    if let Some(p) = ctx.current_path {
        let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        return (name, if ctx.loading { "ANALYZING...".into() } else { "READY".into() });
    }
    ("STANDBY // NO SIGNAL".into(), "SELECT TRACK OR DROP AUDIO".into())
}

fn shorten_path(p: &Path, max_px: f32) -> String {
    let s = p.to_string_lossy();
    let max_chars = (max_px / 7.5).max(14.0) as usize;
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        return s.into_owned();
    }
    let tail: String = chars[chars.len().saturating_sub(max_chars - 2)..].iter().collect();
    format!("…{tail}")
}

fn truncate_px(s: &str, max_px: f32, font_size: f32) -> String {
    let mut w = 0.0f32;
    let mut out = String::new();
    let limit = (max_px - font_size).max(font_size * 2.0);
    for ch in s.chars() {
        let cw = if ch.is_ascii() { font_size * 0.56 } else { font_size * 0.98 };
        if w + cw > limit {
            out.push('…');
            return out;
        }
        w += cw;
        out.push(ch);
    }
    out
}

fn truncate_head(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let tail: String = chars[chars.len() - keep..].iter().collect();
    format!("…{tail}")
}

fn mmss(t: f64) -> String {
    let s = t.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn pt_in(x: f32, y: f32, r: [f32; 4]) -> bool {
    x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3]
}

fn pt_in_bounds(x: f32, y: f32, c: [f32; 4]) -> bool {
    x >= c[0] && x <= c[2] && y >= c[1] && y <= c[3]
}

fn slider_frac(x: f32, r: [f32; 4]) -> f32 {
    ((x - r[0]) / r[2].max(1.0)).clamp(0.0, 1.0)
}

fn vslider_frac(y: f32, r: [f32; 4]) -> f32 {
    ((y - r[1]) / r[3].max(1.0)).clamp(0.0, 1.0)
}

fn scale_a(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], (c[3] * a).clamp(0.0, 1.0)]
}

fn with_a(c: [u8; 4], a: u8) -> [u8; 4] {
    [c[0], c[1], c[2], a]
}

fn f2u(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
