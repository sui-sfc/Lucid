//! 再生位置から「今この瞬間の見た目のパラメータ」を作る層。
//!
//! Visual Score (曲全体の台本) とリアルタイムスペクトル (細かい揺れ) を合わせて、
//! シェーダーに渡す値 ([`Globals`]) と粒子 ([`Particle`]) を毎フレーム更新する。
//! GPU には依存しないので、演出の調整はこのファイルとシェーダーで完結する。

use bytemuck::{Pod, Zeroable};
use lucid_core::VisualScore;
use lucid_core::lyrics::lexicon::Motif;
use lucid_core::score::{CueKind, OnsetKind, index_at};
use lucid_core::semantics::{self, ForegroundStyle, RingStyle, SceneEnv, SceneId};
use lucid_core::spectrum::BANDS;
use std::sync::Arc;

use crate::city::{CityAudioInput, CityFrame, CityGeometry, CityPalette, CityPlan, CityProfile, LyricWall, ProjCam};

/// 描画モード (V キーで切替)。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VisualMode {
    /// サイバー空間グリッド + 歌詞の 3D ワイヤーフレームが主役 (既定)
    CyberWire,
    /// フルパワーのサイバーパンク空間 (3D グリッド・EQ 都市・サイバーサン + 控えめワイヤー)
    CyberGrid,
    /// オーロラ流体 + スペクトルリング (HDR ブルーム対応)
    Aurora,
    /// 線画の街を光が走査する SF ブリーフィング風 (情景をスキャン都市に固定する)
    ScanCity,
}

impl VisualMode {
    pub fn next(self) -> Self {
        match self {
            VisualMode::CyberWire => VisualMode::CyberGrid,
            VisualMode::CyberGrid => VisualMode::Aurora,
            VisualMode::Aurora => VisualMode::ScanCity,
            VisualMode::ScanCity => VisualMode::CyberWire,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            VisualMode::CyberWire => "CYBER WIRE",
            VisualMode::CyberGrid => "CYBER GRID",
            VisualMode::Aurora => "AURORA",
            VisualMode::ScanCity => "SCAN CITY",
        }
    }

    pub fn shader_id(self) -> f32 {
        match self {
            VisualMode::CyberWire => 0.0,
            VisualMode::CyberGrid => 1.0,
            VisualMode::Aurora => 2.0,
            // 背景は街が覆うので CYBER WIRE と同じ抽象背景を使う
            VisualMode::ScanCity => 0.0,
        }
    }

    pub fn shows_wire(self) -> bool {
        !matches!(self, VisualMode::Aurora)
    }

    pub fn key(self) -> &'static str {
        match self {
            VisualMode::CyberWire => "cyberwire",
            VisualMode::CyberGrid => "cybergrid",
            VisualMode::Aurora => "aurora",
            VisualMode::ScanCity => "scancity",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cyberwire" | "wire" => Some(VisualMode::CyberWire),
            "cybergrid" | "grid" | "cyber" => Some(VisualMode::CyberGrid),
            "aurora" => Some(VisualMode::Aurora),
            "scancity" | "scan_city" | "scan" => Some(VisualMode::ScanCity),
            _ => None,
        }
    }
}

/// カラーテーマ (T キーで切替)。曲のキー・モチーフ配色をベースにしつつ世界観を整える。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    /// エレクトリック・シアン × ネオンマゼンタ × ディープミッドナイト (既定)
    Cyberpunk,
    /// ネオン東京: クリムゾン・ピンク × シアン × ゴールド
    NeonTokyo,
    /// ネットランナー端末: 漆黒 × エメラルドグリーン × アシッドシアン
    Matrix,
    /// 曲のキー・モチーフ本来の OKLCH 配色
    Original,
}

impl Theme {
    pub fn next(self) -> Self {
        match self {
            Theme::Cyberpunk => Theme::NeonTokyo,
            Theme::NeonTokyo => Theme::Matrix,
            Theme::Matrix => Theme::Original,
            Theme::Original => Theme::Cyberpunk,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Theme::Cyberpunk => "CYBERPUNK",
            Theme::NeonTokyo => "NEON TOKYO",
            Theme::Matrix => "NETRUNNER",
            Theme::Original => "ORIGINAL",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Theme::Cyberpunk => "cyberpunk",
            Theme::NeonTokyo => "neontokyo",
            Theme::Matrix => "netrunner",
            Theme::Original => "original",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cyberpunk" | "cyber" => Some(Theme::Cyberpunk),
            "neontokyo" | "tokyo" | "neon" => Some(Theme::NeonTokyo),
            "netrunner" | "matrix" => Some(Theme::Matrix),
            "original" | "classic" => Some(Theme::Original),
            _ => None,
        }
    }
}

/// ポストエフェクト (グリッチ・色収差・スキャンライン) の強度 (G キーで切替)。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FxLevel {
    Normal,
    Overdrive,
    Minimal,
}

impl FxLevel {
    pub fn next(self) -> Self {
        match self {
            FxLevel::Normal => FxLevel::Overdrive,
            FxLevel::Overdrive => FxLevel::Minimal,
            FxLevel::Minimal => FxLevel::Normal,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FxLevel::Normal => "NORMAL",
            FxLevel::Overdrive => "OVERDRIVE",
            FxLevel::Minimal => "MINIMAL",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            FxLevel::Normal => "normal",
            FxLevel::Overdrive => "overdrive",
            FxLevel::Minimal => "minimal",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "normal" | "default" => Some(FxLevel::Normal),
            "overdrive" | "high" | "max" => Some(FxLevel::Overdrive),
            "minimal" | "low" | "off" => Some(FxLevel::Minimal),
            _ => None,
        }
    }

    pub fn glitch_scale(self) -> f32 {
        match self {
            FxLevel::Normal => 1.0,
            FxLevel::Overdrive => 1.65,
            FxLevel::Minimal => 0.15,
        }
    }

    pub fn bloom_strength(self) -> f32 {
        match self {
            FxLevel::Normal => 0.85,
            FxLevel::Overdrive => 1.15,
            FxLevel::Minimal => 0.45,
        }
    }
}

/// シェーダーの `Globals` と同じ並び (すべて vec4 にして詰め物の問題を避ける)。
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Globals {
    /// 画面幅, 高さ, 映像の時間 (テンポで速さが変わる), 曲の再生位置
    pub res_time: [f32; 4],
    /// 拍内の位相, 拍のパルス, 小節内の位相, 小節頭のパルス
    pub beat: [f32; 4],
    /// 音量, 低域, 中域, 高域
    pub energy: [f32; 4],
    /// 明るさ (スペクトル重心), オンセットのパルス, 溜め (0..1), ドロップ (0..1)
    pub feel: [f32; 4],
    /// 快さ, 激しさ, ブレイク (0..1), コードによる色相ずらし (ラジアン)
    pub mood: [f32; 4],
    pub col_bg: [f32; 4],
    pub col_main: [f32; 4],
    pub col_accent: [f32; 4],
    /// フェードイン, 再生中か, 歌詞の表示中 (0..1), ワイヤー主役度 (0..1)
    pub misc: [f32; 4],
    /// 深掘り音楽解析: ノイズ感, パーカッシブ, ボーカル存在感, 和声緊張度
    pub cyber: [f32; 4],
    /// 追加パルス: 主旋律ピッチ, 転調パルス, スネアパルス, キックパルス
    pub pulse: [f32; 4],
    /// 表現設定: モードID (0/1/2), グリッチ強度, テーマID, ブルーム強度
    pub fx: [f32; 4],
    /// 追加解析情報: 構造変化新規性, 1小節の拍数 (3/4), サブベース, 情景レイヤーの出現度
    pub extra: [f32; 4],
    pub spectrum: [[f32; 4]; BANDS / 4],
}

/// Scene Layer と Atmosphere Layer に渡す値 (scene.wgsl / composite.wgsl / post.wgsl の `SceneU` と同じ並び)。
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct SceneUniform {
    /// シーン a, シーン b, 混ぜ具合 (0 = a .. 1 = b), 情景の出現度
    pub ids: [f32; 4],
    /// density, fog, light, motion
    pub env_a: [f32; 4],
    pub env_b: [f32; 4],
    /// 種 a (0..1), 種 b (0..1), カメラの動き, カメラの強さ
    pub seeds: [f32; 4],
    /// 光源 (x, y, 大きさ, 強さ)
    pub light_a: [f32; 4],
    pub light_b: [f32; 4],
    /// 色温度, 彩度, コントラスト, 暗部の持ち上げ
    pub grade: [f32; 4],
    /// 抽象を残す量, 情景の強さ (合成時の係数), カメラの時間, フィルムグレイン
    pub misc: [f32; 4],
    /// 光芒の強さ, 霧の高さ, 背景のサイバー都市を見せる量, リングの小節頭の加速 (累積の角度)
    pub atmo: [f32; 4],
    /// 霧の色 (rgb), 霧の量
    pub fog_col: [f32; 4],
    /// リング: 型 a, 型 b, 混ぜ具合, リングの強さ (0 = 描かない)
    pub ring: [f32; 4],
    /// 前景: 型 (ForegroundStyle の番号), 強さ, 種 (0..1), コードの色相
    pub fg: [f32; 4],
    /// 主旋律の高さ (0..1) を 0.25 秒ごとに 32 点。[0] が 2 秒前、[8] が現在、[31] が約 6 秒先
    pub melody: [[f32; 4]; 8],
    /// 音量の履歴 32 点 (0.125 秒ごと。[0] が現在、[31] が約 4 秒前)
    pub hist: [[f32; 4]; 8],
    /// 直近の強拍 6 つ: 経過秒 (無ければ 99), 強さ, 位置の種 x, y (0..1)
    pub drops: [[f32; 4]; 6],
    /// 歌詞が映っている画面の範囲 (0..1 の x0, y0, x1, y1)。ポストプロセスはここをにじませない。描画の直前に入れる
    pub calm: [f32; 4],
}

