//! 意味解析: 歌詞と音から「感情ベクトル」と「情景 (シーン)」を推定する。
//!
//! 要件書 5.3 (感情ベクトル) と 6.1 / 7.2 (Scene Layer・シーンイベント) の実装。
//! 辞書だけで動き (LLM なし)、LLM が行ごとにシーンを答えていればそれを強い票として使う。
//!
//! シーンは曲の区間 (Intro / Verse / Climax …) を単位に決める。
//! まず曲全体で最も合うシーン (ホーム) を決め、区間の歌詞がはっきり別の情景を
//! 指しているときだけ切り替える。行ごとに切り替えると落ち着かないため。

use crate::lyrics::LyricsAnalysis;
use crate::lyrics::lexicon::{Action, Emotion, Motif};
use crate::score::{Mode, MusicFeatures, Section, SectionKind};
use serde::{Deserialize, Serialize};

/// シーンの数 (票の配列の長さ)。
pub const N: usize = 8;

/// Scene Layer のシーン。`AbstractVoid` は情景を描かず、既存の抽象背景だけにする。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneId {
    RainyCity,
    DeepOcean,
    NightSky,
    Forest,
    Mountain,
    Sunset,
    /// 線画の都市を光の前線が走査していく (SF のブリーフィング風)
    ScanCity,
    AbstractVoid,
}

impl SceneId {
    pub const ALL: [SceneId; N] = [
        SceneId::RainyCity,
        SceneId::DeepOcean,
        SceneId::NightSky,
        SceneId::Forest,
        SceneId::Mountain,
        SceneId::Sunset,
        SceneId::ScanCity,
        SceneId::AbstractVoid,
    ];

    pub fn key(self) -> &'static str {
        match self {
            SceneId::RainyCity => "rainy_city",
            SceneId::DeepOcean => "deep_ocean",
            SceneId::NightSky => "night_sky",
            SceneId::Forest => "forest",
            SceneId::Mountain => "mountain",
            SceneId::Sunset => "sunset",
            SceneId::ScanCity => "scan_city",
            SceneId::AbstractVoid => "abstract_void",
        }
    }

    pub fn label_ja(self) -> &'static str {
        match self {
            SceneId::RainyCity => "雨の都市",
            SceneId::DeepOcean => "深海",
            SceneId::NightSky => "星空",
            SceneId::Forest => "森林",
            SceneId::Mountain => "山岳",
            SceneId::Sunset => "夕景",
            SceneId::ScanCity => "スキャン都市",
            SceneId::AbstractVoid => "抽象空間",
        }
    }

    /// 未知の ID は None (呼び出し側で既定値にする。LLM の出力でクラッシュしない)。
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "rainy_city" | "rain" | "city" => Some(SceneId::RainyCity),
            "deep_ocean" | "ocean" | "sea" | "underwater" => Some(SceneId::DeepOcean),
            "night_sky" | "sky" | "stars" | "starry_sky" => Some(SceneId::NightSky),
            "forest" | "woods" | "trees" => Some(SceneId::Forest),
            "mountain" | "mountains" | "peaks" => Some(SceneId::Mountain),
            "sunset" | "dusk" | "evening" => Some(SceneId::Sunset),
            "scan_city" | "scan" | "surveillance" | "briefing" | "map" => Some(SceneId::ScanCity),
            "abstract_void" | "abstract" | "void" => Some(SceneId::AbstractVoid),
            _ => None,
        }
    }

    /// シェーダーに渡す番号。
    pub fn shader_id(self) -> f32 {
        self as u8 as f32
    }

    /// 曲ごとの自動選択・情景の一覧に出すか。スキャン都市は映像モード (SCAN CITY) で選ぶので出さない
    pub fn auto_selectable(self) -> bool {
        self != SceneId::ScanCity
    }

    fn idx(self) -> usize {
        self as usize
    }
}

/// 背景の円形リングの型 (Abstract Layer)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RingStyle {
    /// 鏡像スペクトルリング (v0.3 までの形)
    #[default]
    Spectrum,
    /// 内=低音の太い弧 / 外=高音の細い目盛りが逆回転する二重リング
    Twin,
    /// 音の波形を閉じた輪で描き、残像が外へ広がる
    Wave,
    /// 同心円に並んだ光の粒
    Dots,
    /// 黒い円盤の縁から光条が伸びる日食
    Corona,
    /// 入れ子の多角形がコードで回る
    Geometric,
    /// 年輪: 直前 4 秒の音量を同心円に刻む (外ほど古い)
    TreeRings,
}

impl RingStyle {
    pub const ALL: [RingStyle; 7] =
        [RingStyle::Spectrum, RingStyle::Twin, RingStyle::Wave, RingStyle::Dots, RingStyle::Corona, RingStyle::Geometric, RingStyle::TreeRings];

    pub fn key(self) -> &'static str {
        match self {
            RingStyle::Spectrum => "spectrum",
            RingStyle::Twin => "twin",
            RingStyle::Wave => "wave",
            RingStyle::Dots => "dots",
            RingStyle::Corona => "corona",
            RingStyle::Geometric => "geometric",
            RingStyle::TreeRings => "tree_rings",
        }
    }

    pub fn label_ja(self) -> &'static str {
        match self {
            RingStyle::Spectrum => "スペクトル",
            RingStyle::Twin => "二重反転",
            RingStyle::Wave => "波形サークル",
            RingStyle::Dots => "粒子リング",
            RingStyle::Corona => "日食コロナ",
            RingStyle::Geometric => "幾何学",
            RingStyle::TreeRings => "年輪",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        RingStyle::ALL.into_iter().find(|r| r.key() == s.trim().to_ascii_lowercase())
    }

    pub fn shader_id(self) -> f32 {
        self as u8 as f32
    }
}

/// 最前面の表現 (ワイヤーの代わりに選べる)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForegroundStyle {
    /// 歌詞の 3D ワイヤーフレーム
    #[default]
    Wire,
    /// 主旋律の高さに沿って流れる光の帯
    Ribbon,
    /// 歌詞のモチーフを光の粒と細い線で結ぶ星座
    Constellation,
    /// 手前を漂うぼけた光の玉
    Bokeh,
    /// コードと拍で組み変わる光の万華鏡
    Kaleidoscope,
    /// 墨流し: 音で流れる模様に、強拍ごとに墨が落ちて押し広げる
    Ink,
    /// 波紋: 強拍ごとに水面へ輪が広がり、重なって干渉する
    Ripple,
    /// 光跡: コードで形が変わる軌道を、長時間露光のように光が描く
    Trails,
}

impl ForegroundStyle {
    pub const ALL: [ForegroundStyle; 8] = [
        ForegroundStyle::Wire,
        ForegroundStyle::Ribbon,
        ForegroundStyle::Constellation,
        ForegroundStyle::Bokeh,
        ForegroundStyle::Kaleidoscope,
        ForegroundStyle::Ink,
        ForegroundStyle::Ripple,
        ForegroundStyle::Trails,
    ];

    pub fn key(self) -> &'static str {
        match self {
            ForegroundStyle::Wire => "wire",
            ForegroundStyle::Ribbon => "ribbon",
            ForegroundStyle::Constellation => "constellation",
            ForegroundStyle::Bokeh => "bokeh",
            ForegroundStyle::Kaleidoscope => "kaleidoscope",
            ForegroundStyle::Ink => "ink",
            ForegroundStyle::Ripple => "ripple",
            ForegroundStyle::Trails => "trails",
        }
    }

    pub fn label_ja(self) -> &'static str {
        match self {
            ForegroundStyle::Wire => "ワイヤー",
            ForegroundStyle::Ribbon => "光の帯",
            ForegroundStyle::Constellation => "星座",
            ForegroundStyle::Bokeh => "前ボケ",
            ForegroundStyle::Kaleidoscope => "万華鏡",
            ForegroundStyle::Ink => "墨流し",
            ForegroundStyle::Ripple => "波紋",
            ForegroundStyle::Trails => "光跡",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        ForegroundStyle::ALL.into_iter().find(|r| r.key() == s.trim().to_ascii_lowercase())
    }

    /// 歌詞の線画 (ワイヤーの形) を使う表現か
    pub fn uses_wire_geometry(self) -> bool {
        matches!(self, ForegroundStyle::Wire | ForegroundStyle::Constellation)
    }
}

