//! 画面の切り替えと、操作から生まれるアクションの定義。
//!
//! 画面の描画と操作はすべて `gui.rs` (egui) が受け持つ。Visual Stage でも同じナビゲーションと
//! ミニプレイヤーを使い、操作がないときはフェードアウトさせる (要件定義書の不変条件 4)。

use crate::config::{MotionLevel, UiTheme};
use crate::visual::{FxLevel, Theme, VisualMode};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    /// 現在の映像を大きく見せつつ、再生状態と最近の曲を出す
    Home,
    /// ローカル音楽ライブラリ
    Library,
    /// 全画面ビジュアライザー (UI は操作時だけ表示)
    Stage,
    /// 曲の演出構成 (Visual Score) のタイムライン
    Score,
    /// アプリケーション設定
    Settings,
}

/// ライブラリの表示形式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibLayout {
    List,
    Grid,
    /// アルバムごとにまとめ、開くと収録曲を出す
    Albums,
}

impl LibLayout {
    pub fn key(self) -> &'static str {
        match self {
            LibLayout::List => "list",
            LibLayout::Grid => "grid",
            LibLayout::Albums => "albums",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "grid" => LibLayout::Grid,
            "albums" => LibLayout::Albums,
            _ => LibLayout::List,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlmField {
    Endpoint,
    Model,
    ApiKey,
}

/// Settings の映像の数値 (要件定義書 8.6 / 8.8)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneParam {
    SceneIntensity,
    AbstractIntensity,
    Saturation,
    CameraMovement,
    FilmGrain,
    ResolutionScale,
}

#[derive(Debug, Clone)]
pub enum UiAction {
    SwitchView(ViewMode),
    /// Stage を閉じて直前の画面に戻る
    ExitStage,
    PlayTrack(PathBuf),
    /// その曲の Visual Score 画面を開く
    OpenScore(PathBuf),
    /// Library の表示順を前後の曲の順番にして再生する
    PlayInContext(PathBuf),
    TogglePlay,
    /// 再生を止めて先頭に戻す
    Stop,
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
    SetLibraryLayout(LibLayout),
    ToggleRecursive,
    ToggleImportLyricsOnly,
    /// 手入力した歌詞を保存する (曲, 本文)
    SaveLyrics(PathBuf, String),
    PickLyricsDir,
    ClearLyricsDir,
    SetLyricsLang(String),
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
    /// 表示言語 ("auto" | "ja" | "en")
    SetLanguage(String),
    /// 文字の大きさ ("small" | "medium" | "large")
    SetUiSize(String),
    ToggleUiFollowWindow,
    ToggleLyricKinetic,
    ToggleLyrics,
    ToggleHud,
    CycleRepeat,
    ToggleShuffle,
    ToggleAutoNext,
    ToggleLlm,
    SetLlmField(LlmField, String),
    TestLlmConnection,
    SetAiProvider(String),
    SetFpsLimit(u32),
    ToggleVsync,
    ToggleShowFps,
    SetBloom(f32),
    /// 歌詞のワイヤーフレームのオン・オフ
    ToggleWire,
    /// ワイヤーフレームの強さ (0..1.5)
    SetWireIntensity(f32),
    /// 前景の型 (auto / 型のキー)
    SetForeground(String),
    /// 中央リングの型 (auto / off / 型のキー)
    SetRing(String),
    /// 情景レイヤー (Scene Layer) のオン・オフ
    ToggleSceneLayer,
    ToggleScanHud,
    ToggleScanLyrics,
    ToggleScanRoute,
    ToggleNextLyric,
    /// 既定の情景 ("auto" または Scene ID)
    SetDefaultScene(String),
    /// 情景・画質の数値設定
    SetSceneParam(SceneParam, f32),
    SetGpu(String),
    SetCacheLimit(u32),
    ClearCache,
    SetBufferFrames(u32),
    SetWindowMode(String),
    ToggleResumeLast,
    ToggleSendMusic,
    /// Stage の表示モード ("standard" | "immersive" | "fullscreen" | "desktop")
    SetStageDisplay(String),
    /// 歌詞の位置 ("bottom" | "center")
    SetLyricsPosition(String),
    /// 曲の読み込み・解析をやめる
    CancelLoad,
    /// その曲の「動画を書き出す」ダイアログを開く (読み込んでいなければ一時停止で開く)
    OpenExport(PathBuf),
    /// 動画の書き出しを始める (保存先を選んでから)
    StartExport(PathBuf, crate::config::ExportConfig),
    CancelExport,
    /// 枠のないウィンドウをドラッグで動かす
    DragWindow,
    /// 独自のタイトルバーのボタン
    MinimizeWindow,
    ToggleMaximize,
    CloseWindow,
    /// ウィンドウの端をドラッグして大きさを変える
    ResizeWindow(winit::window::ResizeDirection),
    /// タイトルバーの右クリックで Windows のウィンドウメニューを出す (位置は egui の座標)
    WindowMenu([f32; 2]),
    /// ウィンドウの枠: "custom" (Lucid の枠) | "system" (OS 標準)
    SetWindowFrame(String),
    /// 全画面にするディスプレイ (空 = ウィンドウがあるディスプレイ)
    SetMonitor(String),
    ToggleOffline,
    Reanalyze,
}

pub struct UiState {
    pub view: ViewMode,
    /// マウスのボタンを押している間 (音量の保存をドラッグ後にまとめる)
    pub mouse_down: bool,
    /// Stage で操作 UI が見えている度合い (0..1)。HUD の位置などに使う
    pub stage_chrome_alpha: f32,
    /// Home の映像枠へ 3D ワイヤーを寄せる補間係数 (0=全画面中央, 1=Home の枠内)
    wire_home_blend: f32,
    /// Home の映像枠の中心 (NDC) とスケール
    home_viewport_ndc: ([f32; 2], f32),
    toast: Option<(String, Instant)>,
}

impl UiState {
    pub fn new(view: ViewMode) -> Self {
        Self {
            view,
            mouse_down: false,
            stage_chrome_alpha: 0.0,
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
    }

    /// 毎フレーム呼ぶ。3D ワイヤーを Home の映像枠へ滑らかに寄せる。
    pub fn update(&mut self, dt: f32) {
        let want_home = if self.view == ViewMode::Home { 1.0 } else { 0.0 };
        self.wire_home_blend += (want_home - self.wire_home_blend) * (1.0 - (-dt * 7.5).exp());
        if self.view != ViewMode::Stage {
            self.stage_chrome_alpha = 0.0;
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
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
