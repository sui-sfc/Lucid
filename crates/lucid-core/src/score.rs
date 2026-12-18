//! Visual Score: 解析結果と演出指示をまとめた「演出の台本」。
//!
//! 再生前に一度だけ作り、JSON でキャッシュする。レンダラはこれと再生位置だけを見て描画する。
//! 解析ロジックやテーマを変えても、この型が境界になるので互いに影響しない。

use crate::decode::TrackMeta;
use crate::lyrics::LyricsAnalysis;
use crate::lyrics::lexicon::{Action, Emotion, Person};
use crate::semantics::SceneEvent;
use crate::sketch::WirePrim;
use serde::{Deserialize, Serialize};

/// 形式を変えたら上げる。古いキャッシュは読み捨てて再解析する。
pub const SCORE_VERSION: u32 = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisualScore {
    pub version: u32,
    pub meta: TrackMeta,
    pub music: MusicFeatures,
    pub lyrics: Option<LyricsAnalysis>,
    pub direction: Direction,
}

/// 音から得た特徴量 (歌詞が無くても必ずある)。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicFeatures {
    pub duration: f64,
    pub bpm: f32,
    pub tempo_confidence: f32,
    /// 推定された 1 小節あたりの拍数 (通常 4、ワルツ等では 3)
    #[serde(default = "default_beats_per_bar")]
    pub beats_per_bar: u8,
    pub key: Key,
    pub beats: Vec<Beat>,
    pub onsets: Vec<Onset>,
    pub chords: Vec<Chord>,
    pub sections: Vec<Section>,
    pub envelope: Envelope,
    /// 曲中の転調 (ラスサビの半音/全音上げなど)
    #[serde(default)]
    pub modulations: Vec<Modulation>,
    /// 曲全体の音楽的な統計サマリ
    #[serde(default)]
    pub summary: MusicSummary,
}