/// 曲の性格からリングの型を選ぶ (曲ごとの「ホーム」と、山場で切り替える型)。
pub fn ring_for_song(music: &MusicFeatures, home_scene: SceneId, seed: u32) -> (RingStyle, RingStyle) {
    let s = &music.summary;
    let tempo = if music.bpm > 0.0 { ((music.bpm - 70.0) / 100.0).clamp(0.0, 1.0) } else { 0.3 };
    let j = track_jitter(seed.rotate_left(7));
    let mut v = [
        0.3,                                                              // Spectrum
        0.25 + 0.35 * s.percussiveness + 0.2 * tempo,                     // Twin
        0.2 + 0.35 * s.vocal_presence + 0.2 * (1.0 - s.percussiveness),   // Wave
        0.2 + 0.3 * (1.0 - s.noisiness) + 0.1 * (1.0 - tempo),            // Dots
        0.15 + 0.35 * s.dynamic_range,                                    // Corona
        0.2 + 0.35 * s.harmonic_complexity + 0.15 * s.noisiness,          // Geometric
        0.15 + 0.25 * (1.0 - tempo) + 0.3 * s.dynamic_range,              // TreeRings
    ];
    // 情景との相性
    match home_scene {
        SceneId::NightSky => v[3] += 0.2,
        SceneId::DeepOcean => v[2] += 0.2,
        SceneId::Sunset | SceneId::Mountain => v[4] += 0.2,
        SceneId::RainyCity | SceneId::AbstractVoid => v[5] += 0.15,
        SceneId::ScanCity => {
            v[1] += 0.15;
            v[5] += 0.1;
        }
        SceneId::Forest => {
            v[3] += 0.1;
            v[6] += 0.2;
        }
    }
    for (x, y) in v.iter_mut().zip(j) {
        *x += y * 1.5;
    }
    let best = |v: &[f32; 7]| (0..v.len()).max_by(|&a, &b| v[a].total_cmp(&v[b])).unwrap_or(0);
    let home = best(&v);
    // 山場は「開く」型 (コロナ・二重反転・幾何学) からホームと違うもの
    let mut w = v;
    w[home] = f32::MIN;
    w[1] += 0.25;
    w[4] += 0.3;
    w[5] += 0.15;
    let peak = best(&w);
    (RingStyle::ALL[home], RingStyle::ALL[peak])
}

/// 曲ごとの前景の型 (設定が「自動」のとき)。歌詞の情景があれば線画、無ければ抽象的な光。
pub fn foreground_for_song(lyrics: Option<&LyricsAnalysis>, music: &MusicFeatures, seed: u32) -> ForegroundStyle {
    let lyric_lines = lyrics.map(|l| l.lines.len()).unwrap_or(0);
    let pick = seed.rotate_left(13) % 4;
    let s = &music.summary;
    if lyric_lines > 0 {
        if pick == 0 { ForegroundStyle::Constellation } else { ForegroundStyle::Wire }
    } else if s.vocal_presence > 0.45 {
        // 歌はあるが歌詞が無い: 旋律を追う表現
        if pick.is_multiple_of(2) { ForegroundStyle::Ribbon } else { ForegroundStyle::Trails }
    } else if s.percussiveness > 0.55 {
        // 打楽器が主役: 拍が形になる表現
        if pick.is_multiple_of(2) { ForegroundStyle::Ripple } else { ForegroundStyle::Kaleidoscope }
    } else {
        match pick {
            0 => ForegroundStyle::Ink,
            1 => ForegroundStyle::Trails,
            2 => ForegroundStyle::Kaleidoscope,
            _ => ForegroundStyle::Bokeh,
        }
    }
}

/// 感情ベクトル (各軸 0..1)。単一ラベルではなく混ざり具合で持つ (要件書 5.3)。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct EmotionVector {
    pub joy: f32,
    pub sadness: f32,
    pub tension: f32,
    pub nostalgia: f32,
    pub hope: f32,
    pub anger: f32,
    pub love: f32,
    pub calm: f32,
}

impl EmotionVector {
    pub const AXES: [&'static str; 8] = ["joy", "sadness", "tension", "nostalgia", "hope", "anger", "love", "calm"];

    pub fn to_array(self) -> [f32; 8] {
        [self.joy, self.sadness, self.tension, self.nostalgia, self.hope, self.anger, self.love, self.calm]
    }

    pub fn from_array(a: [f32; 8]) -> Self {
        let c = |x: f32| if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 };
        Self {
            joy: c(a[0]),
            sadness: c(a[1]),
            tension: c(a[2]),
            nostalgia: c(a[3]),
            hope: c(a[4]),
            anger: c(a[5]),
            love: c(a[6]),
            calm: c(a[7]),
        }
    }

    fn add(&mut self, o: &EmotionVector, w: f32) {
        let mut a = self.to_array();
        for (x, y) in a.iter_mut().zip(o.to_array()) {
            *x += y * w;
        }
        *self = Self { joy: a[0], sadness: a[1], tension: a[2], nostalgia: a[3], hope: a[4], anger: a[5], love: a[6], calm: a[7] };
    }

    fn scaled(self, k: f32) -> Self {
        Self::from_array(self.to_array().map(|x| x * k))
    }

    /// 2 つのベクトルの距離 (0..~2.8)。感情の転換点の検出に使う。
    pub fn distance(&self, o: &EmotionVector) -> f32 {
        self.to_array().iter().zip(o.to_array()).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt()
    }

    /// 最も強い軸の名前。
    pub fn dominant(&self) -> &'static str {
        let a = self.to_array();
        let i = (0..8).max_by(|&i, &j| a[i].total_cmp(&a[j])).unwrap_or(0);
        Self::AXES[i]
    }
}

/// 歌詞 1 行から感情ベクトルを作る (辞書の感情ラベル・快さ/激しさ・モチーフ・動きから)。
pub fn line_emotion(emotion: Emotion, valence: f32, arousal: f32, motifs: &[Motif], actions: &[Action], intensity: f32) -> EmotionVector {
    let mut v = EmotionVector::default();
    let k = 0.55 + 0.45 * intensity;
    match emotion {
        Emotion::Joy => v.joy += 0.8 * k,
        Emotion::Sadness => v.sadness += 0.8 * k,
        Emotion::Anger => v.anger += 0.8 * k,
        Emotion::Fear => v.tension += 0.8 * k,
        Emotion::Love => v.love += 0.8 * k,
        Emotion::Calm => v.calm += 0.8 * k,
        Emotion::Hope => v.hope += 0.8 * k,
        Emotion::Neutral => {}
    }
    // 快さ / 激しさ (辞書の連続値) を薄く足す
    v.joy += 0.3 * valence.max(0.0);
    v.sadness += 0.3 * (-valence).max(0.0);
    v.tension += 0.35 * arousal * (-valence).max(0.0) + 0.15 * arousal;
    v.calm += 0.25 * (1.0 - arousal) * (valence + 1.0) * 0.5;
    for m in motifs {
        match m {
            Motif::Dream | Motif::Moon | Motif::Snow => v.nostalgia += 0.25,
            Motif::Night | Motif::Rain => {
                v.nostalgia += 0.15;
                v.sadness += 0.1;
            }
            Motif::Tears => v.sadness += 0.3,
            Motif::Heart | Motif::Flower => v.love += 0.2,
            Motif::Star | Motif::Sun => v.hope += 0.2,
            Motif::Fire | Motif::Blade => v.tension += 0.2,
            Motif::Sea | Motif::Wind => v.calm += 0.15,
            _ => {}
        }
    }
    for a in actions {
        match a {
            Action::Rise | Action::Fly | Action::Shine | Action::Bloom => v.hope += 0.15,
            Action::Break | Action::Shout | Action::Run => v.tension += 0.15,
            Action::Fade | Action::Fall => v.nostalgia += 0.12,
            Action::Connect | Action::Dance => v.joy += 0.1,
            _ => {}
        }
    }
    EmotionVector::from_array(v.to_array())
}