/// 設定の「自動 / 固定 / オフ」。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice<T> {
    Auto,
    Fixed(T),
    Off,
}

/// 情景レイヤーの設定 (Settings の映像設定)。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneSettings {
    /// 情景レイヤーを描くか
    pub enabled: bool,
    /// None = 曲ごとに自動 (Visual Score)、Some = 常にこのシーン
    pub fixed: Option<SceneId>,
    /// 情景の強さ (0..1.5)
    pub scene_intensity: f32,
    /// 抽象レイヤー (既存の背景) を残す強さ (0..2、1 = 演出家の指定どおり)
    pub abstract_intensity: f32,
    /// フィルムグレイン (0..1)
    pub film_grain: f32,
    /// 彩度 (0..2、1 = そのまま)
    pub saturation: f32,
    /// カメラの動きの大きさ (0..1)
    pub camera_movement: f32,
    /// 背景の円形リング
    pub ring: Choice<RingStyle>,
    /// 前景の表現
    pub foreground: Choice<ForegroundStyle>,
}

impl Default for SceneSettings {
    fn default() -> Self {
        Self { enabled: true, fixed: None, scene_intensity: 1.0, abstract_intensity: 1.0, film_grain: 0.35, saturation: 1.0, camera_movement: 0.6, ring: Choice::Auto, foreground: Choice::Fixed(ForegroundStyle::Wire) }
    }
}

/// シーンごとの見え方の既定値 (光源・光芒・色調・霧)。
struct SceneLook {
    light: [f32; 4],
    rays: f32,
    grade: [f32; 4],
    fog: [f32; 3],
    fog_amount: f32,
    fog_height: f32,
}

fn scene_look(scene: SceneId, seed: f32, env: SceneEnv, aspect: f32) -> SceneLook {
    let lw = 0.6 + 0.4 * env.light;
    let fr = |k: f32| (seed * k).fract();
    match scene {
        SceneId::RainyCity => SceneLook {
            light: [0.0, 0.35, 0.0, 0.0],
            rays: 0.12,
            grade: [-0.35, 1.05, 1.05, 0.02],
            fog: [0.09, 0.09, 0.13],
            fog_amount: 0.3 * env.fog,
            fog_height: -0.35,
        },
        SceneId::DeepOcean => SceneLook {
            light: [(fr(1.0) - 0.5) * aspect * 0.8, 1.25, 0.0, lw],
            rays: 0.9,
            grade: [-0.6, 0.95, 1.0, 0.04],
            fog: [0.015, 0.09, 0.12],
            fog_amount: 0.4 * env.fog,
            fog_height: -0.2,
        },
        SceneId::NightSky => SceneLook {
            light: [(fr(1.0) * 1.6 - 0.8) * aspect * 0.7, 0.42 + 0.25 * fr(7.0), 0.085, lw],
            rays: 0.35,
            grade: [-0.4, 0.95, 1.08, 0.01],
            fog: [0.04, 0.045, 0.08],
            fog_amount: 0.15 * env.fog,
            fog_height: -0.6,
        },
        SceneId::Forest => SceneLook {
            light: [(-0.55 + 0.4 * fr(1.0)) * aspect, 1.1, 0.0, lw],
            rays: 0.95,
            grade: [0.1, 1.0, 1.0, 0.03],
            fog: [0.12, 0.2, 0.14],
            fog_amount: 0.3 * env.fog,
            fog_height: -0.3,
        },
        SceneId::Mountain => SceneLook {
            light: [(fr(1.0) - 0.5) * 0.8 * aspect, 0.05 + 0.1 * fr(3.0), 0.11, lw],
            rays: 0.75,
            grade: [0.25, 1.0, 1.04, 0.02],
            fog: [0.16, 0.15, 0.2],
            fog_amount: 0.18 * env.fog,
            fog_height: -0.4,
        },
        SceneId::Sunset => SceneLook {
            light: [(fr(1.0) - 0.5) * 0.6 * aspect, -0.08, 0.16, lw],
            rays: 0.9,
            grade: [0.7, 1.12, 1.05, 0.02],
            fog: [0.4, 0.22, 0.2],
            fog_amount: 0.22 * env.fog,
            fog_height: -0.3,
        },
        SceneId::ScanCity => SceneLook {
            light: [0.0, 0.0, 0.0, 0.0],
            rays: 0.0,
            grade: [-0.25, 0.9, 1.08, 0.0],
            fog: [0.02, 0.025, 0.035],
            fog_amount: 0.0,
            fog_height: -1.0,
        },
        SceneId::AbstractVoid => SceneLook {
            light: [0.0, 0.0, 0.0, 0.0],
            rays: 0.0,
            grade: [0.0, 1.0, 1.0, 0.0],
            fog: [0.0; 3],
            fog_amount: 0.0,
            fog_height: -1.0,
        },
    }
}

fn seed01(seed: u32) -> f32 {
    (seed >> 8) as f32 / (1u32 << 24) as f32
}

fn lerp4(a: [f32; 4], b: [f32; 4], k: f32) -> [f32; 4] {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k, a[3] + (b[3] - a[3]) * k]
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Particle {
    /// 位置 (x は -aspect..aspect, y は -1..1)
    pub pos: [f32; 2],
    pub vel: [f32; 2],
    pub color: [f32; 4],
    /// 大きさ, 形 (0 丸, 1 線, 2 星, 3 花びら, 4 ネオン六角片, 5 デジタルデータ片), 回転, 寿命の残り (0..1)
    pub params: [f32; 4],
}

const MAX_PARTICLES: usize = 4500;

struct Sim {
    p: Particle,
    life: f32,
    max_life: f32,
    spin: f32,
    gravity: f32,
    drag: f32,
}

/// 粒子の振る舞い。歌詞のモチーフから選ぶ (歌詞が無ければ Cyber)。
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Style {
    Burst,
    Rain,
    Snow,
    Rise,
    Petals,
    Sparkle,
    Drift,
    Cyber,
    Slash,
}

impl Style {
    pub fn from_motif(m: Option<Motif>) -> Self {
        match m {
            Some(Motif::Rain | Motif::Tears) => Style::Rain,
            Some(Motif::Snow) => Style::Snow,
            Some(Motif::Fire | Motif::Sun) => Style::Rise,
            Some(Motif::Flower | Motif::Heart) => Style::Petals,
            Some(Motif::Star | Motif::Night | Motif::Moon | Motif::Dream | Motif::Mirror) => Style::Sparkle,
            Some(Motif::Wind | Motif::Sea) => Style::Drift,
            Some(Motif::Cyber | Motif::City | Motif::World) => Style::Cyber,
            Some(Motif::Blade) => Style::Slash,
            None => Style::Cyber,
        }
    }
}

pub struct VisualState {
    pub globals: Globals,
    sims: Vec<Sim>,
    pub particles: Vec<Particle>,
    visual_time: f32,
    last_t: f64,
    beat_pulse: f32,
    down_pulse: f32,
    onset_pulse: f32,
    kick_pulse: f32,
    snare_pulse: f32,
    mod_pulse: f32,
    hue: f32,
    lyric_presence: f32,
    fade_in: f32,
    rng: u32,
    pub style: Style,
    pub mode: VisualMode,
    pub theme: Theme,
    pub fx_level: FxLevel,
    /// 設定のブルーム (発光) の強さの倍率 (既定 1)
    pub bloom_scale: f32,
    /// 歌詞ワイヤーの表示倍率 (Settings のオン・オフと強さ。0 で非表示)
    pub wire_user: f32,
    /// ワイヤー表示のなめらかな遷移 (0..1)
    pub wire_mode: f32,
    wire_target: f32,
    /// 曲全体の代表モチーフ
    song_motif: Option<Motif>,
    /// Scene Layer / Atmosphere Layer に渡す値
    pub scene: SceneUniform,
    pub scene_settings: SceneSettings,
    /// 情景の出現度 (設定の切り替えをなめらかにする)
    scene_presence: f32,
    /// 抽象背景のサイバー都市を見せる量 (雨の都市の情景か、情景がオフのときだけ 1)
    city_vis: f32,
    /// 二重反転リングの小節頭の加速ぶん (連続して増えるだけなので途中で飛ばない)
    ring_surge: f32,
    /// 情景のカメラの時間 (溜めで速くなる)
    scene_cam_time: f32,
    /// いま主に見えているシーン (Home の表示用)
    pub current_scene: Option<SceneId>,
    /// ブレイク直前の減衰 (0..1)
    pre_break: f32,
    /// いま描いている前景の型 (None = 前景なし)
    pub foreground: Option<ForegroundStyle>,
    /// スキャン都市の街 (曲の種から作る。描画側は seed が変わったら載せ直す)
    pub city_geo: Option<Arc<CityGeometry>>,
    city_plan: Option<CityPlan>,
    /// スキャン都市のこのフレームの見え方 (見えていなければ None)
    pub city: Option<CityFrame>,
    /// アルバムアートを投影できるか (描画側に画像があるとき main が立てる)
    pub city_art: bool,
    /// スキャン都市: 歌詞を壁に刻むか (設定)
    pub scan_lyrics: bool,
    /// スキャン都市: 一曲で街を横断する飛行ルートを使うか (設定)
    pub scan_route: bool,
    /// スキャン都市: 壁に刻む歌詞 (描画側は key が変わったら点を作り直す)
    pub city_lyric: Option<CityLyric>,
    /// 歌詞の置き場所が見つからなかった行と時刻 (毎フレーム探し直さない)
    city_lyric_miss: Option<(u64, f64)>,
}

