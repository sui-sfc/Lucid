//! 歌詞の辞書 (オフライン・無料)。
//!
//! 1 つの語に次の情報を持たせている:
//! - 快さ (valence) と激しさ (arousal): ムードの計算に使う
//! - タグ: 情景 ([`Motif`])、感情 ([`Emotion`])、動き ([`Action`])、人称 ([`Person`])
//!
//! 形態素解析はせず、日本語は部分一致 (漢字の語幹で活用をまとめて拾う)、
//! 英語は単語単位 (簡単な語形変化を含む) で数える。
//! 直後 (日本語) / 直前 (英語) の否定語を見て、「悲しくない」「can't fly」のような否定を扱う。
//! アニソン・ボカロ・J-POP・サイバーパンク楽曲の頻出語彙を幅広く収録している。

use serde::{Deserialize, Serialize};

/// 情景モチーフ。ワイヤーの形や粒子の動きになる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Motif {
    Rain,
    Snow,
    Star,
    Moon,
    Sun,
    Sea,
    Fire,
    Flower,
    Wind,
    Heart,
    Tears,
    Night,
    City,
    Dream,
    /// 刃・剣・雷・閃光・弾丸・鎖 (バトル・疾走アニソン系)
    Blade,
    /// 電脳・回路・ノイズ・グリッチ・データ・機械 (サイバーパンク系)
    Cyber,
    /// 世界・運命・時計・歯車・扉・迷宮・永遠 (壮大・世界系アニソン)
    World,
    /// 鏡・硝子・仮面・瞳・結晶 (反射・プリズム系)
    Mirror,
}

/// 行の感情。ワイヤーの動きの質 (なめらか・震え・垂れ下がる…) になる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum Emotion {
    #[default]
    Neutral,
    Joy,
    Sadness,
    Anger,
    Fear,
    Love,
    Calm,
    Hope,
}

impl Emotion {
    pub fn label_ja(self) -> &'static str {
        match self {
            Emotion::Neutral => "中立",
            Emotion::Joy => "喜び",
            Emotion::Sadness => "悲しみ",
            Emotion::Anger => "怒り",
            Emotion::Fear => "不安",
            Emotion::Love => "愛",
            Emotion::Calm => "穏やか",
            Emotion::Hope => "希望",
        }
    }
}

/// 歌詞に出てくる動き。ワイヤーの変形 (昇る・落ちる・砕ける…) になる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Action {
    Rise,
    Fall,
    Fly,
    Spin,
    Dance,
    Run,
    Break,
    Connect,
    Bloom,
    Fade,
    Sway,
    Shine,
    Shout,
}

/// 人称。ワイヤーの構図 (中央に 1 つ / 離れた所に 1 つ / 2 つが寄り添う) になる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Person {
    Me,
    You,
    Us,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag {
    M(Motif),
    E(Emotion),
    A(Action),
    P(Person),
}

#[derive(Debug)]
pub struct Entry {
    pub word: &'static str,
    /// (快さ, 激しさ)。人称など感情を持たない語は None
    pub affect: Option<(f32, f32)>,
    pub tags: &'static [Tag],
}

const fn w(word: &'static str, v: f32, a: f32, tags: &'static [Tag]) -> Entry {
    Entry { word, affect: Some((v, a)), tags }
}
const fn n(word: &'static str, tags: &'static [Tag]) -> Entry {
    Entry { word, affect: None, tags }
}

use Action::*;
use Emotion::*;
use Motif::*;
use Person::*;
use Tag::{A, E, M, P};