/// 音だけから作る感情ベクトル (歌詞が無い曲・区間で使う)。
pub fn music_emotion(music: &MusicFeatures, sec: Option<&Section>) -> EmotionVector {
    let minor = music.key.mode == Mode::Minor;
    let energy = sec.map(|s| s.energy).unwrap_or(0.5);
    let tempo = if music.bpm > 0.0 { ((music.bpm - 70.0) / 100.0).clamp(0.0, 1.0) } else { 0.3 };
    let s = &music.summary;
    let arousal = (0.5 * energy + 0.3 * tempo + 0.2 * s.percussiveness).clamp(0.0, 1.0);
    let mut v = EmotionVector::default();
    if minor {
        v.sadness = 0.35 + 0.25 * (1.0 - arousal);
        v.nostalgia = 0.3 + 0.2 * (1.0 - arousal);
        v.tension = 0.25 + 0.4 * arousal;
    } else {
        v.joy = 0.3 + 0.35 * arousal;
        v.hope = 0.3 + 0.2 * energy;
    }
    v.calm = 0.6 * (1.0 - arousal);
    v.anger = 0.3 * (arousal * s.noisiness);
    EmotionVector::from_array(v.to_array())
}

/// シーン固有のパラメータ (0..1)。各シーンで意味が少し違う:
///
/// | | rainy_city | deep_ocean | night_sky | forest | mountain | sunset |
/// |---|---|---|---|---|---|---|
/// | density | 雨の強さ | 浮遊粒子の量 | 星の量 | 木々・蛍 | 雪・稜線の重なり | 雲の量 |
/// | fog | 霧・もや | 濁り | 雲 | 朝霧 | 雲海 | 霞 |
/// | light | 街の灯り・ネオン | 光の筋 | 銀河・月 | 木漏れ日 | 朝焼け | 太陽 |
/// | motion | 風 | 海流 | 星の巡り | 葉の揺れ | 雲の流れ | 雲の流れ |
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SceneEnv {
    pub density: f32,
    pub fog: f32,
    pub light: f32,
    pub motion: f32,
}

impl Default for SceneEnv {
    fn default() -> Self {
        Self { density: 0.5, fog: 0.4, light: 0.5, motion: 0.4 }
    }
}

impl SceneEnv {
    pub fn clamped(self) -> Self {
        let c = |x: f32| if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.5 };
        Self { density: c(self.density), fog: c(self.fog), light: c(self.light), motion: c(self.motion) }
    }

    pub fn to_array(self) -> [f32; 4] {
        [self.density, self.fog, self.light, self.motion]
    }

    pub fn lerp(self, o: SceneEnv, k: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * k;
        Self { density: l(self.density, o.density), fog: l(self.fog, o.fog), light: l(self.light, o.light), motion: l(self.motion, o.motion) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraMove {
    #[default]
    Still,
    SlowForward,
    Drift,
    Rise,
}

impl CameraMove {
    pub fn shader_id(self) -> f32 {
        self as u8 as f32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub movement: CameraMove,
    pub intensity: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    #[default]
    CrossFade,
    /// 同じシーンのまま、パラメータだけを補間する
    Parameter,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    pub kind: TransitionKind,
    /// 秒。境界をまたいで前後に半分ずつ使う
    pub duration: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EventSource {
    #[default]
    Rule,
    Llm,
    User,
}

/// Visual Score v6 のシーンイベント (要件書 7.2)。時刻順・隙間なし。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneEvent {
    pub start: f64,
    pub end: f64,
    pub scene: SceneId,
    pub emotion: EmotionVector,
    #[serde(default)]
    pub motifs: Vec<Motif>,
    /// 区間の歌詞に出てきた場所・時間帯・天気
    #[serde(default)]
    pub slots: SceneSlots,
    pub camera: Camera,
    pub environment: SceneEnv,
    /// Abstract Layer (既存の背景) をどれだけ残すか (0 = 情景だけ .. 1 = 抽象背景そのまま)
    pub abstract_mix: f32,
    pub transition: Transition,
    /// 情景の乱数の種 (街並み・星の配置など。曲ごとに変わる)
    pub seed: u32,
    /// 背景の円形リングの型 (山場では別の型に切り替わる)
    #[serde(default)]
    pub ring: RingStyle,
    /// 前景の型 (設定が「自動」のときに使う。曲の中では同じ)
    #[serde(default)]
    pub foreground: ForegroundStyle,
    pub confidence: f32,
    pub source: EventSource,
}

/// 情景スロット: 場所 (要件書 5.2 の Location)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Location {
    City,
    Sea,
    Sky,
    Forest,
    Mountain,
}

/// 情景スロット: 時間帯 (Time of Day)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeOfDay {
    Dawn,
    Day,
    Dusk,
    Night,
}

/// 情景スロット: 天気 (Weather)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weather {
    Clear,
    Rain,
    Snow,
    Fog,
    Storm,
    Wind,
}

/// 区間の情景スロット (歌詞に出てきた順で最も多いもの)。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneSlots {
    pub location: Option<Location>,
    pub time: Option<TimeOfDay>,
    pub weather: Option<Weather>,
}

#[derive(Clone, Copy)]
enum Slot {
    L(Location),
    T(TimeOfDay),
    W(Weather),
}

/// 情景スロットの辞書。日本語は部分一致、英語は単語の頭で一致させる。
#[rustfmt::skip]
const SLOT_WORDS: &[(&str, Slot)] = {
    use Location as L_;
    use Slot::*;
    use TimeOfDay as T_;
    use Weather as W_;
    &[
        // 場所
        ("街", L(L_::City)), ("都会", L(L_::City)), ("都市", L(L_::City)), ("ビル", L(L_::City)), ("交差点", L(L_::City)),
        ("駅", L(L_::City)), ("路地", L(L_::City)), ("ネオン", L(L_::City)), ("東京", L(L_::City)), ("歩道", L(L_::City)),
        ("city", L(L_::City)), ("street", L(L_::City)), ("town", L(L_::City)), ("neon", L(L_::City)), ("downtown", L(L_::City)),
        ("海", L(L_::Sea)), ("波", L(L_::Sea)), ("深海", L(L_::Sea)), ("水底", L(L_::Sea)), ("潮", L(L_::Sea)), ("溺", L(L_::Sea)),
        ("泳", L(L_::Sea)), ("沈", L(L_::Sea)), ("ocean", L(L_::Sea)), ("sea", L(L_::Sea)), ("wave", L(L_::Sea)),
        ("underwater", L(L_::Sea)), ("drown", L(L_::Sea)), ("deep", L(L_::Sea)), ("tide", L(L_::Sea)),
        ("空", L(L_::Sky)), ("宇宙", L(L_::Sky)), ("銀河", L(L_::Sky)), ("天", L(L_::Sky)),
        ("sky", L(L_::Sky)), ("galaxy", L(L_::Sky)), ("universe", L(L_::Sky)), ("heaven", L(L_::Sky)),
        ("森", L(L_::Forest)), ("林", L(L_::Forest)), ("木漏れ日", L(L_::Forest)), ("木々", L(L_::Forest)), ("葉", L(L_::Forest)),
        ("緑", L(L_::Forest)), ("草", L(L_::Forest)), ("蛍", L(L_::Forest)), ("樹", L(L_::Forest)),
        ("forest", L(L_::Forest)), ("woods", L(L_::Forest)), ("tree", L(L_::Forest)), ("leaf", L(L_::Forest)),
        ("leaves", L(L_::Forest)), ("green", L(L_::Forest)), ("firefl", L(L_::Forest)),
        ("山", L(L_::Mountain)), ("峰", L(L_::Mountain)), ("丘", L(L_::Mountain)), ("頂", L(L_::Mountain)), ("雲海", L(L_::Mountain)),
        ("崖", L(L_::Mountain)), ("mountain", L(L_::Mountain)), ("peak", L(L_::Mountain)), ("hill", L(L_::Mountain)),
        ("summit", L(L_::Mountain)), ("cliff", L(L_::Mountain)), ("valley", L(L_::Mountain)),
        // 時間帯
        ("朝", T(T_::Dawn)), ("夜明け", T(T_::Dawn)), ("朝焼け", T(T_::Dawn)), ("暁", T(T_::Dawn)), ("日の出", T(T_::Dawn)),
        ("dawn", T(T_::Dawn)), ("morning", T(T_::Dawn)), ("sunrise", T(T_::Dawn)), ("daybreak", T(T_::Dawn)),
        ("昼", T(T_::Day)), ("真昼", T(T_::Day)), ("青空", T(T_::Day)), ("日差し", T(T_::Day)), ("陽だまり", T(T_::Day)),
        ("noon", T(T_::Day)), ("daylight", T(T_::Day)), ("sunshine", T(T_::Day)), ("afternoon", T(T_::Day)),
        ("夕", T(T_::Dusk)), ("黄昏", T(T_::Dusk)), ("たそがれ", T(T_::Dusk)), ("茜", T(T_::Dusk)), ("夕焼け", T(T_::Dusk)),
        ("夕暮れ", T(T_::Dusk)), ("日暮れ", T(T_::Dusk)), ("sunset", T(T_::Dusk)), ("dusk", T(T_::Dusk)),
        ("twilight", T(T_::Dusk)), ("evening", T(T_::Dusk)),
        ("夜", T(T_::Night)), ("深夜", T(T_::Night)), ("真夜中", T(T_::Night)), ("今夜", T(T_::Night)), ("闇", T(T_::Night)),
        ("night", T(T_::Night)), ("midnight", T(T_::Night)), ("tonight", T(T_::Night)), ("dark", T(T_::Night)),
        // 天気
        ("晴", W(W_::Clear)), ("快晴", W(W_::Clear)), ("clear", W(W_::Clear)), ("sunny", W(W_::Clear)),
        ("雨", W(W_::Rain)), ("rain", W(W_::Rain)), ("drizzle", W(W_::Rain)),
        ("雪", W(W_::Snow)), ("snow", W(W_::Snow)), ("blizzard", W(W_::Snow)),
        ("霧", W(W_::Fog)), ("靄", W(W_::Fog)), ("もや", W(W_::Fog)), ("霞", W(W_::Fog)), ("fog", W(W_::Fog)), ("mist", W(W_::Fog)), ("haze", W(W_::Fog)),
        ("嵐", W(W_::Storm)), ("雷", W(W_::Storm)), ("稲妻", W(W_::Storm)), ("storm", W(W_::Storm)), ("thunder", W(W_::Storm)), ("lightning", W(W_::Storm)),
        ("風", W(W_::Wind)), ("wind", W(W_::Wind)), ("breeze", W(W_::Wind)),
    ]
};