/// スキャン都市の壁に刻む歌詞の行。
#[derive(Clone, Debug)]
pub struct CityLyric {
    /// 行とカットの組から作る識別子
    pub key: u64,
    pub text: String,
    pub wall: LyricWall,
    /// この壁に刻んだ時刻 (置き場所が遅れて見つかったときは、ここから浮かび上がる)
    pub shown_at: f64,
    /// 刻んだときのカメラの位置 (ここからの動きに合わせて、歌詞を少し動かす)
    pub eye0: [f32; 3],
    /// 刻み継ぎ (ビルの谷間など、壁や空中に置ける所が無いとき): 単語ごとの刻む時刻とカメラ
    pub relay: Vec<RelayWord>,
}

/// 刻み継ぐ歌詞の 1 語。歌う時刻の少し後のカメラから前方の壁・路面へ刻む (刻んだ文字はその場に残る)。
/// 歌う少し前に前方に現れ、近づくにつれて形がそろい、歌う時刻のすぐ後に正しく読め、そのあと後ろへ流れ去る
#[derive(Clone, Debug)]
pub struct RelayWord {
    pub text: String,
    /// 現れる時刻と消える時刻 (行の頭からの秒)
    pub t0: f32,
    pub t1: f32,
    /// 刻むカメラと、その前の仮の面
    pub cam: ProjCam,
    pub panel: LyricWall,
    /// 語の最初の刻み (字を読む順に流れるように出す)。刻み直しは前の刻みと重ねて入れ替える
    pub sweep: bool,
}

/// 行を刻み継ぐ単位に分ける: (文字, 歌い出しの時刻)。単語の時刻 (拡張 LRC) があればそれを使い、
/// 無ければ空白で区切って文字数で行の 9 割に割り振る。空白の無い長い行 (日本語など) は 5 文字ほどずつ
fn relay_chunks(ln: &lucid_core::lyrics::LyricLine, start: f64, end: f64) -> Vec<(String, f64)> {
    let words: Vec<(String, f64)> = ln.words.iter().filter(|w| !w.text.trim().is_empty()).map(|w| (w.text.trim().to_string(), w.t)).collect();
    if words.len() > 1 {
        let mut out: Vec<(String, f64)> = Vec::new();
        for (w, t) in words {
            match out.last_mut() {
                Some(l) if l.0.chars().count() < 3 || w.chars().count() < 3 => {
                    join_word(&mut l.0, &w);
                }
                _ => out.push((w, t)),
            }
        }
        return out;
    }
    let mut parts: Vec<String> = ln.text.split_whitespace().map(str::to_string).collect();
    // 空白の無い長い語 (日本語など) は、意味の切れ目らしい所で 3〜7 文字ずつに分ける
    parts = parts.into_iter().flat_map(|p| split_phrase(&p)).collect();
    // 2 文字以下の語 ("UP" など) は隣の語とまとめる (短い語だけが奥で小さく見えないように)
    let mut merged: Vec<String> = Vec::new();
    for p in parts {
        match merged.last_mut() {
            Some(l) if l.chars().count() < 3 || p.chars().count() < 3 => {
                join_word(l, &p);
            }
            _ => merged.push(p),
        }
    }
    let parts = merged;
    let total: usize = parts.iter().map(|p| p.chars().count().max(1)).sum::<usize>().max(1);
    let span = (end - start) * 0.9;
    let mut acc = 0usize;
    parts
        .into_iter()
        .map(|p| {
            let t = start + span * acc as f64 / total as f64;
            acc += p.chars().count().max(1);
            (p, t)
        })
        .collect()
}

fn add3(a: [f32; 3], d: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] + d[0] * k, a[1] + d[1] * k, a[2] + d[2] * k]
}

/// 空白の無い 7 文字を超える語を、3〜7 文字ずつに分ける。切れ目は句読点の後、助詞などのひらがなの後で
/// 漢字・カタカナが始まる所を選び、漢字どうし・カタカナどうしの間や、小さい字・長音の前では切らない
fn split_phrase(p: &str) -> Vec<String> {
    let cs: Vec<char> = p.chars().collect();
    if cs.len() <= 7 {
        return vec![p.to_string()];
    }
    let hira = |c: char| ('\u{3041}'..='\u{309F}').contains(&c);
    let kata = |c: char| ('\u{30A0}'..='\u{30FF}').contains(&c);
    let kanji = |c: char| ('\u{4E00}'..='\u{9FFF}').contains(&c) || c == '々';
    let score = |i: usize| -> i32 {
        let (a, b) = (cs[i - 1], cs[i]);
        if "ゃゅょぁぃぅぇぉっャュョァィゥェォッー、。！？!?".contains(b) {
            return -100;
        }
        if "、。！？!?…".contains(a) {
            return 4;
        }
        if hira(a) && (kanji(b) || kata(b)) {
            return 3;
        }
        if "をにがはでとへのもや".contains(a) && hira(b) {
            return 1;
        }
        if kanji(a) && kanji(b) || kata(a) && kata(b) {
            return -50;
        }
        0
    };
    let mut out = Vec::new();
    let mut s = 0;
    while cs.len() - s > 7 {
        let hi = (s + 7).min(cs.len() - 3);
        let lo = (s + 3).min(hi);
        let cut = (lo..=hi).max_by_key(|&i| score(i) * 10 - (i as i32 - (s as i32 + 5)).abs()).unwrap_or(hi);
        out.push(cs[s..cut].iter().collect());
        s = cut;
    }
    out.push(cs[s..].iter().collect());
    out
}

/// 短い語を隣の語につなぐ。英字どうしは空白をはさみ、日本語などはそのままつなぐ
fn join_word(a: &mut String, b: &str) {
    if a.chars().last().is_some_and(|c| c.is_ascii_alphanumeric()) && b.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) {
        a.push(' ');
    }
    a.push_str(b);
}

/// 同じ語を刻み直す間隔 (秒)。測定 (谷間の高速ルート 7 語) で 1 語の読める時間が平均 1.6 秒・最短 0.7 秒
const RELAY_STEP: f64 = 0.35;

/// 刻み継ぐ語の仮の面。短い語は面を縦に広げ、文字が面の横幅を使い切れるようにする (奥で小さくならない)。
/// 日本語などは縦書きにして画面の真ん中に縦長に置く (谷間の奥の縦長のビルの正面に、縦看板のように刻まれる)
fn relay_panel(cam: &ProjCam, aspect: f32, text: &str) -> LyricWall {
    let mut w = cam.panel(aspect);
    let c = w.center();
    let wide = text.chars().filter(|c| !c.is_whitespace() && !c.is_ascii()).count();
    // 縦書きは見下ろしすぎていないときだけ (真上から見ると縦の看板は細長くつぶれる)
    if wide * 2 >= text.chars().filter(|c| !c.is_whitespace()).count().max(1) && cam.fwd[1] > -0.45 {
        // 縦書き: 地平線 (画面の真ん中) から上の、画面の高さの 4 割強に収める。1 字は画面の高さの 16% まで
        let n = text.chars().filter(|c| !c.is_whitespace()).count().max(1) as f32;
        let screen_h = w.width * 2.0 / aspect.max(0.1);
        let ch = (screen_h * 0.42 / n / 1.08).min(screen_h * 0.16);
        w.width = ch * 1.1;
        w.height = ch * 1.08 * n;
        w.vertical = true;
        // 字の下端を地平線の少し上に (谷間の奥のビルの正面に当たり、地面に埋もれない)
        let lift = w.height * 0.5 + screen_h * 0.02;
        let c = add3(c, w.up, lift);
        w.origin = std::array::from_fn(|a| c[a] - w.right[a] * w.width * 0.5 - w.up[a] * w.height * 0.5);
        return w;
    } else {
        let n = text.chars().map(|c| if c.is_ascii() { 1.0 } else { 1.6 }).sum::<f32>().max(1.0);
        w.height = (w.width * 1.2 / n).clamp(w.height, w.width * 0.5);
    }
    w.origin = std::array::from_fn(|a| c[a] - w.right[a] * w.width * 0.5 - w.up[a] * w.height * 0.5);
    w
}

impl VisualState {
    pub fn new() -> Self {
        Self {
            globals: Globals::zeroed(),
            sims: Vec::with_capacity(MAX_PARTICLES),
            particles: Vec::with_capacity(MAX_PARTICLES),
            visual_time: 0.0,
            last_t: 0.0,
            beat_pulse: 0.0,
            down_pulse: 0.0,
            onset_pulse: 0.0,
            kick_pulse: 0.0,
            snare_pulse: 0.0,
            mod_pulse: 0.0,
            hue: 0.0,
            lyric_presence: 0.0,
            fade_in: 0.0,
            rng: 0x1234_5678,
            style: Style::Cyber,
            mode: VisualMode::CyberWire,
            theme: Theme::Cyberpunk,
            fx_level: FxLevel::Normal,
            bloom_scale: 1.0,
            wire_user: 1.0,
            wire_mode: 1.0,
            wire_target: 1.0,
            song_motif: None,
            scene: SceneUniform::zeroed(),
            scene_settings: SceneSettings::default(),
            scene_presence: 0.0,
            city_vis: 1.0,
            ring_surge: 0.0,
            scene_cam_time: 0.0,
            current_scene: None,
            pre_break: 0.0,
            foreground: Some(ForegroundStyle::Wire),
            city_geo: None,
            city_plan: None,
            city: None,
            city_art: false,
            scan_lyrics: true,
            scan_route: true,
            city_lyric: None,
            city_lyric_miss: None,
        }
    }

