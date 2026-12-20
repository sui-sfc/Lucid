//! 設定ファイル (`%APPDATA%\Lucid\config.json`)。
//!
//! 無ければ既定値で作るので、利用者はそれを書き換えるか GUI 設定画面から変更できる。
//! 読めない・壊れているときは既定値で動く。
//! ```json
//! {
//!   "llm": { "enabled": true, "endpoint": null, "model": null, "timeout_secs": 180, "batch": 8 },
//!   "general": { "default_view": "home" },
//!   "visual": { "mode": "cyberwire", "theme": "original", "fx": "normal", "show_hud": true, "show_lyrics": true, "ui_theme": "standard" },
//!   "audio": { "volume": 0.85, "repeat": "all", "shuffle": false, "auto_next": true },
//!   "library": { "filter_lyrics": false, "recursive": true, "layout": "list" | "grid" | "albums" },
//!   "analysis": { "offline": false }
//! }
//! ```

use lucid_core::lyrics::llm::LlmConfig;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// ワイヤーアニメーションの動きの激しさプリセット。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionLevel {
    /// 静か・シルエット可読性最優先
    Calm,
    /// 標準・具象はくっきり、幾何形状は高速回転するメリハリ調整
    Balanced,
    /// ダイナミック・ライブ感強め
    Dynamic,
}

impl MotionLevel {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "calm" | "low" | "gentle" => Self::Calm,
            "dynamic" | "high" | "intense" => Self::Dynamic,
            _ => Self::Balanced,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Calm => "calm",
            Self::Balanced => "balanced",
            Self::Dynamic => "dynamic",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Calm => "CALM",
            Self::Balanced => "BALANCED",
            Self::Dynamic => "DYNAMIC",
        }
    }

    pub fn scale(self) -> f32 {
        match self {
            Self::Calm => 0.58,
            Self::Balanced => 1.0,
            Self::Dynamic => 1.42,
        }
    }
}

/// 描画モード・カラーテーマ・ポストエフェクト強度・表示トグルの保存設定。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VisualConfig {
    /// "cyberwire" | "cybergrid" | "aurora"
    pub mode: String,
    /// "cyberpunk" | "neontokyo" | "netrunner" | "original"
    pub theme: String,
    /// "normal" | "overdrive" | "minimal"
    pub fx: String,
    /// ワイヤーの動きの激しさ: "calm" | "balanced" | "dynamic"
    pub motion: String,
    /// 曲解析連動のカットイン・キネティック歌詞演出 (既定 true)
    pub lyric_kinetic: bool,
    /// ステージ画面でテレメトリ HUD とフレーム枠を表示する
    pub show_hud: bool,
    /// 歌詞を表示する
    pub show_lyrics: bool,
    /// 現在の歌詞の下に次の行を小さく表示する (既定 true)
    pub show_next_lyric: bool,
    /// 操作画面の UI テーマ: "standard" | "cyberpunk"
    pub ui_theme: String,
    /// 情景レイヤー (Scene Layer) を描く
    pub scene_layer: bool,
    /// Default Scene: "auto" (曲ごとに自動) または Scene ID ("rainy_city" など) で固定
    pub scene: String,
    /// Scene Intensity (0..1.5)
    pub scene_intensity: f32,
    /// Abstract Intensity: 抽象レイヤーを残す強さ (0..2、1 = 演出どおり)
    pub abstract_intensity: f32,
    /// Scene Resolution Scale: 情景の内部解像度 (0.25..1.0)
    pub scene_resolution_scale: f32,
    /// Color Saturation (0..2)
    pub saturation: f32,
    /// Camera Movement (0..1)
    pub camera_movement: f32,
    /// フィルムグレイン (0..1)
    pub film_grain: f32,
    /// 歌詞のワイヤーフレーム (最前面の 3D 線画) を描く
    pub wire_layer: bool,
    /// ワイヤーフレームの強さ (0..1.5)
    pub wire_intensity: f32,
    /// 前景の表現: "auto" | "wire" | "ribbon" | "constellation" | "bokeh" | "kaleidoscope"
    /// (オン・オフは wire_layer、強さは wire_intensity を共用する)
    pub foreground: String,
    /// 背景の円形リング: "auto" | "off" | "spectrum" | "twin" | "wave" | "dots" | "corona" | "geometric"
    pub ring: String,
    /// スキャン都市の計器表示 (時刻・テンポなど。映像の一部として描く)
    pub scan_hud: bool,
    /// スキャン都市: 今の歌詞をビルの壁面に光の点で刻む
    pub scan_lyrics: bool,
    /// スキャン都市: 一曲かけて街を横断し、最後は夜明けの郊外へ抜ける
    pub scan_route: bool,
}