fn slot_hits(text: &str) -> Vec<Slot> {
    let lower = text.to_lowercase();
    let mut out = Vec::new();
    for (w, s) in SLOT_WORDS {
        if w.is_ascii() {
            // 英単語は語の頭で一致 ("rain" は "rainy" に一致、"train" には一致しない)
            let hit = lower.match_indices(w).any(|(i, _)| i == 0 || !lower.as_bytes()[i - 1].is_ascii_alphabetic());
            if hit {
                out.push(*s);
            }
        } else if text.contains(w) {
            out.push(*s);
        }
    }
    out
}

fn location_votes(l: Location) -> [f32; N] {
    match l {
        Location::City => [1.0, 0.0, 0.0, 0.0, 0.0, 0.1, 0.45, 0.1],
        Location::Sea => [0.0, 1.0, 0.0, 0.0, 0.0, 0.2, 0.0, 0.0],
        Location::Sky => [0.0, 0.0, 0.6, 0.0, 0.2, 0.25, 0.05, 0.05],
        Location::Forest => [0.0, 0.0, 0.0, 1.0, 0.15, 0.0, 0.0, 0.0],
        Location::Mountain => [0.0, 0.0, 0.1, 0.15, 1.0, 0.1, 0.0, 0.0],
    }
}

fn time_votes(t: TimeOfDay) -> [f32; N] {
    match t {
        TimeOfDay::Dawn => [0.0, 0.0, 0.0, 0.2, 0.6, 0.35, 0.0, 0.0],
        TimeOfDay::Day => [0.0, 0.1, 0.0, 0.45, 0.4, 0.0, 0.05, 0.0],
        TimeOfDay::Dusk => [0.1, 0.0, 0.0, 0.0, 0.1, 1.0, 0.0, 0.0],
        TimeOfDay::Night => [0.35, 0.05, 0.55, 0.05, 0.0, 0.0, 0.2, 0.05],
    }
}

fn weather_votes(w: Weather) -> [f32; N] {
    match w {
        Weather::Clear => [0.0, 0.0, 0.25, 0.1, 0.3, 0.25, 0.0, 0.0],
        Weather::Rain => [0.9, 0.1, 0.0, 0.15, 0.0, 0.0, 0.05, 0.0],
        Weather::Snow => [0.15, 0.0, 0.3, 0.05, 0.55, 0.0, 0.0, 0.0],
        Weather::Fog => [0.15, 0.2, 0.0, 0.4, 0.3, 0.0, 0.05, 0.0],
        Weather::Storm => [0.5, 0.1, 0.0, 0.0, 0.1, 0.0, 0.15, 0.35],
        Weather::Wind => [0.05, 0.0, 0.1, 0.25, 0.35, 0.1, 0.0, 0.0],
    }
}

/// モチーフがどのシーンをどれだけ指すか ([`SceneId::ALL`] の並び)。
fn motif_votes(m: Motif) -> [f32; N] {
    //                       rain  ocean night forest mount sunset scan abstract
    match m {
        Motif::Rain => [1.0, 0.15, 0.0, 0.15, 0.0, 0.0, 0.05, 0.0],
        Motif::City => [1.0, 0.0, 0.15, 0.0, 0.0, 0.1, 0.55, 0.1],
        Motif::Tears => [0.55, 0.35, 0.1, 0.0, 0.0, 0.15, 0.0, 0.0],
        Motif::Night => [0.45, 0.0, 0.6, 0.05, 0.0, 0.0, 0.2, 0.0],
        Motif::Star => [0.0, 0.0, 1.0, 0.0, 0.1, 0.0, 0.0, 0.0],
        Motif::Moon => [0.05, 0.1, 0.9, 0.05, 0.1, 0.0, 0.0, 0.0],
        Motif::Dream => [0.0, 0.45, 0.5, 0.2, 0.0, 0.1, 0.0, 0.1],
        Motif::Snow => [0.15, 0.0, 0.5, 0.05, 0.6, 0.0, 0.0, 0.0],
        Motif::World => [0.0, 0.1, 0.45, 0.0, 0.4, 0.1, 0.3, 0.25],
        Motif::Sea => [0.0, 1.0, 0.1, 0.0, 0.0, 0.25, 0.0, 0.0],
        Motif::Mirror => [0.2, 0.45, 0.1, 0.0, 0.0, 0.0, 0.15, 0.2],
        Motif::Wind => [0.1, 0.1, 0.2, 0.35, 0.5, 0.1, 0.0, 0.0],
        Motif::Flower => [0.0, 0.1, 0.15, 0.7, 0.05, 0.25, 0.0, 0.0],
        Motif::Heart => [0.15, 0.1, 0.15, 0.1, 0.0, 0.35, 0.0, 0.05],
        Motif::Sun => [0.0, 0.1, 0.0, 0.2, 0.4, 0.8, 0.0, 0.1],
        Motif::Fire => [0.15, 0.0, 0.05, 0.0, 0.0, 0.45, 0.1, 0.4],
        Motif::Cyber => [0.35, 0.0, 0.0, 0.0, 0.0, 0.0, 0.65, 0.85],
        Motif::Blade => [0.1, 0.0, 0.0, 0.0, 0.1, 0.0, 0.35, 0.8],
    }
}

