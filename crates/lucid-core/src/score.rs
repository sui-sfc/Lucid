//! Visual Score: 解析結果と演出指示をまとめた「演出の台本」。
//!
//! 再生前に一度だけ作り、JSON でキャッシュする。レンダラはこれと再生位置だけを見て描画する。
//! 解析ロジックやテーマを変えても、この型が境界になるので互いに影響しない。

use crate::decode::TrackMeta;
use crate::lyrics::LyricsAnalysis;
use crate::lyrics::lexicon::{Action, Emotion, Person};
use crate::sketch::WirePrim;
use serde::{Deserialize, Serialize};

/// 形式を変えたら上げる。古いキャッシュは読み捨てて再解析する。
pub const SCORE_VERSION: u32 = 3;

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
    pub key: Key,
    pub beats: Vec<Beat>,
    pub onsets: Vec<Onset>,
    pub chords: Vec<Chord>,
    pub sections: Vec<Section>,
    pub envelope: Envelope,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Beat {
    pub t: f64,
    pub strength: f32,
    pub downbeat: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Onset {
    pub t: f64,
    pub strength: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Major,
    Minor,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChordQuality {
    Major,
    Minor,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Chord {
    pub start: f64,
    pub end: f64,
    pub root: u8,
    pub quality: ChordQuality,
}

impl Chord {
    pub fn name(&self) -> String {
        let q = if self.quality == ChordQuality::Minor { "m" } else { "" };
        format!("{}{q}", NOTE_NAMES[self.root as usize % 12])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SectionKind {
    Intro,
    Verse,
    Build,
    /// サビ・ドロップなど曲の山場
    Climax,
    /// 曲の途中の静かな部分 (間奏・ブレイク)
    Break,
    Outro,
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
    /// 溜め・ドロップなどの時間指定の演出
    pub cues: Vec<Cue>,
    /// コードごとの色相のずらし量 (ラジアン)。chords と同じ並び
    pub chord_hue: Vec<f32>,
    /// ワイヤーアニメーションの場面 (時刻順・隙間なし)
    pub wire: Vec<WireScene>,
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
}