#[rustfmt::skip]
pub const LEXICON: &[Entry] = &[
    // ── 情景: 雨・嵐 ──
    w("雨", -0.2, 0.3, &[M(Rain)]), w("通り雨", -0.1, 0.4, &[M(Rain), A(Fall)]), w("五月雨", -0.2, 0.3, &[M(Rain)]),
    w("時雨", -0.2, 0.3, &[M(Rain)]), w("土砂降り", -0.4, 0.7, &[M(Rain), A(Fall)]), w("水溜り", -0.1, 0.2, &[M(Rain)]),
    w("水たまり", -0.1, 0.2, &[M(Rain)]), w("雨音", -0.1, 0.3, &[M(Rain), E(Calm)]), w("雨粒", -0.1, 0.3, &[M(Rain), A(Fall)]),
    w("傘", 0.0, 0.2, &[M(Rain)]), w("雫", -0.1, 0.2, &[M(Rain), A(Fall)]), w("しずく", -0.1, 0.2, &[M(Rain), A(Fall)]),
    w("嵐", -0.3, 0.85, &[M(Rain), A(Spin)]), w("豪雨", -0.4, 0.8, &[M(Rain)]), w("霧雨", -0.2, 0.2, &[M(Rain)]),
    w("rain", -0.2, 0.3, &[M(Rain)]), w("raindrop", -0.1, 0.3, &[M(Rain), A(Fall)]), w("umbrella", 0.0, 0.2, &[M(Rain)]),
    w("storm", -0.3, 0.85, &[M(Rain)]), w("tempest", -0.3, 0.9, &[M(Rain), A(Spin)]), w("shower", 0.0, 0.4, &[M(Rain)]),

    // ── 情景: 雪・氷 ──
    w("雪", 0.1, 0.2, &[M(Snow)]), w("粉雪", 0.0, 0.2, &[M(Snow), A(Fall)]), w("吹雪", -0.3, 0.8, &[M(Snow), A(Spin)]),
    w("白銀", 0.3, 0.4, &[M(Snow), A(Shine)]), w("冬", 0.0, 0.2, &[M(Snow)]), w("氷", -0.1, 0.2, &[M(Snow)]),
    w("凍", -0.3, 0.25, &[M(Snow)]), w("霜", -0.1, 0.2, &[M(Snow)]), w("結晶", 0.3, 0.3, &[M(Snow), M(Mirror)]),
    w("snow", 0.1, 0.2, &[M(Snow)]), w("snowfall", 0.1, 0.2, &[M(Snow), A(Fall)]), w("winter", 0.0, 0.2, &[M(Snow)]),
    w("ice", -0.1, 0.2, &[M(Snow)]), w("frozen", -0.3, 0.25, &[M(Snow)]), w("frost", -0.1, 0.25, &[M(Snow)]),
    w("blizzard", -0.3, 0.85, &[M(Snow)]),

    // ── 情景: 星・宇宙 ──
    w("星", 0.4, 0.3, &[M(Star)]), w("星空", 0.5, 0.3, &[M(Star), M(Night)]), w("星屑", 0.3, 0.4, &[M(Star), A(Shine)]),
    w("流れ星", 0.5, 0.55, &[M(Star), A(Fall)]), w("流星", 0.5, 0.7, &[M(Star), A(Fall), A(Shine)]),
    w("彗星", 0.4, 0.65, &[M(Star), A(Fly), A(Shine)]), w("星座", 0.4, 0.25, &[M(Star)]), w("惑星", 0.2, 0.4, &[M(Star), A(Spin)]),
    w("銀河", 0.4, 0.45, &[M(Star)]), w("天の川", 0.5, 0.3, &[M(Star)]), w("宇宙", 0.3, 0.5, &[M(Star)]),
    w("軌道", 0.2, 0.5, &[M(Star), A(Spin)]), w("重力", -0.1, 0.6, &[M(Star), A(Fall)]), w("無重力", 0.3, 0.4, &[M(Star), A(Fly)]),
    w("超新星", 0.4, 0.9, &[M(Star), A(Shine), A(Shout)]), w("一等星", 0.6, 0.5, &[M(Star), A(Shine)]),
    w("star", 0.4, 0.3, &[M(Star)]), w("starlight", 0.5, 0.4, &[M(Star), A(Shine)]), w("stardust", 0.4, 0.4, &[M(Star)]),
    w("galaxy", 0.4, 0.45, &[M(Star)]), w("universe", 0.3, 0.5, &[M(Star)]), w("cosmos", 0.3, 0.45, &[M(Star)]),
    w("comet", 0.4, 0.65, &[M(Star), A(Fly)]), w("meteor", 0.4, 0.75, &[M(Star), A(Fall)]), w("nova", 0.5, 0.9, &[M(Star), A(Shine)]),
    w("orbit", 0.2, 0.5, &[M(Star), A(Spin)]), w("gravity", -0.1, 0.6, &[M(Star), A(Fall)]), w("planet", 0.2, 0.4, &[M(Star)]),

    // ── 情景: 月 ──
    w("月", 0.2, 0.2, &[M(Moon)]), w("満月", 0.3, 0.35, &[M(Moon), A(Shine)]), w("三日月", 0.2, 0.25, &[M(Moon)]),
    w("新月", -0.1, 0.25, &[M(Moon), M(Night)]), w("紅月", -0.2, 0.6, &[M(Moon)]), w("月光", 0.3, 0.25, &[M(Moon), A(Shine)]),
    w("月明かり", 0.3, 0.2, &[M(Moon), A(Shine)]), w("月夜", 0.2, 0.2, &[M(Moon), M(Night)]), w("月蝕", -0.3, 0.5, &[M(Moon)]),
    w("moon", 0.2, 0.2, &[M(Moon)]), w("moonlight", 0.3, 0.25, &[M(Moon), A(Shine)]), w("crescent", 0.2, 0.25, &[M(Moon)]),
    w("eclipse", -0.2, 0.65, &[M(Moon), M(Night)]),

    // ── 情景: 太陽・光・朝夕 ──
    w("太陽", 0.6, 0.65, &[M(Sun)]), w("光", 0.6, 0.55, &[M(Sun), A(Shine)]), w("ヒカリ", 0.6, 0.6, &[M(Sun), A(Shine)]),
    w("ひかり", 0.6, 0.5, &[M(Sun), A(Shine)]), w("夏", 0.5, 0.7, &[M(Sun)]), w("朝", 0.4, 0.4, &[M(Sun)]),
    w("朝日", 0.6, 0.5, &[M(Sun), A(Rise), E(Hope)]), w("夜明け", 0.5, 0.55, &[M(Sun), A(Rise), E(Hope)]),
    w("暁", 0.4, 0.6, &[M(Sun), A(Rise), E(Hope)]), w("黎明", 0.4, 0.55, &[M(Sun), A(Rise), E(Hope)]),
    w("東雲", 0.3, 0.4, &[M(Sun), A(Rise)]), w("夕焼け", 0.2, 0.35, &[M(Sun)]), w("夕日", 0.1, 0.35, &[M(Sun)]),
    w("夕暮れ", 0.0, 0.25, &[M(Sun)]), w("黄昏", -0.1, 0.3, &[M(Sun)]), w("薄明", 0.1, 0.3, &[M(Sun)]),
    w("残照", 0.0, 0.3, &[M(Sun), A(Fade)]), w("陽炎", 0.1, 0.4, &[M(Sun), A(Sway)]), w("木漏れ日", 0.5, 0.2, &[M(Sun), E(Calm)]),
    w("日差し", 0.6, 0.4, &[M(Sun), A(Shine)]), w("陽光", 0.6, 0.45, &[M(Sun), A(Shine)]), w("後光", 0.5, 0.6, &[M(Sun), A(Shine)]),
    w("sun", 0.6, 0.65, &[M(Sun)]), w("sunlight", 0.6, 0.5, &[M(Sun), A(Shine)]), w("sunshine", 0.7, 0.55, &[M(Sun), A(Shine)]),
    w("sunrise", 0.6, 0.5, &[M(Sun), A(Rise), E(Hope)]), w("dawn", 0.5, 0.5, &[M(Sun), A(Rise), E(Hope)]),
    w("daybreak", 0.5, 0.55, &[M(Sun), A(Rise), E(Hope)]), w("light", 0.5, 0.5, &[M(Sun), A(Shine)]),
    w("summer", 0.5, 0.7, &[M(Sun)]), w("morning", 0.4, 0.4, &[M(Sun)]), w("sunset", 0.1, 0.35, &[M(Sun)]),
    w("twilight", 0.0, 0.35, &[M(Sun), M(Night)]), w("dusk", -0.1, 0.3, &[M(Sun), M(Night)]), w("ray", 0.5, 0.6, &[M(Sun), A(Shine)]),
    w("halo", 0.5, 0.5, &[M(Sun), A(Shine)]),

    // ── 情景: 海・水・波 ──
    w("海", 0.3, 0.4, &[M(Sea)]), w("深海", -0.3, 0.3, &[M(Sea), A(Fall)]), w("波", 0.1, 0.5, &[M(Sea), A(Sway)]),
    w("波紋", 0.1, 0.35, &[M(Sea), A(Bloom)]), w("水", 0.1, 0.3, &[M(Sea)]), w("水面", 0.2, 0.25, &[M(Sea), M(Mirror)]),
    w("川", 0.2, 0.3, &[M(Sea)]), w("湖", 0.2, 0.2, &[M(Sea), E(Calm)]), w("渦", -0.1, 0.7, &[M(Sea), A(Spin)]),
    w("泡", 0.1, 0.3, &[M(Sea), A(Rise), A(Fade)]), w("飛沫", 0.3, 0.7, &[M(Sea)]), w("水平線", 0.4, 0.35, &[M(Sea), E(Hope)]),
    w("地平線", 0.4, 0.4, &[M(World), E(Hope)]), w("鯨", 0.2, 0.3, &[M(Sea)]), w("溺れ", -0.6, 0.6, &[M(Sea), A(Fall), E(Fear)]),
    w("sea", 0.3, 0.4, &[M(Sea)]), w("ocean", 0.3, 0.45, &[M(Sea)]), w("wave", 0.1, 0.5, &[M(Sea), A(Sway)]),
    w("tide", 0.1, 0.45, &[M(Sea), A(Sway)]), w("water", 0.1, 0.3, &[M(Sea)]), w("river", 0.2, 0.3, &[M(Sea)]),
    w("ripple", 0.2, 0.35, &[M(Sea)]), w("drown", -0.6, 0.6, &[M(Sea), A(Fall), E(Fear)]),

    // ── 情景: 炎・火・灰 ──
    w("炎", 0.1, 0.9, &[M(Fire)]), w("焔", 0.1, 0.92, &[M(Fire)]), w("火", 0.0, 0.8, &[M(Fire)]),
    w("業火", -0.3, 0.95, &[M(Fire), E(Anger)]), w("紅蓮", 0.1, 0.92, &[M(Fire), M(Flower)]),
    w("火花", 0.3, 0.85, &[M(Fire), A(Shine)]), w("花火", 0.6, 0.8, &[M(Fire), A(Shout), A(Bloom)]),
    w("打上花火", 0.6, 0.85, &[M(Fire), A(Rise), A(Bloom)]), w("燃", 0.1, 0.9, &[M(Fire), A(Rise)]),
    w("焦が", 0.0, 0.75, &[M(Fire)]), w("灰", -0.5, 0.3, &[M(Fire), A(Fade)]), w("煙", -0.2, 0.4, &[M(Fire), A(Rise)]),
    w("灯", 0.4, 0.35, &[M(Fire), A(Shine), E(Hope)]), w("灯火", 0.4, 0.4, &[M(Fire), E(Hope)]),
    w("松明", 0.3, 0.7, &[M(Fire), E(Hope)]), w("灼熱", 0.1, 0.95, &[M(Fire)]), w("情熱", 0.6, 0.85, &[M(Fire), E(Love)]),
    w("fire", 0.0, 0.9, &[M(Fire)]), w("flame", 0.0, 0.9, &[M(Fire)]), w("blaze", 0.1, 0.95, &[M(Fire), A(Rise)]),
    w("ignite", 0.3, 0.9, &[M(Fire), A(Shine)]), w("burn", -0.1, 0.9, &[M(Fire), A(Rise)]), w("ember", 0.1, 0.5, &[M(Fire)]),
    w("ash", -0.5, 0.3, &[M(Fire), A(Fade)]), w("ashes", -0.5, 0.3, &[M(Fire), A(Fade)]), w("firework", 0.6, 0.8, &[M(Fire), A(Shout)]),
    w("inferno", -0.3, 0.95, &[M(Fire), E(Anger)]), w("spark", 0.4, 0.8, &[M(Fire), A(Shine)]),

    // ── 情景: 花・植物 ──
    w("花", 0.6, 0.3, &[M(Flower)]), w("花びら", 0.5, 0.35, &[M(Flower), A(Fall)]), w("花束", 0.7, 0.4, &[M(Flower), E(Love)]),
    w("桜", 0.5, 0.35, &[M(Flower)]), w("桜吹雪", 0.5, 0.6, &[M(Flower), A(Dance)]), w("薔薇", 0.4, 0.5, &[M(Flower)]),
    w("バラ", 0.4, 0.5, &[M(Flower)]), w("彼岸花", -0.2, 0.45, &[M(Flower)]), w("紫陽花", 0.2, 0.25, &[M(Flower), M(Rain)]),
    w("向日葵", 0.8, 0.6, &[M(Flower), M(Sun)]), w("ひまわり", 0.8, 0.6, &[M(Flower), M(Sun)]),
    w("蓮", 0.3, 0.25, &[M(Flower)]), w("椿", 0.3, 0.3, &[M(Flower)]), w("蕾", 0.4, 0.3, &[M(Flower), E(Hope)]),
    w("つぼみ", 0.4, 0.3, &[M(Flower), E(Hope)]), w("春", 0.6, 0.4, &[M(Flower)]), w("枯れ", -0.5, 0.2, &[M(Flower), A(Fade)]),
    w("蝶", 0.4, 0.45, &[M(Flower), A(Fly)]), w("蝶々", 0.4, 0.45, &[M(Flower), A(Fly)]),
    w("flower", 0.6, 0.3, &[M(Flower)]), w("blossom", 0.6, 0.4, &[M(Flower), A(Bloom)]), w("petal", 0.5, 0.3, &[M(Flower), A(Fall)]),
    w("rose", 0.5, 0.45, &[M(Flower)]), w("sakura", 0.5, 0.35, &[M(Flower)]), w("lotus", 0.3, 0.3, &[M(Flower)]),
    w("spring", 0.5, 0.4, &[M(Flower)]), w("butterfly", 0.4, 0.45, &[M(Flower), A(Fly)]),

    // ── 情景: 風・空・翼 ──
    w("風", 0.2, 0.5, &[M(Wind)]), w("疾風", 0.3, 0.85, &[M(Wind), A(Run)]), w("追い風", 0.6, 0.65, &[M(Wind), E(Hope)]),
    w("向かい風", 0.0, 0.75, &[M(Wind)]), w("春風", 0.6, 0.35, &[M(Wind), M(Flower)]), w("夜風", 0.0, 0.3, &[M(Wind), M(Night)]),
    w("空", 0.4, 0.4, &[M(Wind)]), w("青空", 0.7, 0.5, &[M(Wind), E(Hope)]), w("蒼穹", 0.5, 0.6, &[M(Wind)]),
    w("大空", 0.6, 0.55, &[M(Wind), A(Fly)]), w("天空", 0.5, 0.6, &[M(Wind)]), w("翼", 0.5, 0.65, &[M(Wind), A(Fly)]),
    w("羽根", 0.4, 0.45, &[M(Wind), A(Fly)]), w("羽ばた", 0.6, 0.7, &[M(Wind), A(Fly)]), w("鳥", 0.4, 0.5, &[M(Wind), A(Fly)]),
    w("青い鳥", 0.6, 0.55, &[M(Wind), A(Fly), E(Hope)]), w("雲", 0.1, 0.25, &[M(Wind)]), w("入道雲", 0.5, 0.6, &[M(Wind), M(Sun)]),
    w("霧", -0.2, 0.25, &[M(Wind), A(Fade)]), w("霞", 0.0, 0.2, &[M(Wind)]), w("風吹", 0.2, 0.6, &[M(Wind)]),
    w("wind", 0.2, 0.5, &[M(Wind)]), w("breeze", 0.4, 0.3, &[M(Wind), E(Calm)]), w("gale", 0.1, 0.8, &[M(Wind)]),
    w("sky", 0.4, 0.4, &[M(Wind)]), w("heaven", 0.5, 0.5, &[M(Wind), E(Hope)]), w("wing", 0.5, 0.65, &[M(Wind), A(Fly)]),
    w("feather", 0.4, 0.35, &[M(Wind), A(Fly)]), w("bird", 0.4, 0.5, &[M(Wind), A(Fly)]), w("cloud", 0.1, 0.2, &[M(Wind)]),
    w("mist", -0.1, 0.2, &[M(Wind)]), w("fog", -0.2, 0.2, &[M(Wind)]),

    // ── 情景: 心・鼓動・魂 ──
    w("心", 0.3, 0.4, &[M(Heart)]), w("ココロ", 0.3, 0.45, &[M(Heart)]), w("こころ", 0.3, 0.35, &[M(Heart)]),
    w("鼓動", 0.3, 0.75, &[M(Heart)]), w("脈打", 0.2, 0.75, &[M(Heart)]), w("胸", 0.2, 0.5, &[M(Heart)]),
    w("魂", 0.3, 0.8, &[M(Heart)]), w("命", 0.3, 0.75, &[M(Heart)]), w("生命", 0.4, 0.65, &[M(Heart)]),
    w("息吹", 0.4, 0.45, &[M(Heart), E(Hope)]), w("呼吸", 0.1, 0.4, &[M(Heart)]), w("想い", 0.5, 0.5, &[M(Heart), E(Love)]),
    w("思い", 0.3, 0.4, &[M(Heart)]), w("気持ち", 0.3, 0.4, &[M(Heart)]), w("絆", 0.7, 0.6, &[M(Heart), A(Connect), E(Love)]),
    w("キズナ", 0.7, 0.65, &[M(Heart), A(Connect), E(Love)]), w("本音", 0.1, 0.5, &[M(Heart)]),
    w("heart", 0.5, 0.5, &[M(Heart)]), w("heartbeat", 0.3, 0.75, &[M(Heart)]), w("soul", 0.3, 0.7, &[M(Heart)]),
    w("pulse", 0.2, 0.75, &[M(Heart), M(Cyber)]), w("breath", 0.1, 0.4, &[M(Heart)]), w("bond", 0.6, 0.5, &[M(Heart), A(Connect)]),

    // ── 情景: 涙 ──
    w("涙", -0.6, 0.45, &[M(Tears), E(Sadness)]), w("ナミダ", -0.6, 0.5, &[M(Tears), E(Sadness)]),
    w("なみだ", -0.6, 0.4, &[M(Tears), E(Sadness)]), w("泣", -0.6, 0.5, &[M(Tears), E(Sadness)]),
    w("嗚咽", -0.8, 0.6, &[M(Tears), E(Sadness)]), w("零れ", -0.3, 0.35, &[M(Tears), A(Fall)]),
    w("こぼれ", -0.3, 0.35, &[M(Tears), A(Fall)]), w("濡れ", -0.3, 0.3, &[M(Tears)]),
    w("tear", -0.6, 0.45, &[M(Tears), E(Sadness)]), w("teardrop", -0.6, 0.4, &[M(Tears), E(Sadness), A(Fall)]),
    w("cry", -0.6, 0.5, &[M(Tears), E(Sadness)]), w("weep", -0.7, 0.4, &[M(Tears), E(Sadness)]),

    // ── 情景: 夜・闇・影 ──
    w("夜", -0.1, 0.35, &[M(Night)]), w("夜空", 0.2, 0.3, &[M(Night), M(Star)]), w("真夜中", -0.1, 0.35, &[M(Night)]),
    w("深夜", -0.1, 0.35, &[M(Night)]), w("今夜", 0.1, 0.45, &[M(Night)]), w("闇", -0.5, 0.5, &[M(Night), E(Fear)]),
    w("ヤミ", -0.5, 0.55, &[M(Night), E(Fear)]), w("暗闇", -0.6, 0.5, &[M(Night), E(Fear)]),
    w("漆黒", -0.4, 0.6, &[M(Night)]), w("深淵", -0.5, 0.55, &[M(Night), E(Fear)]), w("影", -0.3, 0.35, &[M(Night)]),
    w("シルエット", -0.1, 0.45, &[M(Night)]), w("黒", -0.2, 0.45, &[M(Night)]), w("悪夢", -0.7, 0.7, &[M(Night), M(Dream), E(Fear)]),
    w("幽霊", -0.3, 0.5, &[M(Night), A(Fade)]), w("亡霊", -0.4, 0.55, &[M(Night), A(Fade)]), w("鬼", -0.4, 0.85, &[M(Night), E(Anger)]),
    w("悪魔", -0.4, 0.8, &[M(Night), E(Anger)]), w("怪物", -0.3, 0.85, &[M(Night), E(Anger)]),
    w("night", -0.1, 0.35, &[M(Night)]), w("midnight", -0.1, 0.4, &[M(Night)]), w("dark", -0.5, 0.45, &[M(Night)]),
    w("darkness", -0.5, 0.5, &[M(Night), E(Fear)]), w("shadow", -0.3, 0.35, &[M(Night)]), w("silhouette", -0.1, 0.45, &[M(Night)]),
    w("abyss", -0.6, 0.6, &[M(Night), E(Fear)]), w("void", -0.5, 0.5, &[M(Night)]), w("phantom", -0.2, 0.6, &[M(Night), A(Fade)]),
    w("ghost", -0.3, 0.45, &[M(Night), A(Fade)]), w("demon", -0.4, 0.85, &[M(Night), E(Anger)]), w("monster", -0.3, 0.85, &[M(Night), E(Anger)]),
    w("nightmare", -0.7, 0.75, &[M(Night), E(Fear)]),

    // ── 情景: 街・都市・ネオン ──
    w("街", 0.1, 0.5, &[M(City)]), w("街角", 0.0, 0.4, &[M(City)]), w("街灯", 0.1, 0.35, &[M(City), A(Shine)]),
    w("都会", 0.1, 0.55, &[M(City)]), w("都市", 0.1, 0.6, &[M(City)]), w("摩天楼", 0.1, 0.65, &[M(City)]),
    w("ネオン", 0.3, 0.75, &[M(City), M(Cyber), A(Shine)]), w("ビル", 0.0, 0.5, &[M(City)]),
    w("路地", -0.1, 0.45, &[M(City)]), w("雑踏", -0.1, 0.6, &[M(City)]), w("人混み", -0.2, 0.5, &[M(City)]),
    w("交差点", 0.0, 0.5, &[M(City)]), w("信号", 0.0, 0.55, &[M(City), M(Cyber)]), w("駅", 0.0, 0.4, &[M(City)]),
    w("終電", -0.2, 0.45, &[M(City), M(Night)]), w("電車", 0.0, 0.5, &[M(City), A(Run)]), w("列車", 0.1, 0.55, &[M(City), A(Run)]),
    w("線路", 0.1, 0.45, &[M(City)]), w("窓", 0.0, 0.3, &[M(City)]), w("屋上", 0.2, 0.45, &[M(City), M(Wind)]),
    w("アスファルト", -0.1, 0.5, &[M(City)]), w("コンクリート", -0.1, 0.5, &[M(City)]), w("ヘッドライト", 0.1, 0.65, &[M(City), A(Shine)]),
    w("東京", 0.1, 0.6, &[M(City)]), w("渋谷", 0.1, 0.65, &[M(City)]), w("新宿", 0.0, 0.65, &[M(City)]),
    w("city", 0.1, 0.55, &[M(City)]), w("metropolis", 0.1, 0.65, &[M(City), M(Cyber)]), w("street", 0.1, 0.5, &[M(City)]),
    w("neon", 0.3, 0.8, &[M(City), M(Cyber), A(Shine)]), w("skyline", 0.2, 0.55, &[M(City)]), w("tower", 0.1, 0.55, &[M(City)]),
    w("train", 0.0, 0.5, &[M(City), A(Run)]), w("subway", -0.1, 0.55, &[M(City)]), w("window", 0.0, 0.3, &[M(City)]),
    w("tokyo", 0.2, 0.65, &[M(City)]), w("highway", 0.2, 0.7, &[M(City), A(Run)]),

    // ── 情景: 夢・幻想・魔法 ──
    w("夢", 0.5, 0.45, &[M(Dream)]), w("ユメ", 0.5, 0.5, &[M(Dream)]), w("白昼夢", 0.1, 0.4, &[M(Dream)]),
    w("幻", 0.0, 0.35, &[M(Dream), A(Fade)]), w("幻想", 0.2, 0.45, &[M(Dream)]), w("妄想", 0.0, 0.55, &[M(Dream)]),
    w("魔法", 0.6, 0.55, &[M(Dream), A(Shine)]), w("呪文", 0.1, 0.55, &[M(Dream)]), w("虹", 0.7, 0.55, &[M(Dream), E(Hope)]),
    w("天使", 0.6, 0.5, &[M(Dream), M(Wind), A(Fly)]), w("妖精", 0.5, 0.4, &[M(Dream), A(Fly)]),
    w("楽園", 0.6, 0.5, &[M(Dream), E(Hope)]), w("理想", 0.4, 0.5, &[M(Dream), E(Hope)]), w("ファンタジー", 0.5, 0.55, &[M(Dream)]),
    w("dream", 0.5, 0.45, &[M(Dream)]), w("illusion", 0.0, 0.45, &[M(Dream), A(Fade)]), w("magic", 0.6, 0.55, &[M(Dream)]),
    w("fantasy", 0.5, 0.55, &[M(Dream)]), w("rainbow", 0.7, 0.55, &[M(Dream)]), w("angel", 0.6, 0.5, &[M(Dream), A(Fly)]),
    w("paradise", 0.6, 0.55, &[M(Dream), E(Joy)]), w("utopia", 0.5, 0.5, &[M(Dream), E(Hope)]),

    // ── 情景: 刃・雷・バトル (Blade — アニソン頻出!) ──
    w("刃", 0.0, 0.9, &[M(Blade)]), w("剣", 0.1, 0.85, &[M(Blade)]), w("刀", 0.0, 0.85, &[M(Blade)]),
    w("斬", -0.1, 0.95, &[M(Blade), A(Shine)]), w("切り裂", -0.1, 0.95, &[M(Blade), A(Shine)]),
    w("引き裂", -0.3, 0.95, &[M(Blade), A(Break)]), w("貫", 0.2, 0.9, &[M(Blade), A(Run)]),
    w("撃ち抜", 0.2, 0.95, &[M(Blade), A(Shine)]), w("引き金", 0.0, 0.85, &[M(Blade)]), w("トリガー", 0.1, 0.9, &[M(Blade)]),
    w("弾丸", 0.0, 0.9, &[M(Blade), A(Run)]), w("銃", -0.2, 0.85, &[M(Blade)]), w("槍", 0.0, 0.85, &[M(Blade)]),
    w("盾", 0.2, 0.6, &[M(Blade)]), w("牙", -0.2, 0.9, &[M(Blade), E(Anger)]), w("鎖", -0.4, 0.7, &[M(Blade), E(Fear)]),
    w("鉄鎖", -0.4, 0.75, &[M(Blade)]), w("雷", 0.0, 0.92, &[M(Blade), A(Shine)]), w("稲妻", 0.1, 0.95, &[M(Blade), A(Shine)]),
    w("雷鳴", -0.1, 0.92, &[M(Blade), A(Shout)]), w("電撃", 0.2, 0.95, &[M(Blade), M(Cyber), A(Shine)]),
    w("閃光", 0.4, 0.95, &[M(Blade), A(Shine)]), w("一閃", 0.2, 0.95, &[M(Blade), A(Shine)]),
    w("衝撃", 0.0, 0.92, &[M(Blade), A(Shout)]), w("レールガン", 0.3, 0.95, &[M(Blade), M(Cyber), A(Shine)]),
    w("blade", 0.0, 0.9, &[M(Blade)]), w("sword", 0.1, 0.85, &[M(Blade)]), w("katana", 0.1, 0.9, &[M(Blade)]),
    w("slash", -0.1, 0.95, &[M(Blade), A(Shine)]), w("pierce", 0.2, 0.9, &[M(Blade)]), w("strike", 0.0, 0.9, &[M(Blade)]),
    w("trigger", 0.1, 0.9, &[M(Blade)]), w("bullet", 0.0, 0.9, &[M(Blade), A(Run)]), w("thunder", 0.0, 0.92, &[M(Blade), A(Shout)]),
    w("lightning", 0.2, 0.95, &[M(Blade), A(Shine)]), w("bolt", 0.1, 0.9, &[M(Blade), A(Shine)]), w("flash", 0.4, 0.85, &[M(Blade), A(Shine)]),
    w("chain", -0.4, 0.7, &[M(Blade)]), w("chains", -0.4, 0.7, &[M(Blade)]), w("fang", -0.2, 0.9, &[M(Blade)]),
    w("railgun", 0.3, 0.95, &[M(Blade), M(Cyber), A(Shine)]),

    // ── 情景: 電脳・サイバー (Cyber — サイバーパンク＆ボカロ頻出!) ──
    w("電脳", 0.2, 0.8, &[M(Cyber)]), w("電子", 0.2, 0.75, &[M(Cyber)]), w("回路", 0.1, 0.7, &[M(Cyber)]),
    w("配線", 0.0, 0.6, &[M(Cyber)]), w("ノイズ", -0.2, 0.8, &[M(Cyber), A(Sway)]), w("グリッチ", -0.1, 0.85, &[M(Cyber), A(Sway)]),
    w("バグ", -0.3, 0.75, &[M(Cyber), A(Sway)]), w("エラー", -0.4, 0.75, &[M(Cyber), A(Shout)]),
    w("データ", 0.1, 0.65, &[M(Cyber)]), w("システム", 0.0, 0.65, &[M(Cyber)]), w("プログラム", 0.0, 0.6, &[M(Cyber)]),
    w("コード", 0.1, 0.6, &[M(Cyber)]), w("サイバー", 0.3, 0.85, &[M(Cyber)]), w("デジタル", 0.2, 0.75, &[M(Cyber)]),
    w("バーチャル", 0.2, 0.7, &[M(Cyber), M(Dream)]), w("仮想", 0.1, 0.65, &[M(Cyber), M(Dream)]),
    w("機械", -0.1, 0.65, &[M(Cyber)]), w("ロボット", 0.0, 0.65, &[M(Cyber)]), w("アンドロイド", 0.0, 0.65, &[M(Cyber)]),
    w("レーザー", 0.3, 0.9, &[M(Cyber), A(Shine)]), w("ホログラム", 0.3, 0.65, &[M(Cyber), M(Dream)]),
    w("画面", 0.0, 0.45, &[M(Cyber)]), w("モニター", 0.0, 0.5, &[M(Cyber)]), w("ディスプレイ", 0.0, 0.5, &[M(Cyber)]),
    w("電波", 0.1, 0.7, &[M(Cyber)]), w("周波数", 0.1, 0.65, &[M(Cyber)]), w("パルス", 0.2, 0.8, &[M(Cyber)]),
    w("ネットワーク", 0.1, 0.65, &[M(Cyber), A(Connect)]), w("サイレン", -0.3, 0.85, &[M(Cyber), M(City), A(Shout)]),
    w("感電", 0.2, 0.9, &[M(Cyber), M(Blade), A(Shine)]), w("電流", 0.2, 0.85, &[M(Cyber)]),
    w("オーバーロード", 0.0, 0.95, &[M(Cyber), A(Break)]), w("オーバードライブ", 0.3, 0.95, &[M(Cyber), A(Run)]),
    w("cyber", 0.3, 0.85, &[M(Cyber)]), w("cyberpunk", 0.2, 0.9, &[M(Cyber), M(City)]), w("digital", 0.2, 0.75, &[M(Cyber)]),
    w("virtual", 0.2, 0.7, &[M(Cyber)]), w("glitch", -0.1, 0.85, &[M(Cyber), A(Break)]), w("noise", -0.2, 0.8, &[M(Cyber)]),
    w("static", -0.2, 0.7, &[M(Cyber)]), w("signal", 0.2, 0.7, &[M(Cyber)]), w("circuit", 0.1, 0.7, &[M(Cyber)]),
    w("system", 0.0, 0.65, &[M(Cyber)]), w("matrix", 0.2, 0.75, &[M(Cyber)]), w("chrome", 0.2, 0.7, &[M(Cyber), M(Mirror)]),
    w("machine", -0.1, 0.65, &[M(Cyber)]), w("android", 0.0, 0.65, &[M(Cyber)]), w("robot", 0.0, 0.65, &[M(Cyber)]),
    w("laser", 0.3, 0.9, &[M(Cyber), A(Shine)]), w("hologram", 0.3, 0.65, &[M(Cyber)]), w("wire", 0.1, 0.6, &[M(Cyber), A(Connect)]),
    w("binary", 0.1, 0.6, &[M(Cyber)]), w("pixel", 0.2, 0.6, &[M(Cyber)]), w("error", -0.4, 0.75, &[M(Cyber), A(Break)]),
    w("hack", 0.1, 0.8, &[M(Cyber)]), w("overload", 0.0, 0.95, &[M(Cyber), A(Break)]), w("overdrive", 0.3, 0.95, &[M(Cyber), A(Run)]),
    w("siren", -0.3, 0.85, &[M(Cyber), A(Shout)]), w("electric", 0.3, 0.85, &[M(Cyber), A(Shine)]), w("voltage", 0.2, 0.9, &[M(Cyber)]),
    w("velocity", 0.3, 0.85, &[M(Cyber), A(Run)]), w("hyper", 0.4, 0.9, &[M(Cyber)]),

    // ── 情景: 世界・運命・時計・扉 (World — アニソン最重要ワード群!) ──
    w("世界", 0.2, 0.65, &[M(World)]), w("セカイ", 0.2, 0.7, &[M(World)]), w("運命", 0.1, 0.75, &[M(World)]),
    w("宿命", -0.1, 0.75, &[M(World)]), w("神話", 0.4, 0.7, &[M(World)]), w("伝説", 0.5, 0.75, &[M(World)]),
    w("扉", 0.3, 0.55, &[M(World), A(Bloom)]), w("鍵", 0.3, 0.5, &[M(World)]), w("境界", 0.0, 0.6, &[M(World)]),
    w("境界線", 0.0, 0.65, &[M(World)]), w("狭間", -0.1, 0.5, &[M(World)]), w("迷宮", -0.2, 0.6, &[M(World)]),
    w("ラビリンス", -0.2, 0.65, &[M(World)]), w("螺旋", 0.1, 0.65, &[M(World), A(Spin)]), w("時計", 0.0, 0.45, &[M(World), A(Spin)]),
    w("秒針", 0.0, 0.55, &[M(World), A(Spin)]), w("歯車", -0.1, 0.6, &[M(World), A(Spin)]), w("砂時計", -0.1, 0.35, &[M(World), A(Fall)]),
    w("時間", 0.0, 0.45, &[M(World)]), w("時代", 0.1, 0.55, &[M(World)]), w("刹那", 0.1, 0.7, &[M(World)]),
    w("無限", 0.5, 0.7, &[M(World), E(Hope)]), w("終末", -0.6, 0.8, &[M(World), E(Fear)]), w("記憶", 0.0, 0.4, &[M(World)]),
    w("物語", 0.4, 0.5, &[M(World)]), w("ストーリー", 0.4, 0.55, &[M(World)]), w("序章", 0.4, 0.55, &[M(World), E(Hope)]),
    w("彼方", 0.3, 0.5, &[M(World), E(Hope)]), w("果て", 0.0, 0.6, &[M(World)]), w("道標", 0.5, 0.5, &[M(World), E(Hope)]),
    w("羅針盤", 0.4, 0.55, &[M(World), A(Spin)]), w("歴史", 0.1, 0.45, &[M(World)]), w("創世", 0.4, 0.75, &[M(World), A(Bloom)]),
    w("前前前世", 0.5, 0.75, &[M(World), E(Love)]), w("輪廻", 0.0, 0.6, &[M(World), A(Spin)]), w("ゼロ", 0.0, 0.6, &[M(World)]),
    w("world", 0.2, 0.65, &[M(World)]), w("destiny", 0.2, 0.75, &[M(World)]), w("fate", 0.0, 0.75, &[M(World)]),
    w("myth", 0.3, 0.65, &[M(World)]), w("legend", 0.5, 0.75, &[M(World)]), w("gate", 0.2, 0.6, &[M(World)]),
    w("door", 0.2, 0.5, &[M(World)]), w("key", 0.3, 0.5, &[M(World)]), w("labyrinth", -0.2, 0.65, &[M(World)]),
    w("maze", -0.2, 0.6, &[M(World)]), w("spiral", 0.1, 0.65, &[M(World), A(Spin)]), w("clock", 0.0, 0.5, &[M(World), A(Spin)]),
    w("gear", -0.1, 0.6, &[M(World), A(Spin)]), w("time", 0.0, 0.45, &[M(World)]), w("eternity", 0.4, 0.55, &[M(World), E(Hope)]),
    w("infinity", 0.5, 0.7, &[M(World), E(Hope)]), w("horizon", 0.4, 0.5, &[M(World), E(Hope)]), w("memory", 0.0, 0.4, &[M(World)]),
    w("memories", 0.0, 0.4, &[M(World)]), w("story", 0.4, 0.5, &[M(World)]), w("endless", 0.2, 0.65, &[M(World)]),
    w("zero", 0.0, 0.6, &[M(World)]),

    // ── 情景: 鏡・硝子・仮面・瞳 (Mirror) ──
    w("鏡", 0.0, 0.45, &[M(Mirror)]), w("合わせ鏡", -0.1, 0.55, &[M(Mirror)]), w("万華鏡", 0.5, 0.65, &[M(Mirror), A(Spin), A(Shine)]),
    w("硝子", 0.0, 0.5, &[M(Mirror)]), w("ガラス", 0.0, 0.5, &[M(Mirror)]), w("水晶", 0.4, 0.45, &[M(Mirror), A(Shine)]),
    w("クリスタル", 0.4, 0.55, &[M(Mirror), A(Shine)]), w("プリズム", 0.5, 0.6, &[M(Mirror), A(Shine)]),
    w("宝石", 0.6, 0.5, &[M(Mirror), A(Shine)]), w("ダイヤ", 0.6, 0.6, &[M(Mirror), A(Shine)]),
    w("仮面", -0.3, 0.6, &[M(Mirror)]), w("マスク", -0.2, 0.55, &[M(Mirror)]), w("瞳", 0.3, 0.45, &[M(Mirror)]),
    w("視線", 0.1, 0.5, &[M(Mirror)]), w("残像", 0.0, 0.65, &[M(Mirror), A(Fade)]), w("蜃気楼", 0.0, 0.45, &[M(Mirror), M(Dream)]),
    w("反射", 0.2, 0.6, &[M(Mirror), A(Shine)]), w("映", 0.1, 0.4, &[M(Mirror)]),
    w("mirror", 0.0, 0.45, &[M(Mirror)]), w("glass", 0.0, 0.5, &[M(Mirror)]), w("crystal", 0.4, 0.55, &[M(Mirror), A(Shine)]),
    w("prism", 0.5, 0.65, &[M(Mirror), A(Shine)]), w("diamond", 0.6, 0.6, &[M(Mirror), A(Shine)]),
    w("mask", -0.3, 0.6, &[M(Mirror)]), w("reflection", 0.1, 0.45, &[M(Mirror)]), w("eyes", 0.2, 0.45, &[M(Mirror)]),

    // ── 感情: 喜び (Joy) ──
    w("嬉し", 0.8, 0.6, &[E(Joy)]), w("楽し", 0.8, 0.7, &[E(Joy)]), w("笑", 0.7, 0.6, &[E(Joy)]),
    w("笑顔", 0.85, 0.6, &[E(Joy)]), w("微笑", 0.7, 0.35, &[E(Joy), E(Calm)]), w("幸せ", 0.9, 0.55, &[E(Joy)]),
    w("幸福", 0.85, 0.5, &[E(Joy)]), w("歓喜", 0.9, 0.85, &[E(Joy)]), w("奇跡", 0.75, 0.65, &[E(Joy), E(Hope)]),
    w("最高", 0.85, 0.8, &[E(Joy)]), w("無敵", 0.8, 0.9, &[E(Joy), E(Hope)]), w("勝利", 0.8, 0.85, &[E(Joy)]),
    w("祝福", 0.85, 0.6, &[E(Joy), E(Love)]), w("祝祭", 0.8, 0.8, &[E(Joy), A(Dance)]), w("パレード", 0.7, 0.75, &[E(Joy), A(Dance)]),
    w("鮮やか", 0.7, 0.6, &[E(Joy), A(Shine)]), w("眩し", 0.7, 0.65, &[E(Joy), A(Shine)]),
    w("happy", 0.8, 0.6, &[E(Joy)]), w("smile", 0.75, 0.55, &[E(Joy)]), w("laugh", 0.7, 0.65, &[E(Joy)]),
    w("joy", 0.9, 0.7, &[E(Joy)]), w("fun", 0.8, 0.7, &[E(Joy)]), w("miracle", 0.75, 0.65, &[E(Joy), E(Hope)]),
    w("victory", 0.8, 0.85, &[E(Joy)]), w("glory", 0.75, 0.8, &[E(Joy), A(Shine)]), w("bliss", 0.85, 0.5, &[E(Joy)]),

    // ── 感情: 愛 (Love) ──
    w("愛", 0.8, 0.55, &[M(Heart), E(Love)]), w("好き", 0.8, 0.55, &[E(Love)]), w("大好き", 0.9, 0.7, &[E(Love), E(Joy)]),
    w("恋", 0.65, 0.6, &[M(Heart), E(Love)]), w("初恋", 0.6, 0.5, &[M(Heart), E(Love)]), w("大切", 0.75, 0.45, &[E(Love)]),
    w("守", 0.5, 0.7, &[E(Love), E(Hope)]), w("誓", 0.5, 0.7, &[E(Love), E(Hope)]), w("約束", 0.6, 0.5, &[E(Love), A(Connect)]),
    w("ありがとう", 0.8, 0.45, &[E(Love)]), w("抱きしめ", 0.7, 0.55, &[E(Love), A(Connect)]), w("会いたい", 0.25, 0.55, &[E(Love)]),
    w("逢いたい", 0.25, 0.55, &[E(Love)]), w("そばに", 0.6, 0.4, &[E(Love), A(Connect)]), w("隣で", 0.6, 0.4, &[E(Love), A(Connect)]),
    w("愛し", 0.85, 0.6, &[M(Heart), E(Love)]), w("温もり", 0.7, 0.35, &[E(Love), E(Calm)]), w("ぬくもり", 0.7, 0.35, &[E(Love), E(Calm)]),
    w("kiss", 0.8, 0.6, &[E(Love)]), w("love", 0.8, 0.55, &[M(Heart), E(Love)]), w("darling", 0.8, 0.45, &[E(Love)]),
    w("precious", 0.75, 0.45, &[E(Love)]), w("promise", 0.6, 0.55, &[E(Love), A(Connect)]), w("protect", 0.5, 0.7, &[E(Love)]),
    w("devotion", 0.7, 0.6, &[E(Love)]), w("sweet", 0.7, 0.4, &[E(Love)]),

    // ── 感情: 希望・決意・覚醒 (Hope — アニソンOPの魂!) ──
    w("希望", 0.8, 0.65, &[E(Hope)]), w("未来", 0.6, 0.6, &[E(Hope)]), w("ミライ", 0.6, 0.65, &[E(Hope)]),
    w("明日", 0.45, 0.45, &[E(Hope)]), w("あした", 0.45, 0.45, &[E(Hope)]), w("自由", 0.7, 0.7, &[E(Hope), A(Fly)]),
    w("信じ", 0.65, 0.55, &[E(Hope)]), w("願", 0.5, 0.45, &[E(Hope)]), w("祈", 0.4, 0.35, &[E(Hope)]),
    w("永遠", 0.5, 0.45, &[E(Hope)]), w("勇気", 0.7, 0.75, &[E(Hope)]), w("決意", 0.5, 0.75, &[E(Hope)]),
    w("覚悟", 0.3, 0.85, &[E(Hope)]), w("誇り", 0.65, 0.75, &[E(Hope)]), w("強く", 0.55, 0.8, &[E(Hope)]),
    w("強くな", 0.6, 0.8, &[E(Hope), A(Rise)]), w("強さ", 0.55, 0.75, &[E(Hope)]), w("力", 0.4, 0.75, &[E(Hope)]),
    w("覚醒", 0.5, 0.92, &[E(Hope), A(Rise), A(Shine)]), w("目覚め", 0.5, 0.75, &[E(Hope), A(Rise)]),
    w("解放", 0.6, 0.85, &[E(Hope), A(Bloom), A(Fly)]), w("解き放", 0.6, 0.85, &[E(Hope), A(Fly)]),
    w("生きろ", 0.5, 0.9, &[E(Hope), A(Shout)]), w("生き抜", 0.4, 0.85, &[E(Hope)]), w("生きる", 0.4, 0.6, &[E(Hope)]),
    w("始ま", 0.5, 0.6, &[E(Hope), A(Bloom)]), w("進", 0.5, 0.65, &[E(Hope), A(Run)]), w("一歩", 0.5, 0.55, &[E(Hope)]),
    w("答え", 0.3, 0.5, &[E(Hope)]), w("正義", 0.5, 0.8, &[E(Hope)]), w("英雄", 0.6, 0.85, &[E(Hope)]),
    w("ヒーロー", 0.65, 0.85, &[E(Hope)]), w("負けない", 0.6, 0.85, &[E(Hope)]), w("諦めない", 0.65, 0.85, &[E(Hope)]),
    w("hope", 0.75, 0.55, &[E(Hope)]), w("future", 0.55, 0.55, &[E(Hope)]), w("tomorrow", 0.45, 0.45, &[E(Hope)]),
    w("free", 0.65, 0.65, &[E(Hope), A(Fly)]), w("freedom", 0.7, 0.7, &[E(Hope), A(Fly)]), w("believe", 0.65, 0.55, &[E(Hope)]),
    w("wish", 0.5, 0.45, &[E(Hope)]), w("pray", 0.4, 0.35, &[E(Hope)]), w("forever", 0.5, 0.45, &[E(Hope)]),
    w("courage", 0.7, 0.75, &[E(Hope)]), w("brave", 0.65, 0.8, &[E(Hope)]), w("hero", 0.65, 0.85, &[E(Hope)]),
    w("awake", 0.5, 0.8, &[E(Hope), A(Rise)]), w("awaken", 0.5, 0.85, &[E(Hope), A(Rise)]), w("alive", 0.6, 0.75, &[E(Hope)]),
    w("dreamer", 0.6, 0.6, &[M(Dream), E(Hope)]),

    // ── 感情: 悲しみ (Sadness) ──
    w("悲し", -0.8, 0.3, &[E(Sadness)]), w("哀し", -0.8, 0.35, &[E(Sadness)]), w("寂し", -0.7, 0.25, &[E(Sadness)]),
    w("淋し", -0.7, 0.25, &[E(Sadness)]), w("孤独", -0.7, 0.3, &[E(Sadness)]), w("ひとりぼっち", -0.75, 0.25, &[E(Sadness)]),
    w("さよなら", -0.6, 0.3, &[E(Sadness), A(Fade)]), w("サヨナラ", -0.6, 0.35, &[E(Sadness), A(Fade)]),
    w("さよーなら", -0.5, 0.35, &[E(Sadness), A(Fade)]), w("別れ", -0.6, 0.3, &[E(Sadness)]),
    w("後悔", -0.65, 0.35, &[E(Sadness)]), w("切な", -0.5, 0.4, &[E(Sadness)]), w("儚", -0.4, 0.3, &[E(Sadness), A(Fade)]),
    w("脆", -0.45, 0.35, &[E(Sadness)]), w("虚し", -0.65, 0.25, &[E(Sadness)]), w("空虚", -0.65, 0.3, &[E(Sadness)]),
    w("憂鬱", -0.65, 0.25, &[E(Sadness)]), w("失", -0.6, 0.4, &[E(Sadness), A(Fade)]), w("忘れ", -0.4, 0.3, &[E(Sadness), A(Fade)]),
    w("終わ", -0.45, 0.4, &[E(Sadness), A(Fade)]), w("離れ", -0.45, 0.35, &[E(Sadness), A(Fade)]),
    w("届かない", -0.6, 0.45, &[E(Sadness)]), w("戻れない", -0.55, 0.4, &[E(Sadness)]), w("傷跡", -0.6, 0.45, &[E(Sadness)]),
    w("sad", -0.8, 0.3, &[E(Sadness)]), w("sorrow", -0.8, 0.35, &[E(Sadness)]), w("lonely", -0.7, 0.25, &[E(Sadness)]),
    w("alone", -0.5, 0.25, &[E(Sadness)]), w("goodbye", -0.6, 0.3, &[E(Sadness), A(Fade)]), w("farewell", -0.6, 0.35, &[E(Sadness), A(Fade)]),
    w("lost", -0.5, 0.35, &[E(Sadness)]), w("miss", -0.4, 0.35, &[E(Sadness)]), w("regret", -0.65, 0.35, &[E(Sadness)]),
    w("empty", -0.6, 0.25, &[E(Sadness)]), w("fragile", -0.45, 0.3, &[E(Sadness)]), w("scar", -0.55, 0.45, &[E(Sadness)]),

    // ── 感情: 怒り・衝動・反逆 (Anger — バトル・ロック・サイバー系!) ──
    w("怒", -0.6, 0.9, &[E(Anger)]), w("憎", -0.8, 0.85, &[E(Anger)]), w("許さ", -0.6, 0.85, &[E(Anger)]),
    w("叫", -0.1, 0.92, &[E(Anger), A(Shout)]), w("戦", 0.0, 0.92, &[E(Anger)]), w("闘", 0.0, 0.92, &[E(Anger)]),
    w("暴", -0.4, 0.92, &[E(Anger)]), w("暴走", -0.2, 0.95, &[E(Anger), A(Run)]), w("反逆", -0.1, 0.92, &[E(Anger)]),
    w("抗", -0.1, 0.85, &[E(Anger)]), w("足掻", -0.3, 0.85, &[E(Anger)]), w("衝動", 0.1, 0.92, &[E(Anger)]),
    w("狂気", -0.5, 0.95, &[E(Anger)]), w("狂おし", -0.3, 0.88, &[E(Anger)]), w("狂", -0.4, 0.9, &[E(Anger)]),
    w("残酷", -0.7, 0.8, &[E(Anger), E(Fear)]), w("破壊", -0.5, 0.95, &[E(Anger), A(Break)]),
    w("混沌", -0.3, 0.9, &[E(Anger)]), w("カオス", -0.2, 0.9, &[E(Anger)]), w("激し", 0.0, 0.88, &[E(Anger)]),
    w("奪", -0.5, 0.8, &[E(Anger)]), w("ぶっ壊", -0.3, 0.95, &[E(Anger), A(Break)]), w("うっせぇ", -0.5, 0.95, &[E(Anger), A(Shout)]),
    w("angry", -0.6, 0.9, &[E(Anger)]), w("rage", -0.7, 0.95, &[E(Anger)]), w("fury", -0.7, 0.95, &[E(Anger)]),
    w("hate", -0.8, 0.85, &[E(Anger)]), w("scream", -0.1, 0.92, &[E(Anger), A(Shout)]), w("fight", 0.0, 0.9, &[E(Anger)]),
    w("battle", 0.0, 0.92, &[E(Anger)]), w("rebel", 0.0, 0.9, &[E(Anger)]), w("chaos", -0.3, 0.92, &[E(Anger)]),
    w("crazy", 0.0, 0.9, &[E(Anger)]), w("insane", -0.3, 0.92, &[E(Anger)]), w("cruel", -0.7, 0.8, &[E(Anger)]),
    w("destroy", -0.5, 0.95, &[E(Anger), A(Break)]), w("revenge", -0.6, 0.9, &[E(Anger)]),

    // ── 感情: 不安・絶望・痛み (Fear) ──
    w("怖", -0.7, 0.7, &[E(Fear)]), w("恐", -0.7, 0.7, &[E(Fear)]), w("不安", -0.6, 0.65, &[E(Fear)]),
    w("絶望", -0.9, 0.75, &[E(Fear), E(Sadness)]), w("焦燥", -0.5, 0.8, &[E(Fear)]), w("葛藤", -0.5, 0.65, &[E(Fear)]),
    w("震え", -0.5, 0.65, &[E(Fear), A(Sway)]), w("痛", -0.7, 0.65, &[E(Fear)]), w("傷", -0.6, 0.55, &[E(Fear)]),
    w("嘘", -0.5, 0.55, &[E(Fear)]), w("偽り", -0.55, 0.55, &[E(Fear), M(Mirror)]), w("秘密", -0.1, 0.45, &[E(Fear)]),
    w("罪", -0.65, 0.6, &[E(Fear)]), w("罰", -0.65, 0.65, &[E(Fear)]), w("呪い", -0.75, 0.75, &[E(Fear)]),
    w("檻", -0.6, 0.55, &[E(Fear)]), w("鳥籠", -0.5, 0.5, &[E(Fear), M(Wind)]), w("迷", -0.4, 0.45, &[E(Fear)]),
    w("彷徨", -0.4, 0.45, &[E(Fear)]), w("死", -0.8, 0.65, &[E(Fear), A(Fade)]), w("毒", -0.6, 0.7, &[E(Fear)]),
    w("血", -0.6, 0.8, &[E(Fear), E(Anger)]), w("紅", -0.1, 0.7, &[M(Fire)]),
    w("fear", -0.7, 0.7, &[E(Fear)]), w("afraid", -0.7, 0.7, &[E(Fear)]), w("scared", -0.7, 0.7, &[E(Fear)]),
    w("despair", -0.9, 0.75, &[E(Fear), E(Sadness)]), w("anxiety", -0.6, 0.65, &[E(Fear)]), w("pain", -0.7, 0.65, &[E(Fear)]),
    w("hurt", -0.7, 0.65, &[E(Fear)]), w("lie", -0.5, 0.55, &[E(Fear)]), w("fake", -0.45, 0.6, &[E(Fear), M(Mirror)]),
    w("sin", -0.65, 0.6, &[E(Fear)]), w("curse", -0.75, 0.75, &[E(Fear)]), w("cage", -0.6, 0.55, &[E(Fear)]),
    w("trap", -0.55, 0.65, &[E(Fear)]), w("die", -0.8, 0.65, &[E(Fear), A(Fade)]), w("blood", -0.6, 0.8, &[E(Fear)]),
    w("poison", -0.6, 0.7, &[E(Fear)]),

    // ── 感情: 穏やか (Calm) ──
    w("静か", 0.2, 0.1, &[E(Calm)]), w("静寂", 0.1, 0.1, &[E(Calm)]), w("眠", 0.2, 0.1, &[E(Calm), M(Dream)]),
    w("優し", 0.65, 0.2, &[E(Calm)]), w("穏やか", 0.55, 0.1, &[E(Calm)]), w("そっと", 0.3, 0.1, &[E(Calm)]),
    w("安らぎ", 0.65, 0.1, &[E(Calm)]), w("子守唄", 0.4, 0.1, &[E(Calm), M(Night)]), w("微睡", 0.3, 0.1, &[E(Calm), M(Dream)]),
    w("凪", 0.3, 0.1, &[E(Calm), M(Sea)]), w("綺麗", 0.65, 0.3, &[E(Calm)]), w("美し", 0.65, 0.35, &[E(Calm)]),
    w("quiet", 0.2, 0.1, &[E(Calm)]), w("silence", 0.0, 0.1, &[E(Calm)]), w("silent", 0.0, 0.1, &[E(Calm)]),
    w("sleep", 0.2, 0.1, &[E(Calm), M(Dream)]), w("gentle", 0.6, 0.2, &[E(Calm)]), w("calm", 0.45, 0.1, &[E(Calm)]),
    w("peace", 0.65, 0.15, &[E(Calm)]), w("serene", 0.55, 0.1, &[E(Calm)]), w("slowly", 0.2, 0.1, &[E(Calm)]),
    w("softly", 0.35, 0.1, &[E(Calm)]),

    // ── 動き (漢字の語幹で活用をまとめて拾う) ──
    w("昇", 0.5, 0.65, &[A(Rise)]), w("登", 0.4, 0.6, &[A(Rise)]), w("上が", 0.4, 0.6, &[A(Rise)]),
    w("舞い上", 0.6, 0.75, &[A(Rise), A(Fly)]), w("立ち上", 0.5, 0.7, &[A(Rise)]), w("駆け上", 0.6, 0.85, &[A(Rise), A(Run)]),
    w("超え", 0.6, 0.8, &[A(Rise), E(Hope)]), w("越え", 0.6, 0.8, &[A(Rise), E(Hope)]), w("突き抜", 0.6, 0.9, &[A(Rise), A(Run)]),
    w("rise", 0.5, 0.65, &[A(Rise)]), w("ascend", 0.5, 0.65, &[A(Rise)]), w("up", 0.2, 0.5, &[A(Rise)]),
    w("higher", 0.55, 0.7, &[A(Rise)]), w("beyond", 0.5, 0.7, &[A(Rise), E(Hope)]), w("transcend", 0.6, 0.8, &[A(Rise)]),

    w("落", -0.3, 0.5, &[A(Fall)]), w("降", -0.1, 0.45, &[A(Fall)]), w("沈", -0.4, 0.35, &[A(Fall)]),
    w("墜", -0.5, 0.7, &[A(Fall)]), w("転げ", -0.3, 0.6, &[A(Fall)]), w("崩れ落", -0.6, 0.7, &[A(Fall), A(Break)]),
    w("fall", -0.3, 0.5, &[A(Fall)]), w("fell", -0.3, 0.5, &[A(Fall)]), w("sink", -0.4, 0.35, &[A(Fall)]),
    w("drop", -0.2, 0.6, &[A(Fall)]), w("down", -0.2, 0.45, &[A(Fall)]), w("dive", 0.1, 0.8, &[A(Fall)]),

    w("飛", 0.55, 0.75, &[A(Fly)]), w("翔", 0.65, 0.75, &[A(Fly)]), w("飛び出", 0.65, 0.85, &[A(Fly), A(Run)]),
    w("飛び立", 0.65, 0.8, &[A(Fly), E(Hope)]), w("浮", 0.3, 0.35, &[A(Fly)]), w("漂", 0.1, 0.25, &[A(Fly), A(Sway)]),
    w("fly", 0.55, 0.75, &[A(Fly)]), w("flew", 0.55, 0.75, &[A(Fly)]), w("soar", 0.65, 0.75, &[A(Fly)]),
    w("float", 0.3, 0.3, &[A(Fly)]), w("glide", 0.4, 0.45, &[A(Fly)]),

    w("回", 0.2, 0.6, &[A(Spin)]), w("廻", 0.2, 0.65, &[A(Spin)]), w("巡", 0.2, 0.45, &[A(Spin)]),
    w("巻き戻", -0.1, 0.6, &[A(Spin), M(World)]), w("ぐるぐる", 0.0, 0.65, &[A(Spin)]),
    w("spin", 0.2, 0.7, &[A(Spin)]), w("turn", 0.1, 0.5, &[A(Spin)]), w("round", 0.1, 0.45, &[A(Spin)]),
    w("revolve", 0.2, 0.6, &[A(Spin)]), w("loop", 0.1, 0.65, &[A(Spin), M(Cyber)]),

    w("踊", 0.7, 0.9, &[A(Dance), E(Joy)]), w("舞", 0.55, 0.65, &[A(Dance)]), w("跳", 0.55, 0.8, &[A(Dance)]),
    w("弾け", 0.7, 0.85, &[A(Dance), E(Joy)]), w("ステップ", 0.6, 0.75, &[A(Dance)]),
    w("dance", 0.7, 0.9, &[A(Dance), E(Joy)]), w("jump", 0.55, 0.8, &[A(Dance)]), w("leap", 0.55, 0.8, &[A(Dance)]),

    w("走", 0.35, 0.82, &[A(Run)]), w("駆", 0.45, 0.85, &[A(Run)]), w("駆け抜", 0.55, 0.92, &[A(Run)]),
    w("駆け出", 0.55, 0.85, &[A(Run)]), w("加速", 0.4, 0.92, &[A(Run), M(Cyber)]), w("追いかけ", 0.3, 0.8, &[A(Run)]),
    w("歩", 0.25, 0.4, &[A(Run)]), w("探", 0.2, 0.55, &[A(Run)]),
    w("run", 0.35, 0.82, &[A(Run)]), w("ran", 0.35, 0.82, &[A(Run)]), w("rush", 0.2, 0.9, &[A(Run)]),
    w("chase", 0.25, 0.82, &[A(Run)]), w("dash", 0.4, 0.9, &[A(Run)]), w("race", 0.3, 0.88, &[A(Run)]),
    w("accelerate", 0.4, 0.92, &[A(Run), M(Cyber)]), w("speed", 0.3, 0.88, &[A(Run)]),

    w("壊", -0.6, 0.85, &[A(Break)]), w("砕", -0.5, 0.85, &[A(Break)]), w("崩", -0.55, 0.75, &[A(Break)]),
    w("崩壊", -0.65, 0.9, &[A(Break)]), w("割れ", -0.4, 0.75, &[A(Break)]), w("裂", -0.45, 0.85, &[A(Break)]),
    w("弾け飛", 0.2, 0.9, &[A(Break)]), w("ぶち壊", -0.2, 0.95, &[A(Break), E(Anger)]), w("ひび割れ", -0.5, 0.65, &[A(Break), M(Mirror)]),
    w("break", -0.5, 0.85, &[A(Break)]), w("broke", -0.6, 0.75, &[A(Break)]), w("broken", -0.6, 0.65, &[A(Break)]),
    w("shatter", -0.5, 0.88, &[A(Break), M(Mirror)]), w("crash", -0.5, 0.92, &[A(Break)]), w("unravel", -0.3, 0.75, &[A(Break)]),
    w("collapse", -0.6, 0.8, &[A(Break)]), w("crack", -0.4, 0.7, &[A(Break)]),

    w("繋", 0.6, 0.45, &[A(Connect)]), w("結", 0.55, 0.45, &[A(Connect)]), w("つな", 0.6, 0.45, &[A(Connect)]),
    w("紡", 0.55, 0.45, &[A(Connect)]), w("握", 0.45, 0.55, &[A(Connect)]), w("重ね", 0.45, 0.35, &[A(Connect)]),
    w("触れ", 0.45, 0.4, &[A(Connect)]), w("出会", 0.65, 0.55, &[A(Connect), E(Joy)]), w("見つけ", 0.55, 0.55, &[A(Connect), E(Hope)]),
    w("届", 0.55, 0.65, &[A(Connect), E(Hope)]), w("手を取", 0.65, 0.5, &[A(Connect), E(Love)]),
    w("手を伸ば", 0.5, 0.65, &[A(Connect), E(Hope)]), w("手のひら", 0.3, 0.4, &[A(Connect)]), w("両手", 0.35, 0.45, &[A(Connect)]),
    w("シンクロ", 0.4, 0.75, &[A(Connect), M(Cyber)]), w("共鳴", 0.5, 0.75, &[A(Connect), A(Shout)]),
    w("hold", 0.5, 0.45, &[A(Connect)]), w("connect", 0.55, 0.5, &[A(Connect)]), w("link", 0.4, 0.6, &[A(Connect), M(Cyber)]),
    w("sync", 0.4, 0.7, &[A(Connect), M(Cyber)]), w("hand", 0.35, 0.35, &[A(Connect)]), w("touch", 0.45, 0.4, &[A(Connect)]),
    w("reach", 0.45, 0.6, &[A(Connect), E(Hope)]), w("embrace", 0.7, 0.55, &[A(Connect), E(Love)]),

    w("咲", 0.65, 0.45, &[A(Bloom), M(Flower)]), w("開", 0.45, 0.55, &[A(Bloom)]), w("広が", 0.45, 0.55, &[A(Bloom)]),
    w("描", 0.5, 0.5, &[A(Bloom), E(Hope)]), w("彩", 0.6, 0.5, &[A(Bloom)]), w("再生", 0.5, 0.7, &[A(Bloom), E(Hope)]),
    w("bloom", 0.65, 0.45, &[A(Bloom), M(Flower)]), w("open", 0.45, 0.55, &[A(Bloom)]), w("grow", 0.5, 0.45, &[A(Bloom)]),
    w("unfold", 0.45, 0.5, &[A(Bloom)]), w("awaking", 0.5, 0.75, &[A(Bloom), E(Hope)]),

    w("消え", -0.5, 0.35, &[A(Fade)]), w("溶け", -0.1, 0.25, &[A(Fade)]), w("散", -0.2, 0.45, &[A(Fade)]),
    w("霞む", -0.2, 0.25, &[A(Fade)]), w("薄れ", -0.35, 0.25, &[A(Fade)]), w("褪せ", -0.4, 0.25, &[A(Fade)]),
    w("色褪せ", -0.45, 0.25, &[A(Fade), E(Sadness)]), w("燃え尽", -0.2, 0.7, &[A(Fade), M(Fire)]),
    w("fade", -0.45, 0.25, &[A(Fade)]), w("vanish", -0.5, 0.35, &[A(Fade)]), w("melt", -0.1, 0.25, &[A(Fade)]),
    w("disappear", -0.5, 0.35, &[A(Fade)]), w("dissolve", -0.3, 0.35, &[A(Fade)]),

    w("揺", 0.0, 0.45, &[A(Sway)]), w("ゆら", 0.0, 0.35, &[A(Sway)]), w("波打", 0.1, 0.5, &[A(Sway), M(Sea)]),
    w("sway", 0.1, 0.4, &[A(Sway)]), w("shake", -0.1, 0.65, &[A(Sway)]), w("tremble", -0.4, 0.65, &[A(Sway), E(Fear)]),
    w("shiver", -0.4, 0.6, &[A(Sway), E(Fear)]),

    w("輝", 0.75, 0.65, &[A(Shine), M(Sun)]), w("煌", 0.75, 0.65, &[A(Shine)]), w("照ら", 0.65, 0.55, &[A(Shine)]),
    w("瞬", 0.5, 0.5, &[A(Shine), M(Star)]), w("閃", 0.5, 0.85, &[A(Shine), M(Blade)]), w("キラメ", 0.75, 0.65, &[A(Shine), M(Star)]),
    w("きらめ", 0.75, 0.6, &[A(Shine), M(Star)]), w("光る", 0.65, 0.55, &[A(Shine)]),
    w("shine", 0.65, 0.65, &[A(Shine)]), w("glow", 0.6, 0.55, &[A(Shine)]), w("bright", 0.65, 0.6, &[A(Shine)]),
    w("sparkle", 0.75, 0.7, &[A(Shine), M(Star)]), w("shimmer", 0.6, 0.5, &[A(Shine)]), w("radiant", 0.75, 0.7, &[A(Shine)]),
    w("luminous", 0.65, 0.6, &[A(Shine)]),

    w("響", 0.35, 0.75, &[A(Shout)]), w("残響", 0.2, 0.7, &[A(Shout)]), w("轟", 0.1, 0.92, &[A(Shout)]),
    w("鳴", 0.25, 0.65, &[A(Shout)]), w("鳴り響", 0.35, 0.85, &[A(Shout)]), w("声", 0.25, 0.55, &[A(Shout)]),
    w("歌声", 0.6, 0.6, &[A(Shout), E(Joy)]), w("歌", 0.6, 0.55, &[A(Shout)]), w("唄", 0.5, 0.55, &[A(Shout)]),
    w("言葉", 0.2, 0.45, &[A(Shout)]), w("メロディ", 0.6, 0.55, &[A(Shout), E(Joy)]), w("リズム", 0.5, 0.75, &[A(Shout), A(Dance)]),
    w("ビート", 0.4, 0.85, &[A(Shout), A(Dance)]), w("咆哮", -0.1, 0.95, &[A(Shout), E(Anger)]), w("呼ぶ", 0.3, 0.6, &[A(Shout)]),
    w("shout", 0.0, 0.9, &[A(Shout)]), w("roar", 0.0, 0.95, &[A(Shout), E(Anger)]), w("sing", 0.6, 0.65, &[A(Shout), E(Joy)]),
    w("song", 0.55, 0.55, &[A(Shout)]), w("voice", 0.3, 0.55, &[A(Shout)]), w("echo", 0.1, 0.55, &[A(Shout)]),
    w("resonate", 0.4, 0.75, &[A(Shout), A(Connect)]), w("melody", 0.6, 0.55, &[A(Shout)]), w("beat", 0.3, 0.8, &[A(Shout), A(Dance)]),

    // ── 人称 (アニソン・ボカロのカタカナ/ひらがな表記も網羅) ──
    n("私", &[P(Me)]), n("わたし", &[P(Me)]), n("ワタシ", &[P(Me)]),
    n("僕", &[P(Me)]), n("ぼく", &[P(Me)]), n("ボク", &[P(Me)]),
    n("俺", &[P(Me)]), n("おれ", &[P(Me)]), n("オレ", &[P(Me)]),
    n("あたし", &[P(Me)]), n("アタシ", &[P(Me)]), n("自分", &[P(Me)]),
    n("i", &[P(Me)]), n("me", &[P(Me)]), n("my", &[P(Me)]), n("myself", &[P(Me)]),
    n("君", &[P(You)]), n("きみ", &[P(You)]), n("キミ", &[P(You)]),
    n("あなた", &[P(You)]), n("アナタ", &[P(You)]), n("貴方", &[P(You)]),
    n("お前", &[P(You)]), n("オマエ", &[P(You)]), n("あんた", &[P(You)]),
    n("you", &[P(You)]), n("your", &[P(You)]), n("yourself", &[P(You)]),
    n("僕ら", &[P(Us)]), n("僕等", &[P(Us)]), n("ボクラ", &[P(Us)]), n("ぼくら", &[P(Us)]),
    n("僕たち", &[P(Us)]), n("僕達", &[P(Us)]), n("私たち", &[P(Us)]), n("私達", &[P(Us)]),
    n("俺ら", &[P(Us)]), n("俺たち", &[P(Us)]), n("俺達", &[P(Us)]),
    n("二人", &[P(Us), A(Connect)]), n("ふたり", &[P(Us), A(Connect)]), n("フタリ", &[P(Us), A(Connect)]),
    n("君と僕", &[P(Us), A(Connect)]), n("僕と君", &[P(Us), A(Connect)]),
    n("みんな", &[P(Us)]), n("一緒", &[P(Us), A(Connect)]),
    n("we", &[P(Us)]), n("us", &[P(Us)]), n("our", &[P(Us)]), n("together", &[P(Us), A(Connect)]),
];