/// 音の特徴から見たシーンの事前の合い具合。歌詞が無い曲でも曲ごとに違うシーンになるように。
fn music_prior(music: &MusicFeatures) -> [f32; N] {
    let s = &music.summary;
    let env = &music.envelope;
    let avg = |v: &[u8]| if v.is_empty() { 0.5 } else { v.iter().map(|&x| x as f32).sum::<f32>() / v.len() as f32 / 255.0 };
    let energy = avg(&env.energy);
    let bright = avg(&env.brightness);
    let tempo = if music.bpm > 0.0 { ((music.bpm - 70.0) / 100.0).clamp(0.0, 1.0) } else { 0.3 };
    let arousal = (0.45 * energy + 0.3 * tempo + 0.25 * s.percussiveness).clamp(0.0, 1.0);
    let minor = (music.key.mode == Mode::Minor) as u8 as f32;
    let major = 1.0 - minor;
    let mid_tempo = 1.0 - ((tempo - 0.45).abs() * 2.2).min(1.0);
    let slow = 1.0 - tempo;
    [
        // 雨の都市: 短調・中くらいのテンポ・歌もの・ほどよいリズム
        0.22 * minor + 0.18 * mid_tempo + 0.15 * s.vocal_presence + 0.12 * s.percussiveness + 0.08 * s.noisiness,
        // 深海: 穏やか・打楽器が少ない・こもった音色・持続音
        0.3 * (1.0 - arousal) + 0.2 * (1.0 - s.percussiveness) + 0.15 * (1.0 - bright) + 0.08 * s.harmonic_complexity,
        // 星空: 明るい音色・ノイズが少ない・広いダイナミクス・ゆったり
        0.12 * major + 0.2 * bright + 0.12 * (1.0 - s.noisiness) + 0.12 * s.dynamic_range + 0.12 * slow,
        // 森林: アコースティック (歪みが少ない)・打楽器が控えめ・長調寄り
        0.25 * (1.0 - s.noisiness) + 0.15 * (1.0 - s.percussiveness) + 0.12 * major + 0.1 * mid_tempo,
        // 山岳: 壮大 (ダイナミクスが広い・和声が豊か・盛り上がる)
        0.25 * s.dynamic_range + 0.18 * s.harmonic_complexity + 0.12 * energy + 0.08 * major,
        // 夕景: 長調・中速・歌もの・温かい音色 (明るすぎない)
        0.2 * major + 0.15 * mid_tempo + 0.12 * s.vocal_presence + 0.12 * (1.0 - (bright - 0.5).abs() * 2.0),
        // スキャン都市: 張り詰めた短調・速めで打ち込み寄り・歌が前に出すぎない
        0.16 * minor * tempo + 0.16 * (s.percussiveness * tempo).sqrt() + 0.1 * (1.0 - s.vocal_presence) + 0.08 * s.noisiness - 0.1 * slow * major,
        // 抽象空間: 激しく・打楽器と歪みが強い (EDM・ロック) ときだけ
        0.32 * (arousal * s.percussiveness).sqrt() * s.noisiness.max(0.2) + 0.12 * (arousal - 0.6).max(0.0),
    ]
}