    /// Scene Layer を描くか (描かないフレームはパスごと省く)。
    pub fn scene_active(&self) -> bool {
        self.scene.misc[1] > 0.002
    }

    /// 型 1〜5 のリング (ring.wgsl) を描くか。
    pub fn ring_active(&self) -> bool {
        let r = self.scene.ring;
        r[3] > 0.01 && (r[0] > 0.5 || (r[1] > 0.5 && r[2] > 0.001))
    }

    /// シェーダーで描く前景 (光の帯・前ボケ・万華鏡) を描くか。
    pub fn fg_shader_active(&self) -> bool {
        self.foreground.is_some_and(|f| !f.uses_wire_geometry()) && self.scene.fg[1] > 0.01
    }

    /// 合成時に抽象背景を残す量 (ブレンド定数)。
    pub fn scene_keep(&self) -> f32 {
        self.scene.misc[0]
    }

    /// リングと前景の値を更新する (情景の更新の後に呼ぶ)。
    fn update_layers(&mut self, score: Option<&VisualScore>, t: f64) {
        let mut set = self.scene_settings;
        // SCAN CITY は既定では何も重ねない (リング・前景はユーザーが選んだときだけ)
        if self.mode == VisualMode::ScanCity {
            if set.ring == Choice::Auto {
                set.ring = Choice::Off;
            }
            if matches!(set.foreground, Choice::Auto | Choice::Fixed(ForegroundStyle::Wire)) {
                set.foreground = Choice::Off;
            }
        }
        let mix = score.and_then(|sc| semantics::mix_at(&sc.direction.scenes, t));
        let (ra, rb, rk) = match (set.ring, mix) {
            (Choice::Off, _) => (RingStyle::Spectrum, RingStyle::Spectrum, 0.0),
            (Choice::Fixed(r), _) => (r, r, 0.0),
            (Choice::Auto, Some(m)) => (m.ring_a, m.ring_b, m.ring_k),
            (Choice::Auto, None) => (RingStyle::Spectrum, RingStyle::Spectrum, 0.0),
        };
        let ring_on = if set.ring == Choice::Off { 0.0 } else { 1.0 };
        self.scene.ring = [ra.shader_id(), rb.shader_id(), rk, ring_on];
        self.foreground = match (set.foreground, mix) {
            (Choice::Off, _) => None,
            (Choice::Fixed(f), _) => Some(f),
            (Choice::Auto, Some(m)) => Some(m.foreground),
            (Choice::Auto, None) => Some(ForegroundStyle::Wire),
        };
        let fg_id = self.foreground.map_or(-1.0, |f| f as u8 as f32);
        let seed = score.and_then(|sc| sc.direction.scenes.first()).map_or(0.37, |e| (e.seed >> 8) as f32 / (1u32 << 24) as f32);
        self.scene.fg = [fg_id, self.wire_mode, seed, self.hue];
        self.scene.atmo[3] = self.ring_surge;
        // 主旋律の高さを前後 8 秒ぶん (Visual Score の先読み)
        if let Some(sc) = score {
            let env = &sc.music.envelope;
            for i in 0..32 {
                let tt = (t + (i as f64 - 8.0) * 0.25).max(0.0);
                let p = if env.pitch.is_empty() { 0.5 } else { env.sample(&env.pitch, tt) };
                let v = if env.vocal.is_empty() { 0.5 } else { env.sample(&env.vocal, tt) };
                // 歌っていない所は中央へ寄せる
                self.scene.melody[i / 4][i % 4] = 0.5 + (p - 0.5) * (0.35 + 0.65 * v);
            }
        } else {
            for i in 0..32 {
                self.scene.melody[i / 4][i % 4] = 0.5 + 0.15 * ((t as f32 * 0.5 + i as f32 * 0.4).sin());
            }
        }
        self.update_history(score, t);
    }

    /// スキャン都市の見せる量 (情景の混ぜ具合 × 強さ)。
    pub fn city_weight(&self) -> f32 {
        let scan = SceneId::ScanCity.shader_id();
        let [a, b, k, _] = self.scene.ids;
        let w = if (a - scan).abs() < 0.5 { 1.0 - k } else { 0.0 } + if (b - scan).abs() < 0.5 { k } else { 0.0 };
        w * self.scene.misc[1].min(1.0)
    }

    /// スキャン都市の街・カメラ・走査を更新する (Visual Score の再生位置だけから決まる)。
    fn update_city(&mut self, score: Option<&VisualScore>, t: f64, size: (f32, f32)) {
        let weight = self.city_weight();
        let Some(score) = score.filter(|_| weight > 0.002) else {
            self.city = None;
            return;
        };
        // 街の種: スキャン都市の情景の種 (固定表示のときは曲の最初の情景の種)
        let seed = score
            .direction
            .scenes
            .iter()
            .find(|e| e.scene == SceneId::ScanCity)
            .or(score.direction.scenes.first())
            .map_or(0x5EED, |e| e.seed);
        if self.city_geo.as_ref().is_none_or(|g| g.seed != seed) {
            // ビルの高さ・街区・交通量などは曲の解析結果から (CityProfile)
            self.city_geo = Some(Arc::new(CityGeometry::generate(seed, &CityProfile::from_score(score))));
            self.city_plan = None;
        }
        let Some(geo) = self.city_geo.clone() else { return };
        if self.city_plan.as_ref().is_none_or(|p| p.seed != seed || p.route_on != self.scan_route) {
            self.city_plan = Some(CityPlan::new(score, &geo, self.scan_route));
        }
        let Some(plan) = &self.city_plan else { return };
        let scan = SceneId::ScanCity.shader_id();
        let env = if (self.scene.ids[0] - scan).abs() < 0.5 { self.scene.env_a } else { self.scene.env_b };
        let g = &self.globals;
        let audio = CityAudioInput {
            kick: self.kick_pulse,
            snare: self.snare_pulse,
            level: g.energy[0],
            build: g.feel[2],
            drop: g.feel[3],
            mod_pulse: self.mod_pulse,
            vocal: g.cyber[2],
            tension: g.cyber[3],
        };
        let mut f = plan.frame(&geo, t, size, self.scene_settings.camera_movement, env[2], &audio, self.city_art);
        // 線は青みの白にテーマの色を少し、走査光は暖色 (橙) にテーマのアクセントを少し
        let mix3 = |a: [f32; 3], b: [f32; 4], k: f32| [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k];
        // 配色はセクション境界でなめらかに補間 (Drop/転調時は即時切替) + コード進行による色相呼吸
        let (base_line, base_scan) = plan.palette_colors_at(f.scan_index, t, audio.drop, audio.mod_pulse, self.hue);
        let is_surv = f.palette == CityPalette::Surveillance;
        let tint = if is_surv { 0.0 } else if f.palette == CityPalette::Standard { 1.0 } else { 0.3 };
        let line = mix3(base_line, g.col_main, 0.22 * tint);
        let accent = mix3(base_scan, g.col_accent, 0.18 * tint);
        let line_gain = if is_surv { 0.42 + 0.24 * env[2] } else { 0.55 + 0.45 * env[2] };
        let scan_gain = if is_surv { 1.15 + 0.65 * g.energy[0] } else { 1.0 + 0.6 * g.energy[0] };
        f.uniform.col_line = [line[0], line[1], line[2], line_gain];
        f.uniform.col_scan = [accent[0], accent[1], accent[2], scan_gain];
        if is_surv {
            // 監視モノクロ時は極細の線幅に締めて高密度な建築シルエットを保つ
            f.uniform.cam[3] *= 0.78;
        }
        f.uniform.look[0] = weight;
        // スペアナ: 64 帯域 (16×vec4) を 16 帯域へヒープ確保なしで集約
        for (b, chunk) in g.spectrum.iter().enumerate().take(crate::city::SPEC_BANDS) {
            let v = chunk[0].max(chunk[1]).max(chunk[2]).max(chunk[3]);
            f.uniform.spec[b / 4][b % 4] = v;
        }
        // 夜明け: 線を少し暖かい色に
        let dawn = f.uniform.route[3];
        if dawn > 0.0 {
            let warm = [1.0, 0.62, 0.48];
            for (c, w) in f.uniform.col_line.iter_mut().zip(warm) {
                *c += (w - *c) * 0.45 * dawn;
            }
        }
        self.update_city_lyric(score, t, size, &geo, &mut f);
        self.city = Some(f);
    }