impl VisualConfig {
    /// 情景レイヤーの設定 (範囲外の値は丸める)。
    pub fn scene_settings(&self) -> crate::visual::SceneSettings {
        let c = |x: f32, lo: f32, hi: f32, d: f32| if x.is_finite() { x.clamp(lo, hi) } else { d };
        crate::visual::SceneSettings {
            enabled: self.scene_layer,
            fixed: match self.scene.trim() {
                "" | "auto" => None,
                s => lucid_core::semantics::SceneId::parse(s),
            },
            scene_intensity: c(self.scene_intensity, 0.0, 1.5, 1.0),
            abstract_intensity: c(self.abstract_intensity, 0.0, 2.0, 1.0),
            film_grain: c(self.film_grain, 0.0, 1.0, 0.35),
            saturation: c(self.saturation, 0.0, 2.0, 1.0),
            camera_movement: c(self.camera_movement, 0.0, 1.0, 0.6),
            ring: match self.ring.trim() {
                "" | "auto" => crate::visual::Choice::Auto,
                "off" | "none" => crate::visual::Choice::Off,
                s => lucid_core::semantics::RingStyle::parse(s).map_or(crate::visual::Choice::Auto, crate::visual::Choice::Fixed),
            },
            foreground: if !self.wire_layer {
                crate::visual::Choice::Off
            } else {
                match self.foreground.trim() {
                    "auto" => crate::visual::Choice::Auto,
                    "off" | "none" => crate::visual::Choice::Off,
                    s => crate::visual::Choice::Fixed(lucid_core::semantics::ForegroundStyle::parse(s).unwrap_or_default()),
                }
            },
        }
    }

    /// ワイヤーフレームの表示倍率 (オフなら 0)。
    pub fn wire_scale(&self) -> f32 {
        if !self.wire_layer {
            return 0.0;
        }
        if self.wire_intensity.is_finite() { self.wire_intensity.clamp(0.0, 1.5) } else { 1.0 }
    }

    pub fn scene_scale(&self) -> f32 {
        if self.scene_resolution_scale.is_finite() { self.scene_resolution_scale.clamp(0.25, 1.0) } else { crate::render::DEFAULT_SCENE_SCALE }
    }
}

impl Default for VisualConfig {
    fn default() -> Self {
        Self {
            mode: "cyberwire".into(),
            theme: "original".into(),
            fx: "normal".into(),
            motion: "balanced".into(),
            lyric_kinetic: true,
            show_hud: true,
            scan_hud: true,
            scan_lyrics: true,
            scan_route: true,
            show_lyrics: true,
            show_next_lyric: true,
            ui_theme: "standard".into(),
            scene_layer: true,
            scene: "auto".into(),
            scene_intensity: 1.0,
            abstract_intensity: 1.0,
            scene_resolution_scale: crate::render::DEFAULT_SCENE_SCALE,
            saturation: 1.0,
            camera_movement: 0.6,
            film_grain: 0.35,
            wire_layer: true,
            wire_intensity: 1.0,
            foreground: "wire".into(),
            ring: "auto".into(),
        }
    }
}

/// 操作画面の UI テーマ (要件定義書 8.1)。映像のカラーテーマ (`visual::Theme`) とは別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiTheme {
    /// Premium / Minimal な標準デザイン
    Standard,
    /// v0.1 のサイバーパンク・ホログラム調
    Cyberpunk,
}

impl UiTheme {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "cyberpunk" | "cyber" => Self::Cyberpunk,
            _ => Self::Standard,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Cyberpunk => "cyberpunk",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Cyberpunk => "Cyberpunk",
        }
    }
}

/// リピートモード。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatMode {
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" | "list" => Self::All,
            "one" | "single" | "track" => Self::One,
            _ => Self::Off,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::All => "all",
            Self::One => "one",
        }
    }


    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