/// 曲ごとの小さな揺らぎ (似た曲でも全部同じにならないように)。曲名から決まるので毎回同じ。
fn track_jitter(seed: u32) -> [f32; N] {
    let mut x = seed | 1;
    let mut out = [0.0; N];
    for o in out.iter_mut().take(N - 1) {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *o = ((x >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.12;
    }
    out
}

/// シーン選択の材料になった票 (デバッグ表示・テスト用)。
#[derive(Debug, Clone, Copy, Default)]
pub struct SceneVotes(pub [f32; N]);

impl SceneVotes {
    pub fn best(&self) -> (SceneId, f32) {
        let i = (0..N).max_by(|&i, &j| self.0[i].total_cmp(&self.0[j])).unwrap_or(0);
        (SceneId::ALL[i], self.0[i])
    }
}

fn add_votes(v: &mut [f32; N], x: [f32; N], w: f32) {
    for (a, b) in v.iter_mut().zip(x) {
        *a += b * w;
    }
}

fn most<T: Copy + PartialEq>(items: &[(T, f32)]) -> Option<T> {
    let mut acc: Vec<(T, f32)> = Vec::new();
    for &(x, w) in items {
        match acc.iter_mut().find(|a| a.0 == x) {
            Some(a) => a.1 += w,
            None => acc.push((x, w)),
        }
    }
    acc.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|a| a.0)
}

/// 区間 1 つ分の材料 (歌詞の行から集めたもの)。
struct SectionInfo {
    votes: [f32; N],
    llm: Option<SceneId>,
    emotion: EmotionVector,
    motifs: Vec<Motif>,
    slots: SceneSlots,
    lyric_weight: f32,
}

/// 1 行分のシーン票 (モチーフ + 情景スロット)。
fn line_votes(motifs: &[Motif], slots: &[Slot], w: f32) -> [f32; N] {
    let mut v = [0.0; N];
    for (k, &m) in motifs.iter().enumerate() {
        add_votes(&mut v, motif_votes(m), w / (1.0 + 0.5 * k as f32));
    }
    for s in slots {
        let x = match *s {
            Slot::L(l) => location_votes(l),
            Slot::T(t) => time_votes(t),
            Slot::W(x) => weather_votes(x),
        };
        add_votes(&mut v, x, 0.8 * w);
    }
    v
}

fn gather(music: &MusicFeatures, lyrics: Option<&LyricsAnalysis>, sec: &Section) -> SectionInfo {
    let mut votes = [0.0f32; N];
    let mut llm_votes = [0.0f32; N];
    let mut emo = EmotionVector::default();
    let mut emo_w = 0.0;
    let mut motifs: Vec<Motif> = Vec::new();
    let (mut locs, mut times, mut weathers) = (Vec::new(), Vec::new(), Vec::new());
    let mut lyric_weight = 0.0;
    if let Some(l) = lyrics {
        for line in l.lines.iter().filter(|x| x.start < sec.end && x.end > sec.start) {
            let w = 0.6 + 0.4 * line.intensity;
            let slots = slot_hits(&line.text);
            for s in &slots {
                match *s {
                    Slot::L(x) => locs.push((x, w)),
                    Slot::T(x) => times.push((x, w)),
                    Slot::W(x) => weathers.push((x, w)),
                }
            }
            add_votes(&mut votes, line_votes(&line.motifs, &slots, w), 1.0);
            for &m in &line.motifs {
                if !motifs.contains(&m) {
                    motifs.push(m);
                }
            }
            if let Some(s) = line.scene {
                llm_votes[s.idx()] += w;
            }
            let e = line_emotion(line.emotion, line.mood.valence, line.mood.arousal, &line.motifs, &line.actions, line.intensity);
            emo.add(&e, w);
            emo_w += w;
            lyric_weight += w;
        }
    }
    let music_e = music_emotion(music, Some(sec));
    let emotion = if emo_w > 0.0 {
        let mut e = emo.scaled(1.0 / emo_w);
        e.add(&music_e, 0.35);
        e.scaled(1.0 / 1.35)
    } else {
        music_e
    };
    let llm_total: f32 = llm_votes.iter().sum();
    let llm = (llm_total > 0.0)
        .then(|| (0..N).max_by(|&i, &j| llm_votes[i].total_cmp(&llm_votes[j])).map(|i| SceneId::ALL[i]))
        .flatten()
        .filter(|s| llm_votes[s.idx()] >= 0.5 * llm_total);
    let slots = SceneSlots { location: most(&locs), time: most(&times), weather: most(&weathers) };
    mask_manual_only(&mut votes);
    let llm = llm.filter(|s| s.auto_selectable());
    SectionInfo { votes, llm, emotion, motifs, slots, lyric_weight }
}

/// 曲全体のシーン票 (ホームシーンを決める)。
pub fn song_votes(music: &MusicFeatures, lyrics: Option<&LyricsAnalysis>, seed: u32) -> SceneVotes {
    let prior = music_prior(music);
    let jitter = track_jitter(seed);
    let mut v = [0.0f32; N];
    for i in 0..N {
        v[i] = prior[i] + jitter[i];
    }
    if let Some(l) = lyrics {
        // 歌詞の情景 (モチーフ + スロット) は、音の事前分布より強く効かせる。
        // 行数で割って、長い曲ほど票が膨らむのを防ぐ
        let mut lv = [0.0f32; N];
        let mut llm = [0.0f32; N];
        for line in &l.lines {
            add_votes(&mut lv, line_votes(&line.motifs, &slot_hits(&line.text), 1.0), 1.0);
            if let Some(s) = line.scene {
                llm[s.idx()] += 1.0;
            }
        }
        let n = l.lines.len().max(1) as f32;
        let lsum: f32 = lv.iter().sum();
        if lsum > 0.0 {
            // 情景語が多い曲ほど歌詞を信じる (0.6..1.6)
            let k = (0.6 + lsum / n * 2.0).min(1.6);
            add_votes(&mut v, lv.map(|x| x / lsum), k);
        }
        for (m, w) in l.motifs.iter().take(5) {
            add_votes(&mut v, motif_votes(*m), 0.25 * w);
        }
        let total: f32 = llm.iter().sum();
        if total > 0.0 {
            add_votes(&mut v, llm.map(|x| x / total), 0.9);
        }
    }
    mask_manual_only(&mut v);
    SceneVotes(v)
}

/// 自動では選ばない情景 (スキャン都市) の票を消す。
fn mask_manual_only(v: &mut [f32; N]) {
    for s in SceneId::ALL.into_iter().filter(|s| !s.auto_selectable()) {
        v[s.idx()] = -1e6;
    }
}

/// 感情の転換点 (要件書 5.3): 隣り合う行の感情ベクトルが大きく変わる所で、長い区間を 2 つに分ける。
/// 分けた後半は別のイベントになり、情景かパラメータが切り替わる候補になる。
pub fn split_at_turning_points(sections: Vec<Section>, lyrics: Option<&LyricsAnalysis>) -> Vec<Section> {
    let Some(l) = lyrics else { return sections };
    let emo: Vec<(f64, EmotionVector)> = l
        .lines
        .iter()
        .map(|x| (x.start, line_emotion(x.emotion, x.mood.valence, x.mood.arousal, &x.motifs, &x.actions, x.intensity)))
        .collect();
    let mut out = Vec::with_capacity(sections.len());
    for sec in sections {
        if sec.end - sec.start < 16.0 {
            out.push(sec);
            continue;
        }
        let best = emo
            .windows(2)
            .filter(|w| w[1].0 > sec.start + 6.0 && w[1].0 < sec.end - 6.0)
            .map(|w| (w[1].0, w[0].1.distance(&w[1].1)))
            .filter(|&(_, d)| d > 0.6)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        match best {
            Some((t, _)) => {
                out.push(Section { end: t, ..sec.clone() });
                out.push(Section { start: t, ..sec });
            }
            None => out.push(sec),
        }
    }
    out
}

/// Visual Score のシーンイベント列を作る (時刻順・隙間なし)。
pub fn scene_events(music: &MusicFeatures, lyrics: Option<&LyricsAnalysis>, seed: u32) -> Vec<SceneEvent> {
    let duration = music.duration.max(0.1);
    let sections: Vec<Section> = if music.sections.is_empty() {
        vec![Section { start: 0.0, end: duration, label: "A".into(), kind: SectionKind::Verse, energy: 0.5, confidence: 1.0 }]
    } else {
        music.sections.clone()
    };
    let sections = split_at_turning_points(sections, lyrics);
    let song = song_votes(music, lyrics, seed);
    let (home, home_score) = song.best();
    let second = {
        let mut v = song.0;
        v[home.idx()] = f32::MIN;
        SceneVotes(v).best().1
    };
    let song_conf = (0.45 + (home_score - second) * 1.5).clamp(0.3, 0.95);
    let has_llm = lyrics.is_some_and(|l| l.lines.iter().any(|x| x.scene.is_some()));

    let (ring_home, ring_peak) = ring_for_song(music, home, seed);
    let foreground = foreground_for_song(lyrics, music, seed);
    let mut out: Vec<SceneEvent> = Vec::new();
    let mut prev_emotion: Option<EmotionVector> = None;
    for (si, sec) in sections.iter().enumerate() {
        let info = gather(music, lyrics, sec);
        let len = (sec.end - sec.start) as f32;
        // 区間の歌詞がはっきり別の情景を指すときだけホームから離れる (短い区間では離れない)
        let mut scene = home;
        let mut source = if has_llm { EventSource::Llm } else { EventSource::Rule };
        let mut conf = song_conf;
        if let Some(s) = info.llm {
            if len >= 6.0 {
                scene = s;
                source = EventSource::Llm;
                conf = 0.8;
            }
        } else if info.lyric_weight > 0.0 && len >= 8.0 {
            let local = SceneVotes(info.votes).best();
            let home_local = info.votes[home.idx()];
            if local.0 != home && local.1 >= 1.2 && local.1 > home_local + 0.9 {
                scene = local.0;
                source = EventSource::Rule;
                conf = (0.4 + 0.15 * (local.1 - home_local)).clamp(0.4, 0.85);
            }
        }

        let e = info.emotion;
        let energy = sec.energy;
        let kind = sec.staged_kind();
        let climax = kind.is_peak();
        let quiet = matches!(kind, SectionKind::Break | SectionKind::Intro | SectionKind::Outro);
        let has = |m: Motif| info.motifs.contains(&m);
        let environment = match scene {
            SceneId::RainyCity => SceneEnv {
                density: 0.3 + 0.35 * e.sadness + 0.3 * energy + if has(Motif::Rain) { 0.2 } else { 0.0 } - if quiet { 0.15 } else { 0.0 },
                fog: 0.25 + 0.35 * e.nostalgia + 0.2 * e.calm,
                light: 0.35 + 0.4 * energy + 0.2 * e.joy + 0.15 * e.love,
                motion: 0.2 + 0.35 * e.tension + 0.3 * energy,
            },
            SceneId::DeepOcean => SceneEnv {
                density: 0.35 + 0.3 * e.nostalgia + 0.25 * energy,
                fog: 0.3 + 0.3 * e.sadness + 0.2 * (1.0 - energy),
                light: 0.3 + 0.35 * e.hope + 0.3 * energy + if climax { 0.15 } else { 0.0 },
                motion: 0.15 + 0.3 * e.tension + 0.25 * energy,
            },
            SceneId::NightSky => SceneEnv {
                density: 0.45 + 0.3 * e.hope + 0.2 * energy,
                fog: 0.15 + 0.35 * e.sadness + 0.2 * e.nostalgia - if climax { 0.1 } else { 0.0 },
                light: 0.3 + 0.35 * energy + 0.25 * e.love + 0.2 * e.hope,
                motion: 0.15 + 0.25 * energy + 0.2 * e.tension,
            },
            SceneId::Forest => SceneEnv {
                density: 0.35 + 0.3 * e.calm + 0.2 * e.love + 0.15 * energy,
                fog: 0.25 + 0.35 * e.nostalgia + 0.2 * e.sadness + if info.slots.weather == Some(Weather::Fog) { 0.2 } else { 0.0 },
                light: 0.3 + 0.35 * e.hope + 0.25 * e.joy + 0.2 * energy,
                motion: 0.15 + 0.3 * energy + 0.2 * e.tension + if info.slots.weather == Some(Weather::Wind) { 0.2 } else { 0.0 },
            },
            SceneId::Mountain => SceneEnv {
                density: 0.3 + 0.3 * energy + if info.slots.weather == Some(Weather::Snow) || has(Motif::Snow) { 0.35 } else { 0.0 },
                fog: 0.3 + 0.3 * e.calm + 0.2 * e.nostalgia,
                light: 0.3 + 0.35 * e.hope + 0.3 * energy + if climax { 0.15 } else { 0.0 },
                motion: 0.15 + 0.35 * energy + 0.2 * e.tension,
            },
            SceneId::Sunset => SceneEnv {
                density: 0.3 + 0.25 * e.nostalgia + 0.2 * e.sadness,
                fog: 0.2 + 0.3 * e.nostalgia + 0.15 * e.calm,
                light: 0.35 + 0.3 * e.love + 0.2 * e.joy + 0.25 * energy,
                motion: 0.1 + 0.25 * energy + 0.15 * e.tension,
            },
            SceneId::ScanCity => SceneEnv {
                // density = 街の密度, fog = 遠景の霞, light = 走査光の強さ, motion = 走査の速さ
                density: 0.45 + 0.3 * energy + 0.15 * e.tension,
                fog: 0.2 + 0.3 * e.nostalgia + 0.2 * e.calm,
                light: 0.35 + 0.45 * energy + if climax { 0.15 } else { 0.0 },
                motion: 0.25 + 0.4 * energy + 0.25 * e.tension,
            },
            SceneId::AbstractVoid => SceneEnv { density: 0.3 + 0.5 * energy, fog: 0.2, light: 0.3 + 0.5 * energy, motion: 0.3 + 0.5 * e.tension },
        }
        .clamped();
        let camera = Camera {
            movement: match kind {
                SectionKind::Build => CameraMove::SlowForward,
                SectionKind::Climax | SectionKind::Chorus => CameraMove::Rise,
                SectionKind::Break | SectionKind::Intro | SectionKind::Outro => CameraMove::Still,
                SectionKind::Verse | SectionKind::Bridge => CameraMove::Drift,
            },
            intensity: (0.15 + 0.6 * energy).clamp(0.0, 1.0),
        };
        // サビでは抽象 (ワイヤー・グリッド) を強めて「一気に開放」、静かな区間は情景を主役に
        let abstract_mix = match scene {
            SceneId::AbstractVoid => 1.0,
            // 線画の都市が主役。抽象背景はうっすら残すだけ
            SceneId::ScanCity => (0.05 + 0.12 * energy + if climax { 0.08 } else { 0.0 }).clamp(0.04, 0.3),
            _ => (0.1 + 0.22 * energy + if climax { 0.15 } else { 0.0 } - if quiet { 0.05 } else { 0.0 }).clamp(0.06, 0.55),
        };
        let prev_scene = out.last().map(|p| p.scene);
        let turning = prev_emotion.is_some_and(|p| p.distance(&e) > 0.45);
        let transition = if prev_scene == Some(scene) {
            Transition { kind: TransitionKind::Parameter, duration: if turning { 2.5 } else { 4.0 } }
        } else {
            // 静かな区間への移行はゆっくり、山場への移行は短めに
            Transition { kind: TransitionKind::CrossFade, duration: if climax { 1.6 } else if quiet { 4.5 } else { 3.0 } }
        };
        prev_emotion = Some(e);
        out.push(SceneEvent {
            start: if si == 0 { 0.0 } else { sec.start },
            end: if si + 1 == sections.len() { duration.max(sec.end) } else { sec.end },
            scene,
            emotion: e,
            motifs: info.motifs,
            slots: info.slots,
            camera,
            environment,
            abstract_mix,
            transition,
            seed: seed.wrapping_add((scene as u32).wrapping_mul(0x9E37_79B9)),
            ring: if climax { ring_peak } else { ring_home },
            foreground,
            confidence: conf,
            source,
        });
    }
    out
}

/// 読み込んだイベント列を安全な値に直す (範囲外・NaN を丸め、時刻順にする)。
pub fn sanitize(events: &mut Vec<SceneEvent>) {
    events.retain(|e| e.start.is_finite() && e.end.is_finite() && e.end > e.start);
    events.sort_by(|a, b| a.start.total_cmp(&b.start));
    for e in events.iter_mut() {
        e.environment = e.environment.clamped();
        e.emotion = EmotionVector::from_array(e.emotion.to_array());
        e.abstract_mix = if e.abstract_mix.is_finite() { e.abstract_mix.clamp(0.0, 1.0) } else { 0.4 };
        e.camera.intensity = if e.camera.intensity.is_finite() { e.camera.intensity.clamp(0.0, 1.0) } else { 0.3 };
        e.transition.duration = if e.transition.duration.is_finite() { e.transition.duration.clamp(0.2, 10.0) } else { 3.0 };
        e.confidence = if e.confidence.is_finite() { e.confidence.clamp(0.0, 1.0) } else { 0.5 };
    }
}

/// 再生位置 t で見えているシーンの状態 (クロスフェード中は 2 つ)。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneMix {
    pub a: SceneId,
    pub b: SceneId,
    /// 0 = a だけ .. 1 = b だけ
    pub k: f32,
    pub env_a: SceneEnv,
    pub env_b: SceneEnv,
    pub seed_a: u32,
    pub seed_b: u32,
    pub abstract_mix: f32,
    pub camera: Camera,
    /// リング (a → b を k で)
    pub ring_a: RingStyle,
    pub ring_b: RingStyle,
    pub ring_k: f32,
    pub foreground: ForegroundStyle,
}