/// 辞書の 1 語が見つかった位置。
#[derive(Debug, Clone, Copy)]
pub struct Hit {
    pub entry: &'static Entry,
    /// 元テキストでのバイト位置
    pub start: usize,
    pub end: usize,
    /// 否定されている (「悲しくない」「can't fly」)
    pub negated: bool,
}

impl Hit {
    /// 否定を反映したタグ。否定された感情と動きは捨て、情景は残す (「雨が降らない」でも雨の絵は浮かぶ)
    pub fn tags(&self) -> impl Iterator<Item = Tag> + '_ {
        self.entry.tags.iter().copied().filter(move |t| !self.negated || matches!(t, Tag::M(_) | Tag::P(_)))
    }

    /// 否定を反映した (快さ, 激しさ)。否定は快さを弱く反転させる
    pub fn affect(&self) -> Option<(f32, f32)> {
        self.entry.affect.map(|(v, a)| if self.negated { (-0.5 * v, a * 0.8) } else { (v, a) })
    }
}

const JA_NEG: [&str; 6] = ["ない", "なく", "ません", "なかった", "ず", "ぬ"];
const EN_NEG: [&str; 12] = ["not", "no", "never", "don't", "dont", "can't", "cant", "won't", "wont", "cannot", "without", "nothing"];