/// 音量と再生動作の保存設定。再生時の音量を記憶して次の曲・次回起動にも引き継ぐ。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    /// マスター音量 (0.0 ..= 1.5、既定 0.85)
    pub volume: f32,
    /// リピートモード: "off" | "all" | "one"
    pub repeat: String,
    /// シャッフル再生
    pub shuffle: bool,
    /// 曲終了時にライブラリの次の曲へ自動遷移する
    pub auto_next: bool,
    /// 出力バッファのフレーム数 (0 = デバイスの既定)。小さいほど遅れが減るが途切れやすい
    #[serde(default)]
    pub buffer_frames: u32,
    /// 出力デバイスの ID (None は Windows の既定のデバイス)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_device: Option<String>,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self { volume: 0.85, repeat: "all".into(), shuffle: false, auto_next: true, buffer_frames: 0, output_device: None }
    }
}

/// ライブラリの表示設定。登録フォルダと楽曲はライブラリ DB (`library_db`) に保存する。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryConfig {
    /// v0.1 の単一ライブラリフォルダ。起動時にライブラリ DB へ移す
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    /// 歌詞ファイルのある曲だけを表示するフィルタ (既定 false)
    pub filter_lyrics: bool,
    /// フォルダ追加時にサブフォルダも読み込む (既定 true)
    pub recursive: bool,
    /// 一覧の表示形式: "list" | "grid"
    pub layout: String,
    /// 同名の歌詞ファイルがある曲だけをライブラリに取り込む (既定 false)
    #[serde(default)]
    pub import_lyrics_only: bool,
    /// 未解析の曲を裏で順に解析しておく (既定 true)
    #[serde(default = "default_true")]
    pub background_analysis: bool,
}

impl Default for LibraryConfig {
    fn default() -> Self {
        Self { folder: None, filter_lyrics: false, recursive: true, layout: "list".into(), import_lyrics_only: false, background_analysis: true }
    }
}

/// 起動時の動作。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    /// 起動時に開く画面: "home" | "library" | "stage"
    pub default_view: String,
    /// 起動時のウィンドウ: "remember" (前回の大きさ) | "maximized" | "fullscreen"
    pub window_mode: String,
    /// 前回のウィンドウの大きさ (論理ピクセル)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_size: Option<[f64; 2]>,
    /// 起動時に前回の曲を続きから開く (一時停止で)
    pub resume_last: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_track: Option<PathBuf>,
    pub last_position: f64,
    /// 表示言語: "auto" (OS に合わせる) | "ja" | "en"
    pub language: String,
    /// 操作画面の文字の大きさ: "small" | "medium" | "large"
    pub ui_size: String,
    /// 文字の大きさをウィンドウの大きさに合わせる (既定オン。4K などで小さくなりすぎないように)
    pub ui_follow_window: bool,
    /// ウィンドウの枠: "custom" (Lucid のタイトルバー) | "system" (OS 標準の枠)
    pub window_frame: String,
    /// 全画面にするディスプレイ (モニター名)。空ならウィンドウがあるディスプレイ
    #[serde(skip_serializing_if = "String::is_empty")]
    pub monitor: String,
}

impl GeneralConfig {
    /// OS の枠を消して Lucid のタイトルバーを使うか
    pub fn custom_frame(&self) -> bool {
        self.window_frame != "system"
    }

    /// 操作画面の拡大率。`logical` はウィンドウの大きさ (Windows の拡大率を除いた論理ピクセル)。
    /// ウィンドウに合わせるときは 1280×760 を等倍とし、大きくなるほど控えめに (0.75 乗で) 拡大する。
    pub fn ui_zoom(&self, logical: (f32, f32)) -> f32 {
        let base = match self.ui_size.as_str() {
            "small" => 0.88,
            "large" => 1.2,
            _ => 1.0,
        };
        let follow = if self.ui_follow_window {
            let k = (logical.0 / 1280.0).min(logical.1 / 760.0).max(0.01);
            k.powf(0.75).clamp(0.85, 2.5)
        } else {
            1.0
        };
        (base * follow).clamp(0.6, 3.0)
    }
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self { default_view: "home".into(), window_mode: "remember".into(), window_size: None, resume_last: false, last_track: None, last_position: 0.0, language: "auto".into(), ui_size: "medium".into(), ui_follow_window: true, window_frame: "custom".into(), monitor: String::new() }
    }
}