fn default_beats_per_bar() -> u8 {
    4
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Beat {
    pub t: f64,
    pub strength: f32,
    pub downbeat: bool,
}

/// オンセットの帯域・打撃種別 (HPSS 解析で分類)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OnsetKind {
    Kick,
    Snare,
    HiHat,
    #[default]
    Tonal,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Onset {
    pub t: f64,
    pub strength: f32,
    #[serde(default)]
    pub kind: OnsetKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Major,
    Minor,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Key {
    /// 主音の音名 (0 = C, 1 = C#, ... 11 = B)
    pub tonic: u8,
    pub mode: Mode,
    pub confidence: f32,
}

pub const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

impl Key {
    pub fn name(&self) -> String {
        let m = if self.mode == Mode::Major { "major" } else { "minor" };
        format!("{} {m}", NOTE_NAMES[self.tonic as usize % 12])
    }

    /// 平行調 (例: C major と A minor) も同じ調性圏とみなすか判定する。
    pub fn same_tonality(&self, other: &Key) -> bool {
        if self.tonic == other.tonic && self.mode == other.mode {
            return true;
        }
        match (self.mode, other.mode) {
            (Mode::Major, Mode::Minor) => (self.tonic + 9) % 12 == other.tonic,
            (Mode::Minor, Mode::Major) => (self.tonic + 3) % 12 == other.tonic,
            _ => false,
        }
    }
}

/// 曲の途中で検出された転調。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Modulation {
    pub t: f64,
    pub from: Key,
    pub to: Key,
    /// 半音単位の変化量 (-6..=+6)
    pub semitones: i8,
}

/// 曲全体の音楽解析サマリ (HUD や CLI 表示・演出強度調整に使う)。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MusicSummary {
    /// パーカッシブ比率 (0 = アンビエント/持続音中心 .. 1 = 打楽器が強い)
    pub percussiveness: f32,
    /// シンコペーション度 (拍裏のアクセントの多さ 0..1)
    pub syncopation: f32,
    /// ダイナミックレンジ (音量の振れ幅 0..1)
    pub dynamic_range: f32,
    /// ハーモニーの複雑さ (ユニークコード数・進行変化率 0..1)
    pub harmonic_complexity: f32,
    /// ボーカル・主旋律帯域の存在率 (0..1)
    pub vocal_presence: f32,
    /// ノイズ感・歪み感の平均 (0..1)
    pub noisiness: f32,
    /// 検出された代表的なコード進行パターン (王道進行・丸サ進行・小室進行・カノン進行など)
    #[serde(default)]
    pub progressions: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChordQuality {
    Major,
    Minor,
    Dom7,
    Maj7,
    Min7,
    Sus4,
    Dim,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Chord {
    pub start: f64,
    pub end: f64,
    pub root: u8,
    pub quality: ChordQuality,
    /// 主調に対する和声的緊張度 (0 = トニック安定 .. 1 = ドミナント/ディミニッシュ/非ダイアトニック)
    #[serde(default)]
    pub tension: f32,
}

impl Chord {
    pub fn name(&self) -> String {
        let q = match self.quality {
            ChordQuality::Major => "",
            ChordQuality::Minor => "m",
            ChordQuality::Dom7 => "7",
            ChordQuality::Maj7 => "M7",
            ChordQuality::Min7 => "m7",
            ChordQuality::Sus4 => "sus4",
            ChordQuality::Dim => "dim",
        };
        format!("{}{q}", NOTE_NAMES[self.root as usize % 12])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SectionKind {
    Intro,
    Verse,
    Build,
    /// 曲の山場 (一度しか現れない、または繰り返しが確かめられないもの。ドロップなど)
    Climax,
    /// 繰り返し現れる山場 (サビ)
    Chorus,
    /// 一度しか現れず、サビとサビの間にある展開部 (C メロ)
    Bridge,
    /// 曲の途中の静かな部分 (間奏・ブレイク)
    Break,
    Outro,
}

impl SectionKind {
    /// 山場 (Climax / Chorus) か。
    pub fn is_peak(self) -> bool {
        matches!(self, SectionKind::Climax | SectionKind::Chorus)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Section {
    pub start: f64,
    pub end: f64,
    /// 似た響きの区間には同じ記号 (A, B, C...) が付く
    pub label: String,
    pub kind: SectionKind,
    /// 曲内での相対的な盛り上がり (0..1)
    pub energy: f32,
    /// 役割 (`kind`) の推定の確からしさ (0..1)。低いときは役割に頼った演出を控える
    #[serde(default = "full_confidence")]
    pub confidence: f32,
}

fn full_confidence() -> f32 {
    1.0
}

/// これより確からしさが低い区間は、役割に応じた大きな演出をせず音の特徴だけで演出する。
pub const SECTION_CONFIDENCE_MIN: f32 = 0.45;

impl Section {
    /// 演出に使う役割。確からしさが低い山場・展開部・溜めは Verse (音の特徴だけで演出) として扱う。
    pub fn staged_kind(&self) -> SectionKind {
        match self.kind {
            SectionKind::Climax | SectionKind::Chorus | SectionKind::Bridge | SectionKind::Build
                if self.confidence < SECTION_CONFIDENCE_MIN =>
            {
                SectionKind::Verse
            }
            k => k,
        }
    }
}

/// 一定間隔でサンプリングした連続値の特徴量。容量節約のため 0..255 に量子化して持つ。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub fps: f32,
    pub energy: Vec<u8>,
    pub low: Vec<u8>,
    pub mid: Vec<u8>,
    pub high: Vec<u8>,
    pub brightness: Vec<u8>,
    pub onset: Vec<u8>,
    /// サブベース (20..100 Hz)
    #[serde(default)]
    pub sub_bass: Vec<u8>,
    /// パーカッシブ強度 (HPSS 分離)
    #[serde(default)]
    pub percussive: Vec<u8>,
    /// ボーカル・主旋律帯域の存在感
    #[serde(default)]
    pub vocal: Vec<u8>,
    /// スペクトル平坦度 (ノイズ感・歪み・シンバル)
    #[serde(default)]
    pub noisiness: Vec<u8>,
    /// 和声＋エネルギーの緊張度 (0..1)
    #[serde(default)]
    pub tension: Vec<u8>,
    /// 主旋律の推定ピッチ高さ (0..1)
    #[serde(default)]
    pub pitch: Vec<u8>,
    /// スネア/クラップ帯域の打撃強度 (0..1)
    #[serde(default)]
    pub snare: Vec<u8>,
    /// 構造変化の新規性 (展開の変わり目・フィルインの予兆 0..1)
    #[serde(default)]
    pub novelty: Vec<u8>,
}

impl Envelope {
    /// 時刻 t の値を線形補間して 0..1 で返す。
    pub fn sample(&self, series: &[u8], t: f64) -> f32 {
        if series.is_empty() {
            return 0.0;
        }
        let x = (t * self.fps as f64).max(0.0);
        let i = (x as usize).min(series.len() - 1);
        let j = (i + 1).min(series.len() - 1);
        let f = (x - i as f64).clamp(0.0, 1.0) as f32;
        (series[i] as f32 * (1.0 - f) + series[j] as f32 * f) / 255.0
    }
}

/// 演出家 ([`crate::director`]) が決めた演出指示。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Direction {
    /// 曲全体のムード
    pub mood: Mood,
    /// 時刻ごとの配色 (各区間の頭に置く)。レンダラは前後をなめらかにつなぐ
    pub palettes: Vec<PaletteCue>,
    /// 溜め・ドロップ・転調などの時間指定の演出
    pub cues: Vec<Cue>,
    /// コードごとの色相のずらし量 (ラジアン)。chords と同じ並び
    pub chord_hue: Vec<f32>,
    /// ワイヤーアニメーションの場面 (時刻順・隙間なし)
    pub wire: Vec<WireScene>,
    /// 歌詞 1 行ごとのカットイン・配置・動きの演出指示 (曲解析連動)
    #[serde(default)]
    pub lyric_cues: Vec<LyricCue>,
    /// v6: Scene Layer のシーンイベント (時刻順・隙間なし)。空なら情景を描かない
    #[serde(default)]
    pub scenes: Vec<SceneEvent>,
}

/// 歌詞 1 行の登場・配置スタイル (曲構造・ドロップ・転調・テンション・人称から先読み決定)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LyricStyle {
    /// 標準: 下部中央からスッと浮き上がるシネマティック字幕
    #[default]
    Bottom,
    /// 左端から高速スライドするサイバーカットイン帯 (サビ・高テンション・疾走フレーズ)
    CutInLeft,
    /// 右端から高速スライドするサイバーカットイン帯 (サビ交互・対比フレーズ)
    CutInRight,
    /// 中央スラムインパクト (ドロップ・転調・叫び/破壊の決め台詞)
    CenterImpact,
    /// 左サイド・エディトリアル字幕 (ブレイク・一人称モノローグ)
    SideLeft,
    /// 右サイド・エディトリアル字幕 (ブレイク・二人称への呼びかけ)
    SideRight,
    /// 静かに浮上するフローティング字幕 (BuildUp・希望・昇る/飛ぶ)
    FloatRise,
}

/// 歌詞行に付加するキネティックモーション (動きの語・感情・リズム連動)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LyricMotion {
    #[default]
    Gentle,
    /// 高速スラッシュ進入 + わずかな水平ドリフト
    Slash,
    /// 拍に合わせた軽やかなバウンス・揺れ
    Bounce,
    /// 登場直後のみ鋭く震えてビタ止めするマイクログリッチ
    GlitchSnap,
    /// 光がふわっと広がる開花スケール
    Bloom,
    /// しっとり沈み込む・落ちる動き
    DriftDown,
}

/// 歌詞 1 行ごとの先読み演出キュー。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricCue {
    /// 対応する `lyrics.lines` のインデックス
    pub line: usize,
    pub style: LyricStyle,
    pub motion: LyricMotion,
    /// 縦方向の配置帯 (0.0=上寄り .. 1.0=下寄り)
    pub lane_y: f32,
    /// 演出の強さ (0..1)
    pub emphasis: f32,
}

/// ワイヤーで描く形。歌詞のモチーフ・感情、または曲の区間から選ばれる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireShape {
    // 情景 (歌詞のモチーフ)
    Rain,
    Snowflake,
    Star,
    Moon,
    Sun,
    Waves,
    Flame,
    Flower,
    Wind,
    Heart,
    Tear,
    Constellation,
    City,
    Knot,
    /// 刃・雷・斬撃・弾丸 (アニソンバトル/アクション系)
    Blade,
    /// 電脳・回路・データ・ノイズ (サイバーパンク系)
    Cyber,
    /// 世界・運命・時計・歯車・扉 (アニソン壮大系)
    Clockwork,
    /// 鏡・硝子・仮面・瞳 (反射・プリズム系)
    Prism,
    // 感情 (モチーフが無い行)
    Burst,
    Curtain,
    Spikes,
    Cage,
    Torus,
    Helix,
    // 曲の区間 (歌詞が無い部分)
    Tunnel,
}

