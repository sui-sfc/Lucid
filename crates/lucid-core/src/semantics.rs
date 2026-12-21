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

mod scene_votes;
mod styles;
pub use scene_votes::*;
pub use styles::*;

/// シーンの数 (票の配列の長さ)。
pub const N: usize = 8;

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


#[cfg(test)]
mod tests;