/// イベント列を時刻 t で評価する。境界の前後 `duration / 2` ずつを使って移り変わる。
pub fn mix_at(events: &[SceneEvent], t: f64) -> Option<SceneMix> {
    if events.is_empty() {
        return None;
    }
    let i = crate::score::index_at(events, t, |e| e.start).unwrap_or(0);
    let cur = &events[i];
    let smooth = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    // (from, to, k)
    let pair = if let Some(next) = events.get(i + 1).filter(|n| t > n.start - n.transition.duration as f64 * 0.5) {
        let d = next.transition.duration as f64;
        (cur, next, smooth(((t - (next.start - d * 0.5)) / d) as f32))
    } else if let Some(prev) = i.checked_sub(1).map(|p| &events[p]).filter(|_| t < cur.start + cur.transition.duration as f64 * 0.5) {
        let d = cur.transition.duration as f64;
        (prev, cur, smooth(((t - (cur.start - d * 0.5)) / d) as f32))
    } else {
        (cur, cur, 0.0)
    };
    let (a, b, k) = pair;
    let lerp = |x: f32, y: f32| x + (y - x) * k;
    if a.scene == b.scene {
        // 同じシーンならパラメータだけを補間して 1 つとして描く
        let env = a.environment.lerp(b.environment, k);
        return Some(SceneMix {
            a: a.scene,
            b: a.scene,
            k: 0.0,
            env_a: env,
            env_b: env,
            seed_a: a.seed,
            seed_b: a.seed,
            abstract_mix: lerp(a.abstract_mix, b.abstract_mix),
            camera: Camera { movement: if k < 0.5 { a.camera.movement } else { b.camera.movement }, intensity: lerp(a.camera.intensity, b.camera.intensity) },
            ring_a: a.ring,
            ring_b: b.ring,
            ring_k: if a.ring == b.ring { 0.0 } else { k },
            foreground: if k < 0.5 { a.foreground } else { b.foreground },
        });
    }
    Some(SceneMix {
        a: a.scene,
        b: b.scene,
        k,
        env_a: a.environment,
        env_b: b.environment,
        seed_a: a.seed,
        seed_b: b.seed,
        abstract_mix: lerp(a.abstract_mix, b.abstract_mix),
        camera: Camera { movement: if k < 0.5 { a.camera.movement } else { b.camera.movement }, intensity: lerp(a.camera.intensity, b.camera.intensity) },
            ring_a: a.ring,
            ring_b: b.ring,
            ring_k: if a.ring == b.ring { 0.0 } else { k },
            foreground: if k < 0.5 { a.foreground } else { b.foreground },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::{self, LyricsSource, lrc};
    use crate::score::{Envelope, Key, MusicSummary};

    fn features(minor: bool, bpm: f32, perc: f32, noisy: f32, bright: u8) -> MusicFeatures {
        let n = 600;
        let env = Envelope {
            fps: 10.0,
            energy: vec![120; n],
            low: vec![100; n],
            mid: vec![100; n],
            high: vec![100; n],
            brightness: vec![bright; n],
            onset: vec![50; n],
            sub_bass: vec![],
            percussive: vec![],
            vocal: vec![],
            noisiness: vec![],
            tension: vec![],
            pitch: vec![],
            snare: vec![],
            novelty: vec![],
        };
        let sec = |s: f64, e: f64, label: &str, kind, energy| Section { start: s, end: e, label: label.into(), kind, energy, confidence: 1.0 };
        MusicFeatures {
            duration: 60.0,
            bpm,
            tempo_confidence: 0.8,
            beats_per_bar: 4,
            key: Key { tonic: 0, mode: if minor { Mode::Minor } else { Mode::Major }, confidence: 0.8 },
            beats: vec![],
            onsets: vec![],
            chords: vec![],
            sections: vec![
                sec(0.0, 15.0, "A", SectionKind::Intro, 0.3),
                sec(15.0, 30.0, "B", SectionKind::Verse, 0.5),
                sec(30.0, 45.0, "C", SectionKind::Climax, 0.9),
                sec(45.0, 60.0, "B", SectionKind::Outro, 0.4),
            ],
            envelope: env,
            modulations: vec![],
            summary: MusicSummary { percussiveness: perc, noisiness: noisy, vocal_presence: 0.6, dynamic_range: 0.4, harmonic_complexity: 0.3, ..Default::default() },
        }
    }

    fn lyrics_of(text: &str) -> LyricsAnalysis {
        lyrics::analyze(LyricsSource::Synced { lines: lrc::parse(text).unwrap(), origin: "t.lrc".into() }, 60.0)
    }

    fn home(m: &MusicFeatures, l: Option<&LyricsAnalysis>) -> SceneId {
        let ev = scene_events(m, l, 42);
        // 曲の中で最も長く見えるシーン
        let mut best = (SceneId::AbstractVoid, 0.0);
        for s in SceneId::ALL {
            let d: f64 = ev.iter().filter(|e| e.scene == s).map(|e| e.end - e.start).sum();
            if d > best.1 {
                best = (s, d);
            }
        }
        best.0
    }

    #[test]
    fn lyrics_pick_matching_scene() {
        let m = features(true, 100.0, 0.4, 0.3, 120);
        let rain = lyrics_of("[00:01.00]雨の街で君を待っている\n[00:16.00]濡れた交差点 ネオンが滲む\n[00:31.00]傘も差さずに走り出す夜\n[00:46.00]雨音だけが残る\n");
        assert_eq!(home(&m, Some(&rain)), SceneId::RainyCity);
        let sea = lyrics_of("[00:01.00]深い海の底へ沈んでいく\n[00:16.00]青い波に揺られて\n[00:31.00]ocean ocean deep blue sea\n[00:46.00]水底で眠る\n");
        assert_eq!(home(&m, Some(&sea)), SceneId::DeepOcean);
        let stars = lyrics_of("[00:01.00]満天の星を見上げて\n[00:16.00]流れ星に願いを\n[00:31.00]月と星座が輝く夜空\n[00:46.00]銀河の彼方へ\n");
        assert_eq!(home(&m, Some(&stars)), SceneId::NightSky);
        let forest = lyrics_of("[00:01.00]森の木々をぬける風\n[00:16.00]木漏れ日の中を歩く\n[00:31.00]緑の葉が揺れる\n[00:46.00]蛍が舞う森\n");
        assert_eq!(home(&m, Some(&forest)), SceneId::Forest);
        let mountain = lyrics_of("[00:01.00]山の頂を目指して\n[00:16.00]雲海を越えて\n[00:31.00]峰の向こうへ\n[00:46.00]mountain peak\n");
        assert_eq!(home(&m, Some(&mountain)), SceneId::Mountain);
        let sunset = lyrics_of("[00:01.00]夕焼けの帰り道\n[00:16.00]黄昏に染まる\n[00:31.00]茜色の空の下\n[00:46.00]夕暮れに手を振る\n");
        assert_eq!(home(&m, Some(&sunset)), SceneId::Sunset);
    }

    #[test]
    fn songs_without_lyrics_still_differ() {
        // 激しく歪んだ曲と、穏やかで暗い曲と、明るく澄んだ曲は別のシーンになる
        let edm = features(true, 150.0, 0.95, 0.85, 180);
        let ambient = features(true, 70.0, 0.05, 0.1, 40);
        let a = home(&edm, None);
        let b = home(&ambient, None);
        assert_ne!(a, b, "曲の性格が違えばシーンも違う");
        assert_eq!(b, SceneId::DeepOcean);
    }

    #[test]
    fn events_cover_song_and_transitions_are_smooth() {
        let m = features(false, 120.0, 0.5, 0.3, 120);
        let l = lyrics_of("[00:01.00]夜の街に雨が降る\n[00:16.00]雨に濡れたビル\n[00:31.00]満天の星 銀河 流れ星 月の光\n[00:38.00]星座が輝く夜空 星 星\n[00:46.00]雨の街\n");
        let ev = scene_events(&m, Some(&l), 7);
        assert_eq!(ev.first().unwrap().start, 0.0);
        assert!(ev.windows(2).all(|w| (w[0].end - w[1].start).abs() < 1e-9), "隙間なし");
        assert!(ev.iter().any(|e| e.scene == SceneId::NightSky), "サビの歌詞が星空なら切り替わる: {:?}", ev.iter().map(|e| e.scene).collect::<Vec<_>>());
        // 境界ではクロスフェードしている
        let b = ev.iter().find(|e| e.scene == SceneId::NightSky).unwrap().start;
        let mid = mix_at(&ev, b).unwrap();
        assert!(mid.k > 0.2 && mid.k < 0.8 && mid.a != mid.b);
        // 区間の中ほどでは 1 つのシーン
        let inside = mix_at(&ev, b + 7.0).unwrap();
        assert_eq!(inside.a, inside.b);
    }

    #[test]
    fn llm_scene_overrides_rules_and_bad_values_are_sanitized() {
        let m = features(true, 100.0, 0.4, 0.3, 120);
        let mut l = lyrics_of("[00:01.00]雨の街\n[00:16.00]雨の街\n[00:31.00]雨の街\n[00:46.00]雨の街\n");
        for line in l.lines.iter_mut() {
            line.scene = Some(SceneId::Sunset);
        }
        let mut ev = scene_events(&m, Some(&l), 1);
        assert!(ev.iter().all(|e| e.scene == SceneId::Sunset && e.source == EventSource::Llm));
        ev[0].environment.density = f32::NAN;
        ev[0].abstract_mix = 7.0;
        ev[1].transition.duration = -3.0;
        sanitize(&mut ev);
        assert_eq!(ev[0].environment.density, 0.5);
        assert_eq!(ev[0].abstract_mix, 1.0);
        assert!(ev[1].transition.duration >= 0.2);
        assert_eq!(SceneId::parse("UNKNOWN_SCENE"), None);
        assert_eq!(SceneId::parse("deep-ocean"), Some(SceneId::DeepOcean));
    }

    #[test]
    fn emotion_vector_reflects_lyrics() {
        let sad = line_emotion(Emotion::Sadness, -0.6, 0.3, &[Motif::Tears], &[Action::Fall], 0.7);
        let joy = line_emotion(Emotion::Joy, 0.7, 0.6, &[Motif::Sun], &[Action::Dance], 0.7);
        assert!(sad.sadness > 0.6 && sad.joy < 0.2);
        assert!(joy.joy > 0.6 && joy.sadness < 0.2);
        assert!(sad.distance(&joy) > 0.5);
        assert_eq!(sad.dominant(), "sadness");
    }

    #[test]
    fn emotional_turning_point_splits_long_section() {
        let sec = vec![Section { start: 0.0, end: 40.0, label: "A".into(), kind: SectionKind::Verse, energy: 0.5, confidence: 1.0 }];
        let l = lyrics_of("[00:01.00]悲しい涙 泣いている 寂しい
[00:08.00]涙がこぼれる 悲しみ
[00:20.00]嬉しい 笑顔 楽しい 幸せ
[00:30.00]笑って踊ろう 喜び
");
        let out = split_at_turning_points(sec, Some(&l));
        assert_eq!(out.len(), 2, "{out:?}");
        assert!((out[0].end - 20.0).abs() < 1e-6);
    }

    #[test]
    fn slot_words_match_word_starts_only() {
        assert!(matches!(slot_hits("the train").as_slice(), []));
        assert!(slot_hits("rainy night").iter().any(|s| matches!(s, Slot::W(Weather::Rain))));
        assert!(slot_hits("夕焼けの空").iter().any(|s| matches!(s, Slot::T(TimeOfDay::Dusk))));
    }
}