/// 描画と性能の設定。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PerformanceConfig {
    /// 1 秒あたりの描画回数の上限 (0 = 制限なし)
    pub fps_limit: u32,
    /// 垂直同期 (画面のリフレッシュに合わせる)
    pub vsync: bool,
    /// ブルーム (発光) の強さの倍率
    pub bloom: f32,
    /// 使う GPU の名前 ("" = 高性能な GPU を自動で選ぶ)。再起動後に反映
    pub gpu: String,
    /// 解析キャッシュの上限 (MB)。超えたら古いものから消す
    pub cache_mb: u32,
    /// 画面の上に FPS と 1 フレームの時間を出す (確認用。F3 でも切り替え)
    pub show_fps: bool,
}

impl Default for PerformanceConfig {
    fn default() -> Self {
        Self { fps_limit: 0, vsync: true, bloom: 1.0, gpu: String::new(), cache_mb: 1024, show_fps: false }
    }
}

pub fn save_performance(p: &PerformanceConfig) {
    let p = p.clone();
    update(|c| c.performance = p);
}

/// 動画の書き出し (前回選んだ設定を覚えておく)。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportConfig {
    /// 短辺の画素数 (1080 / 1440 / 2160)。比率は `aspect` に従う
    pub height: u32,
    /// 画面比率: "16:9" (横) | "9:16" (縦 / Shorts) | "1:1" (正方形)
    pub aspect: String,
    /// 30 / 60
    pub fps: u32,
    /// "h264" | "hevc"
    pub codec: String,
    /// 映像のビットレート (Mbps)。0 は解像度と fps に合わせて自動
    pub bitrate_mbps: u32,
    /// スキャン都市の計器表示・ワイヤーの HUD 枠を入れる
    pub hud: bool,
    /// 歌詞を入れる
    pub lyrics: bool,
    /// 最後に書き出したフォルダ
    pub dir: Option<std::path::PathBuf>,
    /// 区間指定で切り抜き書き出しする (曲ごとの一時設定なので保存しない)
    #[serde(skip)]
    pub range_enabled: bool,
    /// 切り抜き開始時刻 (秒)
    #[serde(skip)]
    pub start_secs: f64,
    /// 切り抜き終了時刻 (秒。0 以下なら曲の最後まで)
    #[serde(skip)]
    pub end_secs: f64,
}

impl Default for ExportConfig {
    fn default() -> Self {
        Self {
            height: 2160,
            aspect: "16:9".into(),
            fps: 60,
            codec: "h264".into(),
            bitrate_mbps: 0,
            hud: true,
            lyrics: true,
            dir: None,
            range_enabled: false,
            start_secs: 0.0,
            end_secs: 0.0,
        }
    }
}

pub const EXPORT_HEIGHTS: [(u32, &str); 3] = [(1080, "1080p"), (1440, "1440p"), (2160, "4K")];
pub const EXPORT_ASPECTS: [(&str, &str); 3] = [("16:9", "16:9 (横)"), ("9:16", "9:16 (縦 / Shorts)"), ("1:1", "1:1 (正方形)")];

impl ExportConfig {
    pub fn size(&self) -> (u32, u32) {
        let short = EXPORT_HEIGHTS.iter().map(|e| e.0).find(|&v| v == self.height).unwrap_or(2160);
        match self.aspect.as_str() {
            "9:16" => (short, short * 16 / 9),
            "1:1" => (short, short),
            _ => (short * 16 / 9, short),
        }
    }

    pub fn fps(&self) -> u32 {
        if self.fps == 30 { 30 } else { 60 }
    }

    /// 自動のビットレート (Mbps)。YouTube の推奨アップロード設定 (SDR) の上のほうに合わせる
    pub fn auto_bitrate(&self) -> u32 {
        let high = self.fps() > 30;
        let (w, h) = self.size();
        match w.min(h) {
            1080 => if high { 12 } else { 8 },
            1440 => if high { 24 } else { 16 },
            _ => if high { 68 } else { 45 },
        }
    }