/// ワイヤーアニメーションの 1 場面 (歌詞の 1 行、または歌詞の無い区間)。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireScene {
    pub start: f64,
    pub end: f64,
    pub shape: WireShape,
    pub emotion: Emotion,
    pub actions: Vec<Action>,
    pub person: Option<Person>,
    /// 0..1: 線の太さ・光・動きの大きさ
    pub intensity: f32,
    /// 形のばらつき用の乱数の種 (同じ歌詞なら同じ形になる)
    pub seed: u32,
    /// 歌詞の何行目か (歌詞の無い区間は None)
    pub line: Option<usize>,
    /// 行の中で動きの語が歌われる時刻 (「壊れた」で砕ける、など)
    pub events: Vec<(f64, Action)>,
    /// LLM の絵コンテ。空でなければ `shape` の代わりにこれを組み立てて描く
    #[serde(default)]
    pub sketch: Vec<WirePrim>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Mood {
    /// 明るさ・快さ (-1 暗い .. +1 明るい)
    pub valence: f32,
    /// 激しさ (0 穏やか .. 1 激しい)
    pub arousal: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PaletteCue {
    pub t: f64,
    /// [背景, 主色, アクセント] のリニア RGB
    pub colors: [[f32; 3]; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CueKind {
    /// 山場の手前で徐々に緊張を高める
    BuildUp,
    /// 山場の頭の一撃
    Drop,
    /// 静かな区間
    Breakdown,
    /// 転調 (キーの移動による視界・配色の急変)
    Modulation,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub kind: CueKind,
    pub strength: f32,
}

/// 時刻で並んだ列から「t 以下で最後の要素」の位置を二分探索で返す。
pub fn index_at<T>(items: &[T], t: f64, key: impl Fn(&T) -> f64) -> Option<usize> {
    let n = items.partition_point(|x| key(x) <= t);
    n.checked_sub(1)
}

impl VisualScore {
    pub fn section_at(&self, t: f64) -> Option<&Section> {
        index_at(&self.music.sections, t, |s| s.start).map(|i| &self.music.sections[i])
    }

    pub fn wire_at(&self, t: f64) -> Option<usize> {
        index_at(&self.direction.wire, t, |w| w.start)
    }

    pub fn chord_at(&self, t: f64) -> Option<(usize, &Chord)> {
        let i = index_at(&self.music.chords, t, |c| c.start)?;
        let c = &self.music.chords[i];
        (t < c.end).then_some((i, c))
    }

    pub fn scene_at(&self, t: f64) -> Option<&SceneEvent> {
        index_at(&self.direction.scenes, t, |e| e.start).map(|i| &self.direction.scenes[i])
    }

    pub fn lyric_cue_for(&self, line_idx: usize) -> Option<&LyricCue> {
        self.direction
            .lyric_cues
            .get(line_idx)
            .filter(|c| c.line == line_idx)
            .or_else(|| self.direction.lyric_cues.iter().find(|c| c.line == line_idx))
    }
}