    /// 今の歌詞の行を、行の間ずっとカメラから見える壁か地面に刻む。
    /// 置き場所は行の頭で 1 度だけ決め、行の途中では動かさない (カメラが通り過ぎても刻み直さない)。
    /// 刻み直すのはカットが変わったときだけ
    fn update_city_lyric(&mut self, score: &VisualScore, t: f64, size: (f32, f32), geo: &CityGeometry, f: &mut CityFrame) {
        let line = score.lyrics.as_ref().filter(|_| self.scan_lyrics).and_then(|l| {
            let i = l.lines.partition_point(|x| x.start <= t).checked_sub(1)?;
            let ln = &l.lines[i];
            let end = l.lines.get(i + 1).map_or(ln.end, |n| n.start.min(ln.end.max(ln.start + 0.5)));
            (t < end && !ln.text.trim().is_empty()).then_some((i, ln.start, end, ln.text.trim().to_string()))
        });
        let Some((i, start, end, text)) = line else {
            self.city_lyric = None;
            return;
        };
        let Some(plan) = self.city_plan.as_ref() else { return };
        let motion = self.scene_settings.camera_movement;
        let key = (i as u64) << 32 ^ f.shot_start.to_bits().rotate_left(7);
        let same = self.city_lyric.as_ref().is_some_and(|c| c.key == key);
        let retry = self.city_lyric_miss.is_none_or(|(k, tm)| k != key || t - tm > 0.5 || t < tm);
        if !same && retry {
            let eye0 = plan.eye_at(geo, t, size, motion);
            let ln = &score.lyrics.as_ref().expect("歌詞の行がある").lines[i];
            self.city_lyric = plan.lyric_place(geo, t, end, size, motion).map(|wall| {
                let relay = if wall.project {
                    let chunks = relay_chunks(ln, start, end);
                    let aspect = size.0.max(1.0) / size.1.max(1.0);
                    let mut words = Vec::new();
                    for k in 0..chunks.len() {
                        let (text, ts) = (&chunks[k].0, chunks[k].1);
                        let next = chunks.get(k + 1).map_or(end, |c| c.1);
                        let t1w = (next + 0.25).min(ts + 2.0).min(end);
                        // 道路標示のように、同じ語を RELAY_STEP 秒おきに先の路面・壁へ刻み直す。
                        // 1 つの刻みは歌い出し (または前の刻み) の 0.6 秒前に前方に現れ、カメラが追いつく頃に正しく読め、
                        // 次の刻みが現れるのと入れ替わりに 0.3 秒かけて消える。高速でも 1 語が 1.5 秒ほど読める
                        let mut al = (ts + 0.25).min(end);
                        let mut first = true;
                        loop {
                            let nx = al + RELAY_STEP;
                            let last = nx >= t1w;
                            let t0 = if first { (ts - 0.6).max(start) } else { al - 0.6 };
                            let t1 = if last { t1w } else { (nx - 0.3).min(t1w) };
                            let cam = plan.camera_at(geo, al, size, motion);
                            words.push(RelayWord { text: text.clone(), t0: (t0 - start) as f32, t1: (t1 - start) as f32, cam, panel: relay_panel(&cam, aspect, text), sweep: first });
                            if last {
                                break;
                            }
                            al = nx;
                            first = false;
                        }
                    }
                    words
                } else {
                    Vec::new()
                };
                CityLyric { key, text: text.clone(), wall, shown_at: t, eye0, relay }
            });
            self.city_lyric_miss = if self.city_lyric.is_none() { Some((key, t)) } else { None };
        }
        let Some(c) = self.city_lyric.as_ref().filter(|c| c.key == key) else {
            self.city_lyric = None;
            return;
        };
        // 歌詞の時刻どおりに左から現れ (行の頭の 4 割か 1.2 秒)、行の終わりに消える。
        // 置き場所が遅れて見つかったときも、現れ方は行の頭から数える (歌より遅れて文字が出てこない)
        let reveal = ((t - start) / ((end - start) * 0.4).clamp(0.2, 1.2)).clamp(0.0, 1.0) as f32;
        let alpha = (((t - c.shown_at.max(start)) / 0.15).min((end - t) / 0.35)).clamp(0.0, 1.0) as f32;
        if c.wall.project {
            // 刻み継ぎ: 語ごとの現れる・消える時刻は点が持つ (z = 刻み継ぎ, w = 行の頭からの秒)
            let alpha = ((end - t) / 0.35).clamp(0.0, 1.0) as f32;
            f.uniform.lyric = [1.0, alpha, 1.0, (t - start) as f32];
        } else {
            f.uniform.lyric = [reveal, alpha, 0.0, 0.0];
            let (dm, s) = CityPlan::lyric_motion(&c.wall, c.eye0, plan.eye_at(geo, t, size, motion), t - c.shown_at);
            let pv = c.wall.center();
            f.uniform.lyric_move = [dm[0], dm[1], dm[2], s];
            f.uniform.lyric_pivot = [pv[0], pv[1], pv[2], 0.0];
        }
    }

    #[cfg(test)]
    pub fn city_plan_ref(&self) -> Option<&CityPlan> {
        self.city_plan.as_ref()
    }

    #[cfg(test)]
    pub fn city_geo_ref(&self) -> Option<&CityGeometry> {
        self.city_geo.as_deref()
    }

    #[cfg(test)]
    pub fn camera_movement(&self) -> f32 {
        self.scene_settings.camera_movement
    }

    /// 年輪・波紋・墨流しに渡す、音量の履歴と直近の強拍 (Visual Score から引くのでシークしても崩れない)。
    fn update_history(&mut self, score: Option<&VisualScore>, t: f64) {
        let Some(sc) = score else {
            // 曲が無いときはゆっくりした鼓動
            for i in 0..32 {
                let tt = t as f32 - i as f32 * 0.125;
                self.scene.hist[i / 4][i % 4] = 0.25 + 0.15 * (tt * 1.3).sin().max(0.0);
            }
            let period = 1.6;
            let n = (t / period).floor();
            for (k, d) in self.scene.drops.iter_mut().enumerate() {
                let idx = n - k as f64;
                let age = (t - idx * period) as f32;
                *d = if idx < 0.0 { [99.0, 0.0, 0.0, 0.0] } else { [age, 0.6, unit_hash(idx as u64, 1), unit_hash(idx as u64, 2)] };
            }
            return;
        };
        let env = &sc.music.envelope;
        for i in 0..32 {
            let tt = t - i as f64 * 0.125;
            self.scene.hist[i / 4][i % 4] = if tt < 0.0 || env.energy.is_empty() { 0.0 } else { env.sample(&env.energy, tt) };
        }
        // 強拍 = 小節頭、または強い拍
        let beats = &sc.music.beats;
        let end = beats.partition_point(|b| b.t <= t);
        let mut k = 0;
        for (i, b) in beats[..end].iter().enumerate().rev() {
            if k >= self.scene.drops.len() || t - b.t > 12.0 {
                break;
            }
            if b.downbeat || b.strength > 0.75 {
                self.scene.drops[k] = [(t - b.t) as f32, b.strength.clamp(0.2, 1.0), unit_hash(i as u64, 1), unit_hash(i as u64, 2)];
                k += 1;
            }
        }
        for d in &mut self.scene.drops[k..] {
            *d = [99.0, 0.0, 0.0, 0.0];
        }
    }