    /// 書き出す時間範囲 (開始秒, 終了秒)。区間指定がオフなら曲全体 `(0.0, duration)`。
    pub fn clip_range(&self, duration: f64) -> (f64, f64) {
        let dur = duration.max(0.0);
        if !self.range_enabled || dur <= 0.1 {
            return (0.0, dur);
        }
        let start = if self.start_secs.is_finite() { self.start_secs.clamp(0.0, (dur - 0.1).max(0.0)) } else { 0.0 };
        let end = if self.end_secs.is_finite() && self.end_secs > start + 0.1 {
            self.end_secs.clamp(start + 0.1, dur)
        } else {
            dur
        };
        (start, end)
    }

    pub fn bitrate(&self) -> u32 {
        if self.bitrate_mbps == 0 { self.auto_bitrate() } else { self.bitrate_mbps.clamp(2, 200) }
    }

    pub fn hevc(&self) -> bool {
        self.codec == "hevc"
    }
}

pub fn save_export(e: &ExportConfig) {
    let e = e.clone();
    update(|c| c.export = e);
}

/// Visual Stage の表示 (要件定義書 8.6)。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StageConfig {
    /// 表示モード: "standard" | "immersive" | "fullscreen" | "desktop"
    pub display: String,
    /// 歌詞の位置: "bottom" | "center"
    pub lyrics_position: String,
    /// Desktop モードの小窓の大きさ (論理ピクセル)
    pub desktop_size: [f64; 2],
    /// Desktop モードの小窓の位置 (物理ピクセル)。None は右下
    pub desktop_pos: Option<[i32; 2]>,
}

impl Default for StageConfig {
    fn default() -> Self {
        Self { display: "standard".into(), lyrics_position: "bottom".into(), desktop_size: [480.0, 270.0], desktop_pos: None }
    }
}

pub const STAGE_DISPLAYS: [(&str, &str); 4] =
    [("standard", "標準"), ("immersive", "没入"), ("fullscreen", "全画面"), ("desktop", "小窓 (常に手前)")];

pub fn save_stage(s: &StageConfig) {
    let s = s.clone();
    update(|c| c.stage = s);
}

/// 解析・ネットワーク歌詞取得の保存設定。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AnalysisConfig {
    /// true のとき LRCLIB によるオンライン歌詞検索を行わない
    pub offline: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// 起動時の動作
    pub general: GeneralConfig,
    /// ローカル LLM による歌詞解析
    pub llm: LlmConfig,
    /// 表示モード・カラーテーマ・ポストエフェクト設定
    pub visual: VisualConfig,
    /// 音量・連続再生・シャッフル・リピート設定
    pub audio: AudioConfig,
    /// フォルダライブラリ設定
    pub library: LibraryConfig,
    /// 音楽・歌詞解析設定
    pub analysis: AnalysisConfig,
    /// 歌詞ファイルの探し方
    #[serde(default)]
    pub lyrics: LyricsConfig,
    /// AI (LLM) の使い方と送るデータ
    #[serde(default)]
    pub ai: AiConfig,
    /// 描画と性能
    #[serde(default)]
    pub performance: PerformanceConfig,
    /// Visual Stage の表示
    #[serde(default)]
    pub stage: StageConfig,
    /// 動画の書き出し
    #[serde(default)]
    pub export: ExportConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    /// 選んだ Provider ("auto" | "ollama" | "lmstudio" | "llamacpp" | "openai" | "anthropic" | "custom")
    pub provider: String,
    /// 歌詞に加えて曲の解析結果 (BPM・キー・コード・区間・エネルギー) も送る
    pub send_music: bool,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self { provider: "auto".into(), send_music: true }
    }
}

/// Provider の一覧 (キー, 表示名, 既定のエンドポイント)。エンドポイントが None なら手元を自動で探す。
pub const AI_PROVIDERS: [(&str, &str, Option<&str>); 7] = [
    ("auto", "自動 (手元の LLM を探す)", None),
    ("ollama", "Ollama", Some("http://localhost:11434")),
    ("lmstudio", "LM Studio", Some("http://localhost:1234/v1")),
    ("llamacpp", "llama.cpp server", Some("http://localhost:8080/v1")),
    ("openai", "OpenAI 互換 API", Some("https://api.openai.com/v1")),
    ("anthropic", "Anthropic API", Some("https://api.anthropic.com")),
    ("custom", "その他 (URL を入力)", None),
];