/// テキスト中の辞書語をすべて探す。長い語を優先し、短い語が重なる部分は数えない
/// (「流れ星」があれば、その中の「星」は数えない)。
pub fn find(text: &str) -> Vec<Hit> {
    let lower = text.to_lowercase();
    // 小文字化で長さが変わる文字は稀なので、変わったら元の位置との対応をあきらめて lower を使う
    let same_len = lower.len() == text.len();

    // 英単語の位置 (バイト) を取り出す
    let mut tokens: Vec<(usize, usize, &str)> = Vec::new();
    let mut start = None;
    for (i, c) in lower.char_indices().chain(std::iter::once((lower.len(), ' '))) {
        let is_word = c.is_ascii_alphanumeric() || c == '\'';
        match (is_word, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                tokens.push((s, i, &lower[s..i]));
                start = None;
            }
            _ => {}
        }
    }

    let mut hits: Vec<Hit> = Vec::new();
    let mut taken = vec![false; lower.len()];
    let mut order: Vec<&'static Entry> = LEXICON.iter().collect();
    order.sort_by_key(|e| std::cmp::Reverse(e.word.chars().count()));
    for e in order {
        if e.word.is_ascii() {
            for (ti, &(s, en, tok)) in tokens.iter().enumerate() {
                if !english_form(tok, e.word) || taken[s] {
                    continue;
                }
                let negated = e.affect.is_some()
                    && tokens[ti.saturating_sub(2)..ti].iter().any(|(_, _, p)| EN_NEG.contains(p) || p.ends_with("n't"));
                taken[s..en].iter_mut().for_each(|x| *x = true);
                hits.push(Hit { entry: e, start: s, end: en, negated });
            }
        } else {
            for (s, m) in lower.match_indices(e.word) {
                let en = s + m.len();
                if taken[s..en].iter().any(|&x| x) {
                    continue;
                }
                // 直後 3 文字以内に否定があるか (「悲しくない」「飛べない」)
                let after: String = lower[en..].chars().take(3).collect();
                let negated = e.affect.is_some() && JA_NEG.iter().any(|n| after.contains(n));
                taken[s..en].iter_mut().for_each(|x| *x = true);
                hits.push(Hit { entry: e, start: s, end: en, negated });
            }
        }
    }
    if !same_len {
        hits.iter_mut().for_each(|h| {
            h.start = h.start.min(text.len());
            h.end = h.end.min(text.len());
        });
    }
    hits.sort_by_key(|h| h.start);
    hits
}

