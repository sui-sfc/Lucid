//! Visual Stage の自前 GPU オーバーレイ (上部バーと下部ドック)。
//!
//! 要件定義書の不変条件 4: Visual Stage は UI を極力なくし、操作がないときはフェードアウトする。
//! 専用 WGSL シェーダー (`ui.wgsl`) の面取りパネルと `glyphon` の文字だけで描き、映像と一体にする。
//! 操作画面 (Home / Library / Settings) は `gui.rs` (egui) が受け持つ。

use crate::config::{MotionLevel, RepeatMode, UiTheme};
use crate::render::UiRect;
use crate::render::text::{UiAlign, UiLabel};
use crate::visual::{FxLevel, Theme, VisualMode};
use lucid_core::VisualScore;
use lucid_core::score::SectionKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    /// 現在の映像を大きく見せつつ、再生状態と最近の曲を出す
    Home,
    /// ローカル音楽ライブラリ
    Library,
    /// 全画面ビジュアライザー (UI は操作時だけ表示)
    Stage,
    /// アプリケーション設定
    Settings,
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
    /// Stage を閉じて直前の画面に戻る
    ExitStage,
    PlayTrack(PathBuf),
    /// Library の表示順を前後の曲の順番にして再生する
    PlayInContext(PathBuf),
    TogglePlay,
    PrevTrack,
    NextTrack,
    SeekTo(f64),
    SetVolume(f32),
    ToggleMute,
    PickFolder,
    OpenFile,
    AddFiles,
    RescanLibrary,
    RemoveTrack(PathBuf),
    RemoveFolder(PathBuf),
    ToggleFilterLyrics,
    SetGridLayout(bool),
    ToggleRecursive,
    ToggleBackgroundAnalysis,
    SetOutputDevice(Option<String>),
    RefreshOutputDevices,
    QueueAdd(PathBuf),
    QueuePlayNext(PathBuf),
    QueueRemove(usize),
    QueueMoveUp(usize),
    QueueClear,
    SetMode(VisualMode),
    SetTheme(Theme),
    SetFx(FxLevel),
    SetMotion(MotionLevel),
    SetUiTheme(UiTheme),
    SetDefaultView(ViewMode),
    ToggleLyricKinetic,
    ToggleLyrics,
    ToggleHud,
    CycleRepeat,
    ToggleShuffle,
    ToggleAutoNext,
    ToggleLlm,
    SetLlmField(LlmField, String),
    TestLlmConnection,
    ToggleOffline,
    Reanalyze,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragTarget {
    Seek,
    DockVolume,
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
    pub mode: VisualMode,
    pub theme: Theme,
    pub fx: FxLevel,
    pub volume: f32,
    pub muted: bool,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    pub current_path: Option<&'a Path>,
    pub current_score: Option<&'a VisualScore>,
    pub playing: bool,
    pub loading: bool,
    pub song_t: f64,
    pub song_duration: f64,
}

/// テーマ連動の UI ネオンパレット (sRGB 0..1)。
struct Palette {
    primary: [f32; 3],
    secondary: [f32; 3],
    gold: [f32; 3],
    panel_bg: [f32; 4],
    card_bg: [f32; 4],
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
                text_hi: [242, 248, 255, 250],
                text_mid: [176, 206, 236, 225],
                text_dim: [122, 150, 182, 190],
            },
        }
    }

    fn primary_u8(&self, a: u8) -> [u8; 4] {
        [f2u(self.primary[0]), f2u(self.primary[1]), f2u(self.primary[2]), a]
    }


}

pub struct UiState {
    pub view: ViewMode,
    pub cursor: (f32, f32),
    pub mouse_down: bool,
    dragging: Option<DragTarget>,
    seek_bar_rect: [f32; 4],
    dock_vol_rect: [f32; 4],
    hits: Vec<HitBox>,
    /// Stage モード時の下部ドック＆上部バーの自動表示フェード (0..1)
    pub stage_chrome_alpha: f32,
    pub last_mouse_move: Instant,
    /// Home の映像枠へ 3D ワイヤーを寄せる補間係数 (0=全画面中央, 1=Home の枠内)
    wire_home_blend: f32,
    /// Home の映像枠の中心 (NDC) とスケール
    home_viewport_ndc: ([f32; 2], f32),
    toast: Option<(String, Instant)>,
}

impl UiState {
    pub fn new(view: ViewMode) -> Self {
        let stage = view == ViewMode::Stage;
        Self {
            view,
            cursor: (-1000.0, -1000.0),
            mouse_down: false,
            dragging: None,
            seek_bar_rect: [0.0; 4],
            dock_vol_rect: [0.0; 4],
            hits: Vec::with_capacity(64),
            stage_chrome_alpha: if stage { 0.0 } else { 1.0 },
            last_mouse_move: Instant::now() - Duration::from_secs(10),
            wire_home_blend: if view == ViewMode::Home { 1.0 } else { 0.0 },
            home_viewport_ndc: ([0.0, 0.0], 1.0),
            toast: None,
        }
    }