pub fn save_ai(a: &AiConfig) {
    let a = a.clone();
    update(|c| c.ai = a);
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LyricsConfig {
    /// 音声ファイルの隣に無いときに探す歌詞フォルダ
    pub dir: Option<PathBuf>,
    /// 言語の好み ("" = 指定なし、"ja" なら `曲名.ja.lrc` を先に探す)
    pub lang: String,
}

impl LyricsConfig {
    /// 探す設定 (手入力した歌詞を保存するアプリ側の歌詞フォルダも必ず含める)。
    pub fn search(&self) -> lucid_core::lyrics::LyricsSearch {
        let mut dirs: Vec<PathBuf> = self.dir.iter().cloned().collect();
        dirs.extend(app_lyrics_dir());
        lucid_core::lyrics::LyricsSearch { dirs, lang: (!self.lang.is_empty()).then(|| self.lang.clone()) }
    }
}

/// 手入力した歌詞の保存先 (音楽フォルダに書けないとき)。
pub fn app_lyrics_dir() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("Lucid").join("lyrics"))
}

pub fn save_lyrics(l: &LyricsConfig) {
    let l = l.clone();
    update(|c| c.lyrics = l);
}

pub fn path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("Lucid").join("config.json"))
}

pub fn load() -> Config {
    let Some(p) = path() else { return Config::default() };
    let mut c = match std::fs::read(&p) {
        Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
        Err(_) => {
            let c = Config::default();
            save(&c);
            c
        }
    };
    migrate_api_key(&mut c);
    c.llm.api_key = crate::secret::load_llm_api_key();
    c
}

/// v0.1.0 は GUI で入力した API キーを設定ファイルに平文で保存していた。
/// 見つけたら資格情報マネージャーへ移し、設定ファイルから消す。移せなかったときはファイルを触らない。
fn migrate_api_key(c: &mut Config) {
    let Some(key) = c.llm.api_key.take().filter(|k| !k.trim().is_empty()) else { return };
    if !crate::secret::is_supported() {
        return;
    }
    match crate::secret::store_llm_api_key(Some(&key)) {
        Ok(()) => update(|f| f.llm.api_key = None),
        Err(e) => eprintln!("API キーを資格情報マネージャーへ移せません: {e:#}"),
    }
}

/// 既存ファイルを読んで指定した項目だけを書き戻す。
/// 起動オプション (`--llm-model` や `--offline` 等) の一時的な上書きを誤って永続化しないための仕組み。
/// ファイルが壊れていて読めないときは、利用者の書いた内容を消さないよう何もしない。
pub fn update(edit: impl FnOnce(&mut Config)) {
    let Some(p) = path() else { return };
    let mut c = match std::fs::read(&p) {
        Ok(b) => match serde_json::from_slice::<Config>(&b) {
            Ok(c) => c,
            Err(_) => return,
        },
        Err(_) => Config::default(),
    };
    edit(&mut c);
    save(&c);
}

pub fn save_visual(v: &VisualConfig) {
    let v = v.clone();
    update(|c| c.visual = v);
}

pub fn save_audio(a: &AudioConfig) {
    let a = a.clone();
    update(|c| c.audio = a);
}

pub fn save_library(l: &LibraryConfig) {
    let l = l.clone();
    update(|c| c.library = l);
}

pub fn save_general(g: &GeneralConfig) {
    let g = g.clone();
    update(|c| c.general = g);
}

pub fn save_llm_enabled(enabled: bool) {
    update(|c| c.llm.enabled = enabled);
}