/// 英単語の簡単な語形変化 (crying, stars, burned...) を同じ語とみなす。
/// "sun" が "sunday" に当たるような誤一致を避けるため、許す語尾を限定している。
fn english_form(token: &str, word: &str) -> bool {
    const SUFFIXES: [&str; 9] = ["", "s", "es", "ed", "d", "ing", "er", "ers", "y"];
    token.strip_prefix(word).is_some_and(|rest| SUFFIXES.contains(&rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<&'static str> {
        find(text).iter().map(|h| h.entry.word).collect()
    }

    #[test]
    fn finds_japanese_and_english() {
        let w = words("雨の夜に crying alone");
        assert!(w.contains(&"雨") && w.contains(&"夜") && w.contains(&"cry") && w.contains(&"alone"), "{w:?}");
    }

    #[test]
    fn finds_anime_and_cyberpunk_vocabulary() {
        let w = words("運命の扉を切り裂く閃光 セカイとキズナを繋ぐ電脳ノイズ");
        assert!(w.contains(&"運命") && w.contains(&"扉") && w.contains(&"切り裂") && w.contains(&"閃光"), "{w:?}");
        assert!(w.contains(&"セカイ") && w.contains(&"キズナ") && w.contains(&"電脳") && w.contains(&"ノイズ"), "{w:?}");
    }

    #[test]
    fn english_short_words_need_exact_match() {
        assert!(!words("sunday").contains(&"sun"));
    }

    #[test]
    fn longer_word_wins() {
        let w = words("流れ星を見た");
        assert!(w.contains(&"流れ星") && !w.contains(&"星"), "{w:?}");
    }

    #[test]
    fn japanese_negation() {
        let h = find("悲しくないよ");
        assert!(h[0].negated);
        assert!(h[0].tags().all(|t| !matches!(t, Tag::E(_))));
        let h = find("涙が止まらない");
        assert!(!h[0].negated, "否定は直後 3 文字までしか見ない");
    }

    #[test]
    fn english_negation_drops_action() {
        let h: Vec<_> = find("I can't fly").into_iter().filter(|h| h.entry.word == "fly").collect();
        assert!(h[0].negated && h[0].tags().count() == 0);
    }

    #[test]
    fn positions_are_byte_ranges() {
        let text = "静かな街で";
        let h = find(text);
        let s: Vec<&str> = h.iter().map(|h| &text[h.start..h.end]).collect();
        assert_eq!(s, vec!["静か", "街"]);
    }
}