    /// 情景レイヤーの値を更新する (再生位置 t の Visual Score から)。
    fn update_scene(&mut self, score: Option<&VisualScore>, t: f64, dt: f32, aspect: f32, build: f32, playing: bool) {
        let mut set = self.scene_settings;
        // SCAN CITY モードでは情景の設定によらずスキャン都市を出す
        if self.mode == VisualMode::ScanCity {
            set.enabled = true;
            set.fixed = Some(SceneId::ScanCity);
            set.scene_intensity = set.scene_intensity.max(0.8);
            // 抽象背景も重ねない
            set.abstract_intensity = 0.0;
        }
        let mix = score.and_then(|sc| semantics::mix_at(&sc.direction.scenes, t));
        let mix = match (set.fixed, mix) {
            (Some(f), Some(m)) => {
                // 固定シーン: 曲のパラメータ (雨の強さ等) は引き継ぐ
                let env = if m.k < 0.5 { m.env_a } else { m.env_b };
                Some(semantics::SceneMix { a: f, b: f, k: 0.0, env_a: env, env_b: env, ..m })
            }
            (Some(f), None) => Some(semantics::SceneMix {
                a: f,
                b: f,
                k: 0.0,
                env_a: SceneEnv::default(),
                env_b: SceneEnv::default(),
                seed_a: 0x5EED,
                seed_b: 0x5EED,
                abstract_mix: 0.35,
                camera: semantics::Camera { movement: semantics::CameraMove::Drift, intensity: 0.3 },
                ring_a: RingStyle::Spectrum,
                ring_b: RingStyle::Spectrum,
                ring_k: 0.0,
                foreground: ForegroundStyle::Wire,
            }),
            (None, m) => m,
        };
        let visible = mix.is_some_and(|m| !(m.a == SceneId::AbstractVoid && m.b == SceneId::AbstractVoid));
        let target = if set.enabled && visible { 1.0 } else { 0.0 };
        self.scene_presence += (target - self.scene_presence) * (1.0 - (-dt / 0.8).exp());
        if self.scene_presence < 0.002 && target == 0.0 {
            self.scene_presence = 0.0;
        }
        // SCAN CITY は情景だけを見せるモードなので、曲の頭から情景を出しきる
        // (0 から溶け込ませると、その間は抽象背景 (他のモードの波形・粒子・格子) が透けて見える)
        if self.mode == VisualMode::ScanCity && target == 1.0 {
            self.scene_presence = 1.0;
        }
        if playing {
            self.scene_cam_time += dt * (1.0 + 2.5 * build) * (0.3 + 1.2 * self.scene_settings.camera_movement);
        }
        // 背景のサイバー都市は「都市」の情景か、情景を使わないときだけ出す
        let city_target = match mix {
            _ if !set.enabled => 1.0,
            None => 1.0,
            Some(m) => {
                let c = |id: SceneId| if id == SceneId::RainyCity { 1.0 } else { 0.0 };
                c(m.a) + (c(m.b) - c(m.a)) * m.k
            }
        };
        self.city_vis += (city_target - self.city_vis) * (1.0 - (-dt / 0.8).exp());
        let Some(m) = mix else {
            self.current_scene = None;
            self.scene.misc = [1.0, 0.0, self.scene_cam_time, 0.0];
            self.scene.atmo = [0.0, -1.0, self.city_vis, 0.0];
            self.scene.fog_col = [0.0; 4];
            self.scene.grade = [0.0, set.saturation, 1.0, 0.0];
            return;
        };
        self.current_scene = Some(if m.k < 0.5 { m.a } else { m.b });
        let pres = self.scene_presence;
        let (sa, sb) = (seed01(m.seed_a), seed01(m.seed_b));
        let la = scene_look(m.a, sa, m.env_a, aspect);
        let lb = scene_look(m.b, sb, m.env_b, aspect);
        let k = m.k;
        let lk = |x: f32, y: f32| x + (y - x) * k;
        // 曲の感情で彩度を少し動かす (悲しいほど落ち着いた色に)
        let emo = score.and_then(|sc| sc.scene_at(t)).map(|e| e.emotion).unwrap_or_default();
        let sat_emo = 1.0 - 0.15 * emo.sadness + 0.1 * emo.joy + 0.05 * emo.love;
        let neutral = [0.0, 1.0, 1.0, 0.0];
        let mut grade = lerp4(neutral, lerp4(la.grade, lb.grade, k), pres);
        grade[1] *= (1.0 + (sat_emo - 1.0) * pres) * set.saturation;
        let cam_k = set.camera_movement.clamp(0.0, 1.0);

        let abstract_mix = if self.mode == VisualMode::ScanCity { 0.0 } else { (m.abstract_mix * set.abstract_intensity + 0.25 * build).clamp(0.0, 1.0) };
        let keep = 1.0 + (abstract_mix - 1.0) * pres;
        let strength = pres * set.scene_intensity.clamp(0.0, 1.5);
        self.scene = SceneUniform {
            ids: [m.a.shader_id(), m.b.shader_id(), k, pres],
            env_a: m.env_a.to_array(),
            env_b: m.env_b.to_array(),
            seeds: [sa, sb, if cam_k > 0.01 { m.camera.movement.shader_id() } else { 0.0 }, m.camera.intensity * cam_k * 1.6],
            light_a: la.light,
            light_b: lb.light,
            grade,
            misc: [keep, strength, self.scene_cam_time, set.film_grain * pres],
            atmo: [lk(la.rays, lb.rays) * strength, lk(la.fog_height, lb.fog_height), self.city_vis, 0.0],
            fog_col: [lk(la.fog[0], lb.fog[0]), lk(la.fog[1], lb.fog[1]), lk(la.fog[2], lb.fog[2]), lk(la.fog_amount, lb.fog_amount) * strength],
            ring: self.scene.ring,
            fg: self.scene.fg,
            melody: self.scene.melody,
            hist: self.scene.hist,
            drops: self.scene.drops,
            calm: [0.0; 4],
        };
    }