/// LLM の設定のうち、`changed` で指定した欄 (画面で書き換えた欄) だけを書き戻す。
/// 起動オプション (`--llm-model` / `--llm-endpoint` / `--llm-api-key`) で一時的に渡した値は、
/// 画面で書き換えない限り保存しない。API キーは設定ファイルではなく資格情報マネージャーに保存する。
pub fn save_llm(llm: &LlmConfig, changed: LlmChanged) {
    let enabled = llm.enabled;
    let endpoint = llm.endpoint.clone();
    let model = llm.model.clone();
    let api_key = llm.api_key.clone();
    update(|c| {
        c.llm.enabled = enabled;
        if changed.endpoint {
            c.llm.endpoint = endpoint;
        }
        if changed.model {
            c.llm.model = model;
        }
        // API キーは設定ファイルに書かない (資格情報マネージャーに保存する)
        c.llm.api_key = None;
    });
    if changed.api_key
        && let Err(e) = crate::secret::store_llm_api_key(api_key.as_deref())
    {
        eprintln!("{e:#}");
    }
}

/// 画面で書き換えた LLM の設定欄。
#[derive(Debug, Clone, Copy, Default)]
pub struct LlmChanged {
    pub endpoint: bool,
    pub model: bool,
    pub api_key: bool,
}

pub fn save_offline(offline: bool) {
    update(|c| c.analysis.offline = offline);
}

pub fn save(c: &Config) {
    let Some(p) = path() else { return };
    if let (Some(dir), Ok(json)) = (p.parent(), serde_json::to_string_pretty(c)) {
        let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&p, json));
    }
}

fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_zoom_follows_window_and_size() {
        let mut g = GeneralConfig::default();
        assert!((g.ui_zoom((1280.0, 760.0)) - 1.0).abs() < 1e-3);
        // 4K を 100% で使うと大きくなる
        let z4k = g.ui_zoom((3840.0, 2160.0));
        assert!(z4k > 2.0 && z4k <= 2.5, "{z4k}");
        g.ui_size = "large".into();
        assert!(g.ui_zoom((1280.0, 760.0)) > 1.1);
        g.ui_follow_window = false;
        g.ui_size = "medium".into();
        assert_eq!(g.ui_zoom((3840.0, 2160.0)), 1.0);
    }

    #[test]
    fn defaults_show_all_tracks_and_preserve_volume() {
        let cfg = Config::default();
        assert!(!cfg.library.filter_lyrics);
        assert!(cfg.library.recursive);
        assert_eq!(UiTheme::parse(&cfg.visual.ui_theme), UiTheme::Standard);
        assert!((cfg.audio.volume - 0.85).abs() < 1e-6);
        assert_eq!(RepeatMode::parse(&cfg.audio.repeat), RepeatMode::All);
    }

    #[test]
    fn legacy_json_loads_with_safe_defaults() {
        let legacy = r#"{ "llm": { "enabled": false }, "visual": { "mode": "aurora" } }"#;
        let cfg: Config = serde_json::from_str(legacy).unwrap();
        assert!(!cfg.llm.enabled);
        assert_eq!(cfg.visual.mode, "aurora");
        assert!(cfg.visual.show_hud);
        assert!(cfg.visual.show_lyrics);
        assert!(cfg.visual.show_next_lyric);
        assert!(!cfg.library.filter_lyrics);
        assert!((cfg.audio.volume - 0.85).abs() < 1e-6);
    }

    #[test]
    fn v01_library_folder_is_read_for_migration() {
        let v01 = r#"{ "library": { "folder": "C:/Music", "lyrics_only": true, "recursive": false } }"#;
        let cfg: Config = serde_json::from_str(v01).unwrap();
        assert_eq!(cfg.library.folder.as_deref(), Some(std::path::Path::new("C:/Music")));
        assert!(!cfg.library.recursive);
        assert!(!cfg.library.filter_lyrics);
    }

    #[test]
    fn export_aspect_and_clip_range_work() {
        let mut e = ExportConfig { height: 1080, aspect: "9:16".into(), fps: 60, ..Default::default() };
        assert_eq!(e.size(), (1080, 1920));
        assert_eq!(e.auto_bitrate(), 12);
        e.aspect = "1:1".into();
        assert_eq!(e.size(), (1080, 1080));
        assert_eq!(e.clip_range(120.0), (0.0, 120.0));
        e.range_enabled = true;
        e.start_secs = 45.0;
        e.end_secs = 75.0;
        assert_eq!(e.clip_range(120.0), (45.0, 75.0));
        e.end_secs = 0.0;
        assert_eq!(e.clip_range(120.0), (45.0, 120.0));
    }
}