    pub fn notify(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    /// 表示中のトースト通知 (2.6 秒で消える)。
    pub fn toast(&self) -> Option<&str> {
        self.toast.as_ref().filter(|(_, at)| at.elapsed().as_secs_f32() < 2.6).map(|(m, _)| m.as_str())
    }

    pub fn set_view(&mut self, v: ViewMode) {
        self.view = v;
        self.dragging = None;
        if v == ViewMode::Stage {
            self.last_mouse_move = Instant::now();
        }
    }

    /// Home の映像枠 (物理ピクセル) を受け取り、3D ワイヤーをその中心に寄せる。
    pub fn set_home_viewport(&mut self, rect: [f32; 4], width: f32, height: f32) {
        let (w, h) = (width.max(1.0), height.max(1.0));
        let cx = (rect[0] + rect[2] * 0.5) / w * 2.0 - 1.0;
        let cy = 1.0 - (rect[1] + rect[3] * 0.5) / h * 2.0;
        let scale = (rect[2] / w).min(rect[3] / h).clamp(0.2, 1.0);
        self.home_viewport_ndc = ([cx, cy], scale);
    }

    /// 現在のビューに応じた 3D ワイヤーの投影オフセット (NDC) とスケールを返す。
    pub fn wire_viewport_transform(&self) -> ([f32; 2], f32) {
        let b = smoothstep(self.wire_home_blend);
        let (off, sc) = self.home_viewport_ndc;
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
        for h in self.hits.iter().rev() {
            if pt_in(mx, my, h.rect) && pt_in_bounds(mx, my, h.clip) {
                match &h.kind {
                    HitKind::Action(a) => actions.push(a.clone()),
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
                            _ => {}
                        }
                    }
                }
                break;
            }
        }
        actions
    }

    /// 1 フレーム分の UI 矩形群 (`UiRect`) と UI ラベル群 (`UiLabel`) を構築する。
    pub fn build(&mut self, ctx: &UiContext) -> (Vec<UiRect>, Vec<UiLabel>) {
        self.hits.clear();
        let w = ctx.width.max(320.0);
        let h = ctx.height.max(240.0);
        let full_clip = [0.0, 0.0, w, h];
        let full_clip_i = [0, 0, w as i32, h as i32];
        let pal = Palette::for_theme(ctx.theme);

        // 3D ワイヤーを Home の映像枠へ滑らかに寄せる
        let want_home = if self.view == ViewMode::Home { 1.0 } else { 0.0 };
        self.wire_home_blend += (want_home - self.wire_home_blend) * (1.0 - (-ctx.dt * 7.5).exp());

        let mut rects = Vec::with_capacity(96);
        let mut labels = Vec::with_capacity(48);
        if self.view != ViewMode::Stage {
            self.stage_chrome_alpha = 0.0;
            return (rects, labels);
        }

        // 操作がなければ上部バーと下部ドックをフェードアウト
        let hover_chrome = self.cursor.1 < 64.0 || self.cursor.1 > h - 108.0 || self.dragging.is_some();
        let want_chrome =
            if hover_chrome || self.last_mouse_move.elapsed() < Duration::from_secs_f32(3.5) || !ctx.playing { 1.0 } else { 0.0 };
        let fade_speed = if want_chrome > self.stage_chrome_alpha { 11.0 } else { 4.0 };
        self.stage_chrome_alpha += (want_chrome - self.stage_chrome_alpha) * (1.0 - (-ctx.dt * fade_speed).exp());

        let chrome_a = self.stage_chrome_alpha;
        if chrome_a > 0.02 {
            self.build_top_bar(ctx, &pal, w, h, chrome_a, full_clip, full_clip_i, &mut rects, &mut labels);
            self.build_bottom_dock(ctx, &pal, w, h, chrome_a, full_clip, full_clip_i, &mut rects, &mut labels);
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
            text: "LUCID // STAGE".into(),
            x: bar[0] + 22.0,
            y: bar[1] + 12.0,
            width: 210.0,
            size: 14.5,
            color: pal.primary_u8((250.0 * alpha) as u8),
            bold: true,
            align: UiAlign::Left,
            clip: clip_i,
        });

        // 操作画面へ戻るタブ
        let tabs = [("HOME", ViewMode::Home), ("LIBRARY", ViewMode::Library), ("SETTINGS", ViewMode::Settings)];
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
            false,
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
        self.push_button(
            stage_btn,
            clip,
            clip_i,
            "EXIT",
            11.5,
            false,
            self.hovered(stage_btn, clip),
            alpha,
            pal.secondary,
            pal,
            UiAction::ExitStage,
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