    pub fn set_mode(&mut self, mode: VisualMode) {
        self.mode = mode;
        self.wire_target = match mode {
            VisualMode::CyberWire => 1.0,
            VisualMode::CyberGrid => 0.45,
            VisualMode::Aurora => 0.0,
            // 街だけを見せる (前景を選べばそちらが出る)
            VisualMode::ScanCity => 0.0,
        };
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    pub fn set_fx_level(&mut self, fx: FxLevel) {
        self.fx_level = fx;
    }

    pub fn reset_for(&mut self, score: &VisualScore) {
        let (mode, theme, fx_level, wire_target, scene_settings) = (self.mode, self.theme, self.fx_level, self.wire_target, self.scene_settings);
        let (bloom_scale, wire_user, foreground) = (self.bloom_scale, self.wire_user, self.foreground);
        let (city_geo, city_art) = (self.city_geo.take(), self.city_art);
        *self = Self::new();
        // 街は種が同じなら作り直さない (演出の計画は曲ごとに作り直す)
        self.city_geo = city_geo;
        self.city_art = city_art;
        self.scene_settings = scene_settings;
        self.bloom_scale = bloom_scale;
        self.wire_user = wire_user;
        self.foreground = foreground;
        self.mode = mode;
        self.theme = theme;
        self.fx_level = fx_level;
        self.wire_target = wire_target;
        self.wire_mode = wire_target * wire_user;
        self.song_motif = score.lyrics.as_ref().and_then(|l| l.motifs.first()).map(|m| m.0);
        self.style = Style::from_motif(self.song_motif);
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }

    /// 1 フレーム進める。`t` は曲の再生位置、`dt` は前フレームからの実時間。
    pub fn update(&mut self, score: Option<&VisualScore>, t: f64, dt: f32, size: (f32, f32), playing: bool, spectrum: &[f32; BANDS]) {
        let g = &mut self.globals;
        let aspect = size.0 / size.1.max(1.0);
        g.res_time[0] = size.0;
        g.res_time[1] = size.1;
        g.res_time[3] = t as f32;
        for (i, c) in spectrum.chunks(4).enumerate() {
            g.spectrum[i] = [c[0], c[1], c[2], c[3]];
        }
        let decay = |v: &mut f32, tau: f32| *v *= (-dt / tau).exp();
        decay(&mut self.beat_pulse, 0.18);
        decay(&mut self.down_pulse, 0.35);
        decay(&mut self.onset_pulse, 0.12);
        decay(&mut self.kick_pulse, 0.14);
        decay(&mut self.snare_pulse, 0.11);
        decay(&mut self.mod_pulse, 0.75);
        self.wire_mode += (self.wire_target * self.wire_user - self.wire_mode) * (1.0 - (-dt / 0.35).exp());
        let wire_mode = self.wire_mode;
        let mode_id = self.mode.shader_id();
        let fx_vec = [mode_id, self.fx_level.glitch_scale(), self.theme as u8 as f32, self.fx_level.bloom_strength() * self.bloom_scale];

        let Some(score) = score else {
            // 待機画面: スタイリッシュなサイバーパンク・アイドリング
            self.visual_time += dt * 0.45;
            let cols = apply_theme([[0.012, 0.014, 0.035], [0.05, 0.75, 0.95], [0.95, 0.12, 0.58]], self.theme);
            let g = &mut self.globals;
            g.res_time[2] = self.visual_time;
            g.col_bg = rgba(cols[0]);
            g.col_main = rgba(cols[1]);
            g.col_accent = rgba(cols[2]);
            g.energy = [0.24, 0.15, 0.18, 0.14];
            g.cyber = [0.1, 0.2, 0.25, 0.2];
            g.pulse = [0.5, 0.0, 0.0, 0.0];
            g.misc = [1.0, 0.0, 0.0, wire_mode];
            g.fx = fx_vec;
            g.extra = [0.0, 4.0, 0.1, 0.0];
            // 待機中も静かにデータ雨を降らせる
            if self.rand() < dt * 8.0 {
                let x = (self.rand() * 2.0 - 1.0) * aspect;
                let col = if self.rand() < 0.35 { cols[2] } else { cols[1] };
                let vy = -(0.35 + 0.35 * self.rand());
                self.push([x, 1.05], [0.0, vy], col, 0.008, 5.0, 4.5, 0.0, 0.0);
            }
            self.update_scene(None, t, dt, aspect, 0.0, playing);
            self.update_layers(None, t);
            self.update_city(None, t, size);
            self.globals.extra[3] = self.scene.ids[3];
            self.step_particles(dt, aspect);
            return;
        };
        let m = &score.music;
        let bpb = m.beats_per_bar.max(1) as f32;

        let jumped = (t - self.last_t).abs() > 0.5;
        let prev_t = if jumped { t } else { self.last_t };
        self.last_t = t;

        // ── 拍・オンセット (Kick / Snare / HiHat / Tonal) ──
        let bi = index_at(&m.beats, t, |b| b.t);
        let (mut beat_phase, mut bar_phase) = (0.0, 0.0);
        if let Some(i) = bi {
            let b = m.beats[i];
            let next = m.beats.get(i + 1).map(|n| n.t).unwrap_or(b.t + 0.5);
            beat_phase = ((t - b.t) / (next - b.t).max(1e-3)) as f32;
            let down_i = (0..=i).rev().find(|&k| m.beats[k].downbeat).unwrap_or(i);
            bar_phase = (((i - down_i) as f32 + beat_phase) / bpb).fract();
            if b.t > prev_t && b.t <= t && playing {
                self.beat_pulse = (0.42 + b.strength).min(1.0);
                if b.downbeat {
                    self.down_pulse = 1.0;
                }
            }
        }
        let oi_prev = index_at(&m.onsets, prev_t, |o| o.t).map_or(0, |i| i + 1);
        let oi_now = index_at(&m.onsets, t, |o| o.t).map_or(0, |i| i + 1);
        let mut new_onsets: Vec<(f32, OnsetKind)> = Vec::new();
        if playing && !jumped {
            for o in &m.onsets[oi_prev.min(oi_now)..oi_now] {
                self.onset_pulse = self.onset_pulse.max(o.strength);
                match o.kind {
                    OnsetKind::Kick => self.kick_pulse = self.kick_pulse.max((0.45 + o.strength).min(1.0)),
                    OnsetKind::Snare => self.snare_pulse = self.snare_pulse.max((0.4 + o.strength).min(1.0)),
                    _ => {}
                }
                new_onsets.push((o.strength, o.kind));
            }
        }

        // ── 連続値 (深掘り解析エンベロープ) ──
        let env = &m.envelope;
        let energy = env.sample(&env.energy, t);
        let sub_bass = env.sample(&env.sub_bass, t);
        let low = env.sample(&env.low, t).max(sub_bass);
        let mid = env.sample(&env.mid, t);
        let high = env.sample(&env.high, t);
        let bright = env.sample(&env.brightness, t);
        let noisiness = env.sample(&env.noisiness, t);
        let perc = env.sample(&env.percussive, t);
        let vocal = env.sample(&env.vocal, t);
        let tension = env.sample(&env.tension, t);
        let pitch = if env.pitch.is_empty() { 0.5 } else { env.sample(&env.pitch, t) };
        let snare_env = env.sample(&env.snare, t);
        let novelty = env.sample(&env.novelty, t);
        self.snare_pulse = self.snare_pulse.max(snare_env * 0.7);

        // ── 演出キュー (BuildUp / Drop / Breakdown / Modulation) ──
        let (mut build, mut drop, mut brk) = (0.0f32, 0.0f32, 0.0f32);
        for c in &score.direction.cues {
            if t < c.start || t > c.end + 1.5 {
                continue;
            }
            let p = ((t - c.start) / (c.end - c.start).max(1e-3)) as f32;
            match c.kind {
                CueKind::BuildUp if t <= c.end => build = build.max(p.clamp(0.0, 1.0).powi(2) * c.strength),
                CueKind::Drop => drop = drop.max((-(t - c.start) as f32 * 1.8).exp() * c.strength),
                CueKind::Breakdown => {
                    let edge = ((t - c.start).min(c.end - t) as f32 / 1.5).clamp(0.0, 1.0);
                    brk = brk.max(edge * c.strength);
                }
                CueKind::Modulation => {
                    self.mod_pulse = self.mod_pulse.max((-(t - c.start) as f32 * 1.4).exp() * c.strength);
                }
                _ => {}
            }
        }
        // ブレイク直前の減衰 (先読み): 静かな区間の 1.5 秒前から粒子を溶かして消していく
        let pre_break = score
            .direction
            .cues
            .iter()
            .filter(|c| c.kind == CueKind::Breakdown && c.start > t)
            .map(|c| (1.0 - ((c.start - t) as f32 / 1.5)).clamp(0.0, 1.0) * c.strength)
            .fold(0.0f32, f32::max);
        self.pre_break = pre_break;
        let drop_started = score.direction.cues.iter().any(|c| c.kind == CueKind::Drop && c.start > prev_t && c.start <= t);
        let mod_started = score.direction.cues.iter().any(|c| c.kind == CueKind::Modulation && c.start > prev_t && c.start <= t);

        // ── 配色: 区間の頭で 1.5 秒かけて前の配色から移り、テーマのネオン補正を掛ける ──
        let pals = &score.direction.palettes;
        let raw_colors = match index_at(pals, t, |p| p.t) {
            Some(i) => {
                let cur = pals[i].colors;
                let k = (((t - pals[i].t) / 1.5) as f32).clamp(0.0, 1.0);
                let k = k * k * (3.0 - 2.0 * k);
                match i.checked_sub(1) {
                    Some(p) => lerp3(pals[p].colors, cur, k),
                    None => cur,
                }
            }
            None => pals.first().map(|p| p.colors).unwrap_or([[0.015; 3], [0.1, 0.7, 0.9], [0.9, 0.15, 0.55]]),
        };
        let colors = apply_theme(raw_colors, self.theme);
        let target_hue = score.chord_at(t).map(|(i, _)| score.direction.chord_hue[i]).unwrap_or(0.0);
        self.hue += (target_hue - self.hue) * (1.0 - (-dt / 0.5).exp());

        // ── 歌詞 ──
        let mut line_motif = None;
        let mut in_line = false;
        if let Some(l) = &score.lyrics
            && let Some(i) = index_at(&l.lines, t, |x| x.start)
            && t < l.lines[i].end
        {
            in_line = true;
            line_motif = l.lines[i].motifs.first().copied();
        }
        let target = if in_line { 1.0 } else { 0.0 };
        self.lyric_presence += (target - self.lyric_presence) * (1.0 - (-dt / 0.4).exp());
        // 歌詞にモチーフが無いときは、いまのシーンに合う粒子にする
        let scene_style = match self.current_scene {
            Some(SceneId::RainyCity) => Some(Style::Rain),
            Some(SceneId::DeepOcean | SceneId::Sunset | SceneId::Forest) => Some(Style::Drift),
            Some(SceneId::NightSky) => Some(Style::Sparkle),
            Some(SceneId::Mountain) => Some(Style::Snow),
            _ => None,
        };
        self.style = match (line_motif, scene_style) {
            (Some(m), _) => Style::from_motif(Some(m)),
            (None, Some(st)) if self.scene_presence > 0.5 => st,
            _ => Style::from_motif(self.song_motif),
        };

        if playing {
            self.fade_in = (self.fade_in + dt / 1.4).min(1.0);
            let bpm = if m.bpm > 0.0 { m.bpm } else { 90.0 };
            let speed = (bpm / 120.0).clamp(0.6, 1.6) * (0.5 + 0.85 * energy + 0.65 * build + 0.25 * tension) * (1.0 - 0.5 * brk);
            self.visual_time += dt * speed;
        }

        if playing {
            self.ring_surge = (self.ring_surge + dt * 1.6 * self.down_pulse) % 6283.1855;
        }
        let mood = score.direction.mood;
        let g = &mut self.globals;
        g.res_time[2] = self.visual_time;
        g.beat = [beat_phase, self.beat_pulse, bar_phase, self.down_pulse];
        g.energy = [energy, low, mid, high];
        g.feel = [bright, self.onset_pulse, build, drop];
        g.mood = [mood.valence, mood.arousal, brk, self.hue];
        g.col_bg = rgba(colors[0]);
        g.col_main = rgba(colors[1]);
        g.col_accent = rgba(colors[2]);
        g.misc = [self.fade_in, playing as u8 as f32, self.lyric_presence, wire_mode];
        g.cyber = [noisiness, perc, vocal, tension];
        g.pulse = [pitch, self.mod_pulse, self.snare_pulse, self.kick_pulse];
        g.fx = fx_vec;
        g.extra = [novelty, bpb, sub_bass, 0.0];

        self.update_scene(Some(score), t, dt, aspect, build, playing);
        self.update_layers(Some(score), t);
        self.update_city(Some(score), t, size);
        // 抽象背景に情景の出現度を伝える (具体物と重なる要素を引っ込める)
        self.globals.extra[3] = self.scene.ids[3];

        // ── 粒子の発生 ──
        if jumped {
            self.sims.clear();
        }
        for (s, kind) in new_onsets {
            let n = (s * (8.0 + 30.0 * energy) * (1.0 - self.pre_break)) as usize;
            self.emit(n, s, aspect, colors, false, kind);
        }
        if drop_started {
            self.emit(420, 1.0, aspect, colors, true, OnsetKind::Kick);
        }
        if mod_started {
            // 転調ノヴァ: 放射状のネオン六角片を一斉に放つ
            for _ in 0..160 {
                let a = self.rand() * std::f32::consts::TAU;
                let sp = 0.6 + 1.8 * self.rand();
                let col = if self.rand() < 0.5 { colors[2] } else { colors[1] };
                self.push([a.cos() * 0.08, a.sin() * 0.08], [a.cos() * sp, a.sin() * sp], col, 0.016, 4.0, 1.6, 0.0, 1.2);
                let spin = (self.rand() - 0.5) * 8.0;
                if let Some(sim) = self.sims.last_mut() {
                    sim.spin = spin;
                }
            }
        }
        if build > 0.05 && playing {
            let n = (build * 220.0 * dt) as usize + (self.rand() < build * 220.0 * dt % 1.0) as usize;
            for _ in 0..n {
                let a = self.rand() * std::f32::consts::TAU;
                let r = 1.45 * aspect.max(1.0);
                let pos = [a.cos() * r, a.sin() * r];
                let vel = [-a.cos() * 1.35, -a.sin() * 1.35];
                self.push(pos, vel, colors[2], 0.012, 1.0, 1.15, 0.0, 0.0);
            }
        }
        self.step_particles(dt, aspect);
    }

    fn emit(&mut self, n: usize, strength: f32, aspect: f32, colors: [[f32; 3]; 3], drop: bool, kind: OnsetKind) {
        let style = if drop { Style::Burst } else { self.style };
        let density = match style {
            Style::Snow => 0.35,
            Style::Petals => 0.22,
            Style::Rise | Style::Drift | Style::Cyber => 0.65,
            _ => 1.0,
        };
        let n = (n as f32 * density).round() as usize;
        for _ in 0..n {
            if self.sims.len() >= MAX_PARTICLES {
                break;
            }
            let (r1, r2, r3) = (self.rand(), self.rand(), self.rand());
            let col = if r3 < 0.38 { colors[2] } else { colors[1] };
            let size = 0.0045 + 0.012 * r3 * strength;

            // スネア打撃時は鋭いサイバー六角片を少し混ぜる
            if !drop && kind == OnsetKind::Snare && r3 > 0.72 {
                let a = r1 * std::f32::consts::TAU;
                let sp = 0.7 + 1.1 * r2;
                self.push([a.cos() * 0.25, a.sin() * 0.25], [a.cos() * sp, a.sin() * sp], colors[2], size * 1.5, 4.0, 0.8 + 0.5 * r2, 0.0, 1.8);
                if let Some(s) = self.sims.last_mut() {
                    s.spin = (r2 - 0.5) * 9.0;
                }
                continue;
            }

            match style {
                Style::Burst => {
                    let a = r1 * std::f32::consts::TAU;
                    let sp = (0.25 + 1.3 * r2) * (if drop { 2.3 } else { 0.8 + strength });
                    let r0 = if drop { 0.05 } else { 0.32 };
                    let shape = if r3 > 0.7 { 4.0 } else { 0.0 };
                    self.push([a.cos() * r0, a.sin() * r0], [a.cos() * sp, a.sin() * sp], col, size * if shape > 3.0 { 1.4 } else { 1.0 }, shape, 1.2 + r2, 0.0, 1.5);
                }
                Style::Rain => {
                    let x = (r1 * 2.0 - 1.0) * aspect;
                    self.push([x, 1.1], [-0.15, -(1.9 + 1.5 * r2)], col, size * 0.8, 1.0, 1.35, 0.0, 0.0);
                }
                Style::Snow => {
                    let x = (r1 * 2.0 - 1.0) * aspect;
                    self.push([x, 1.05], [(r2 - 0.5) * 0.2, -(0.15 + 0.2 * r2)], col, size * 1.3, 0.0, 6.0, -0.02, 0.0);
                }
                Style::Rise => {
                    let x = (r1 * 2.0 - 1.0) * aspect * 0.85;
                    self.push([x, -1.05], [(r2 - 0.5) * 0.3, 0.45 + 0.85 * r2], col, size * 1.2, 0.0, 2.2, 0.25, 0.3);
                }
                Style::Petals => {
                    let x = (r1 * 2.0 - 1.0) * aspect;
                    self.push([x, 1.05], [0.15 + 0.3 * r2, -(0.2 + 0.3 * r2)], col, size * 1.5, 3.0, 4.0, -0.03, 0.0);
                    if let Some(s) = self.sims.last_mut() {
                        s.spin = (r2 - 0.5) * 6.0;
                    }
                }
                Style::Sparkle => {
                    let (x, y) = ((r1 * 2.0 - 1.0) * aspect, r2 * 2.0 - 1.0);
                    self.push([x, y], [0.0, 0.0], col, size * 2.5, 2.0, 0.6 + r3, 0.0, 0.0);
                }
                Style::Drift => {
                    let y = r1 * 2.0 - 1.0;
                    self.push([-aspect - 0.1, y], [0.85 + 1.25 * r2, (r3 - 0.5) * 0.2], col, size, 1.0, 2.5, 0.0, 0.0);
                }
                Style::Cyber => {
                    if r2 < 0.55 {
                        // 縦に降り注ぐネオン・デジタルデータ雨
                        let x = (r1 * 2.0 - 1.0) * aspect;
                        self.push([x, 1.15], [0.0, -(0.9 + 1.1 * r3)], col, size * 0.9, 5.0, 2.4, 0.0, 0.0);
                    } else {
                        // 空間から浮き上がる六角サイバーシャード
                        let x = (r1 * 2.0 - 1.0) * aspect * 0.9;
                        self.push([x, -1.0], [(r3 - 0.5) * 0.2, 0.35 + 0.55 * r2], col, size * 1.6, 4.0, 2.6, 0.05, 0.2);
                        if let Some(s) = self.sims.last_mut() {
                            s.spin = (r3 - 0.5) * 4.5;
                        }
                    }
                }
                Style::Slash => {
                    // 高速斜め斬撃スパーク
                    let (x, y) = ((r1 * 2.0 - 1.0) * aspect * 0.7, (r2 * 2.0 - 1.0) * 0.6);
                    let dir = if r3 > 0.5 { 1.0 } else { -1.0 };
                    self.push([x, y], [dir * (1.8 + 1.6 * r2), 0.7 + 1.1 * r3], col, size * 1.1, 1.0, 0.65 + 0.4 * r3, -0.3, 1.1);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push(&mut self, pos: [f32; 2], vel: [f32; 2], col: [f32; 3], size: f32, shape: f32, life: f32, gravity: f32, drag: f32) {
        if self.sims.len() >= MAX_PARTICLES {
            return;
        }
        self.sims.push(Sim {
            p: Particle { pos, vel, color: [col[0], col[1], col[2], 1.0], params: [size, shape, 0.0, 1.0] },
            life,
            max_life: life,
            spin: 0.0,
            gravity,
            drag,
        });
    }

    fn step_particles(&mut self, dt: f32, aspect: f32) {
        let t = self.visual_time;
        let flow = self.globals.energy[0];
        // ブレイク直前は寿命を早めて溶かす (Particle Dissolve)
        let dissolve = 1.0 + 4.0 * self.pre_break;
        for s in &mut self.sims {
            s.life -= dt * dissolve;
            let p = &mut s.p;
            // デジタルデータ雨 (shape 5) は真っ直ぐ落とし、他はゆるい渦で流れを付ける
            if p.params[1] < 4.5 {
                let swirl = 0.15 * flow * (p.pos[1] * 3.0 + t).sin();
                p.vel[0] += swirl * dt;
            }
            p.vel[1] += s.gravity * dt;
            let k = (-s.drag * dt).exp();
            p.vel[0] *= k;
            p.vel[1] *= k;
            p.pos[0] += p.vel[0] * dt;
            p.pos[1] += p.vel[1] * dt;
            p.params[2] += s.spin * dt;
            p.params[3] = (s.life / s.max_life).clamp(0.0, 1.0);
        }
        let lim = aspect + 0.3;
        self.sims.retain(|s| s.life > 0.0 && s.p.pos[0].abs() < lim + 1.0 && s.p.pos[1].abs() < 1.6);
        self.particles.clear();
        self.particles.extend(self.sims.iter().map(|s| s.p));
    }
}

/// テーマに応じてパレットをサイバーパンク調にグレーディングする。
/// 曲ごとの色変化を殺さないよう、曲の色とテーマの象徴色をブレンドする。
fn apply_theme(c: [[f32; 3]; 3], theme: Theme) -> [[f32; 3]; 3] {
    match theme {
        Theme::Original => c,
        Theme::Cyberpunk => {
            // 深い黒紺ベース + 鮮やかなシアン/マゼンタ寄りネオンブースト
            let bg = [c[0][0] * 0.45 + 0.005, c[0][1] * 0.48 + 0.007, c[0][2] * 0.65 + 0.022];
            let main = boost_neon(mix_rgb(c[1], [0.06, 0.85, 1.0], 0.36));
            let accent = boost_neon(mix_rgb(c[2], [1.0, 0.12, 0.58], 0.40));
            [bg, main, accent]
        }
        Theme::NeonTokyo => {
            let bg = [c[0][0] * 0.55 + 0.018, c[0][1] * 0.25 + 0.004, c[0][2] * 0.45 + 0.016];
            let main = boost_neon(mix_rgb(c[1], [1.0, 0.14, 0.42], 0.55));
            let accent = boost_neon(mix_rgb(c[2], [0.05, 0.92, 0.98], 0.55));
            [bg, main, accent]
        }
        Theme::Matrix => {
            let bg = [0.003, 0.016 + c[0][1] * 0.25, 0.008];
            let main = boost_neon(mix_rgb(c[1], [0.08, 0.98, 0.48], 0.72));
            let accent = boost_neon(mix_rgb(c[2], [0.25, 1.0, 0.92], 0.65));
            [bg, main, accent]
        }
    }
}

fn mix_rgb(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}

fn boost_neon(c: [f32; 3]) -> [f32; 3] {
    let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let sat = 1.32;
    [
        (l + (c[0] - l) * sat).clamp(0.0, 1.25),
        (l + (c[1] - l) * sat).clamp(0.0, 1.25),
        (l + (c[2] - l) * sat).clamp(0.0, 1.25),
    ]
}

fn rgba(c: [f32; 3]) -> [f32; 4] {
    [c[0], c[1], c[2], 1.0]
}

fn lerp3(a: [[f32; 3]; 3], b: [[f32; 3]; 3], k: f32) -> [[f32; 3]; 3] {
    let mut o = a;
    for i in 0..3 {
        for j in 0..3 {
            o[i][j] = a[i][j] + (b[i][j] - a[i][j]) * k;
        }
    }
    o
}

/// 整数から 0..1 の決まった乱数を作る (位置の種)。
fn unit_hash(i: u64, salt: u64) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ salt.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

#[cfg(test)]
mod relay_tests {
    use super::split_phrase;

    /// 日本語の長い語は意味の切れ目で分ける (漢字の途中や小さい字の前で切らない)
    #[test]
    fn split_phrase_at_natural_breaks() {
        assert_eq!(split_phrase("夜明けまで走り続けて"), ["夜明けまで", "走り続けて"]);
        assert_eq!(split_phrase("光の街を越えていく"), ["光の街を", "越えていく"]);
        assert_eq!(split_phrase("ネオンの海へ"), ["ネオンの海へ"]);
        for p in split_phrase("もっと高く遠くへ行こうよ") {
            assert!((3..=7).contains(&p.chars().count()), "{p}");
        }
    }
}
