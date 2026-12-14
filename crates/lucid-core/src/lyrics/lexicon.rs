//! 歌詞の辞書 (オフライン・無料)。
//!
//! 1 つの語に次の情報を持たせている:
//! - 快さ (valence) と激しさ (arousal): ムードの計算に使う
//! - タグ: 情景 ([`Motif`])、感情 ([`Emotion`])、動き ([`Action`])、人称 ([`Person`])
//!
//! 形態素解析はせず、日本語は部分一致 (漢字の語幹で活用をまとめて拾う)、
//! 英語は単語単位 (簡単な語形変化を含む) で数える。
//! 直後 (日本語) / 直前 (英語) の否定語を見て、「悲しくない」「can't fly」のような否定を扱う。
//! 比喩や皮肉は分からないので、曲と行の傾向をつかむための仕組みと割り切っている。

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
    // ── 情景 ──
    w("雨", -0.2, 0.3, &[M(Rain)]), w("rain", -0.2, 0.3, &[M(Rain)]), w("傘", 0.0, 0.2, &[M(Rain)]), w("umbrella", 0.0, 0.2, &[M(Rain)]), w("雫", -0.1, 0.2, &[M(Rain)]), w("storm", -0.3, 0.8, &[M(Rain)]), w("嵐", -0.3, 0.8, &[M(Rain)]),
    w("雪", 0.1, 0.2, &[M(Snow)]), w("snow", 0.1, 0.2, &[M(Snow)]), w("冬", 0.0, 0.2, &[M(Snow)]), w("winter", 0.0, 0.2, &[M(Snow)]), w("氷", -0.1, 0.2, &[M(Snow)]), w("凍", -0.3, 0.2, &[M(Snow)]), w("ice", -0.1, 0.2, &[M(Snow)]), w("frozen", -0.3, 0.2, &[M(Snow)]),
    w("星", 0.4, 0.3, &[M(Star)]), w("star", 0.4, 0.3, &[M(Star)]), w("銀河", 0.4, 0.4, &[M(Star)]), w("galaxy", 0.4, 0.4, &[M(Star)]), w("宇宙", 0.3, 0.4, &[M(Star)]), w("universe", 0.3, 0.4, &[M(Star)]), w("流れ星", 0.5, 0.5, &[M(Star), A(Fall)]), w("星座", 0.4, 0.2, &[M(Star)]),
    w("月", 0.2, 0.2, &[M(Moon)]), w("moon", 0.2, 0.2, &[M(Moon)]), w("moonlight", 0.3, 0.2, &[M(Moon)]),
    w("太陽", 0.6, 0.6, &[M(Sun)]), w("sun", 0.6, 0.6, &[M(Sun)]), w("光", 0.6, 0.5, &[M(Sun), A(Shine)]), w("light", 0.5, 0.5, &[M(Sun), A(Shine)]), w("夏", 0.5, 0.7, &[M(Sun)]), w("summer", 0.5, 0.7, &[M(Sun)]),
    w("朝", 0.4, 0.4, &[M(Sun)]), w("morning", 0.4, 0.4, &[M(Sun)]), w("夕焼け", 0.2, 0.3, &[M(Sun)]), w("夕日", 0.1, 0.3, &[M(Sun)]), w("sunset", 0.1, 0.3, &[M(Sun)]), w("sunshine", 0.7, 0.5, &[M(Sun), A(Shine)]),
    w("海", 0.3, 0.4, &[M(Sea)]), w("sea", 0.3, 0.4, &[M(Sea)]), w("ocean", 0.3, 0.4, &[M(Sea)]), w("波", 0.1, 0.5, &[M(Sea), A(Sway)]), w("wave", 0.1, 0.5, &[M(Sea), A(Sway)]), w("水", 0.1, 0.3, &[M(Sea)]), w("water", 0.1, 0.3, &[M(Sea)]), w("川", 0.2, 0.3, &[M(Sea)]), w("river", 0.2, 0.3, &[M(Sea)]),
    w("炎", 0.0, 0.9, &[M(Fire)]), w("火", 0.0, 0.8, &[M(Fire)]), w("fire", 0.0, 0.9, &[M(Fire)]), w("flame", 0.0, 0.9, &[M(Fire)]), w("burn", -0.1, 0.9, &[M(Fire), A(Rise)]), w("燃", 0.0, 0.9, &[M(Fire), A(Rise)]), w("花火", 0.6, 0.8, &[M(Fire), A(Shout)]), w("firework", 0.6, 0.8, &[M(Fire), A(Shout)]),
    w("花", 0.6, 0.3, &[M(Flower)]), w("flower", 0.6, 0.3, &[M(Flower)]), w("桜", 0.5, 0.3, &[M(Flower)]), w("薔薇", 0.5, 0.4, &[M(Flower)]), w("rose", 0.5, 0.4, &[M(Flower)]), w("春", 0.6, 0.4, &[M(Flower)]), w("spring", 0.5, 0.4, &[M(Flower)]),
    w("風", 0.2, 0.5, &[M(Wind)]), w("wind", 0.2, 0.5, &[M(Wind)]), w("空", 0.4, 0.4, &[M(Wind)]), w("sky", 0.4, 0.4, &[M(Wind)]), w("翼", 0.5, 0.6, &[M(Wind), A(Fly)]), w("wing", 0.5, 0.6, &[M(Wind), A(Fly)]), w("鳥", 0.4, 0.5, &[M(Wind), A(Fly)]), w("bird", 0.4, 0.5, &[M(Wind), A(Fly)]), w("雲", 0.1, 0.2, &[M(Wind)]), w("cloud", 0.1, 0.2, &[M(Wind)]),
    w("心", 0.3, 0.4, &[M(Heart)]), w("heart", 0.5, 0.5, &[M(Heart)]), w("鼓動", 0.3, 0.7, &[M(Heart)]), w("heartbeat", 0.3, 0.7, &[M(Heart)]), w("胸", 0.2, 0.5, &[M(Heart)]),
    w("涙", -0.6, 0.4, &[M(Tears), E(Sadness)]), w("tear", -0.6, 0.4, &[M(Tears), E(Sadness)]), w("泣", -0.6, 0.5, &[M(Tears), E(Sadness)]), w("cry", -0.6, 0.5, &[M(Tears), E(Sadness)]),
    w("夜", -0.1, 0.3, &[M(Night)]), w("night", -0.1, 0.3, &[M(Night)]), w("闇", -0.5, 0.4, &[M(Night), E(Fear)]), w("dark", -0.5, 0.4, &[M(Night)]), w("darkness", -0.5, 0.4, &[M(Night), E(Fear)]), w("影", -0.3, 0.3, &[M(Night)]), w("shadow", -0.3, 0.3, &[M(Night)]), w("真夜中", -0.1, 0.3, &[M(Night)]), w("midnight", -0.1, 0.3, &[M(Night)]),
    w("街", 0.1, 0.5, &[M(City)]), w("city", 0.1, 0.5, &[M(City)]), w("都会", 0.1, 0.5, &[M(City)]), w("street", 0.1, 0.5, &[M(City)]), w("ネオン", 0.2, 0.7, &[M(City), A(Shine)]), w("neon", 0.2, 0.7, &[M(City), A(Shine)]), w("ビル", 0.0, 0.5, &[M(City)]), w("駅", 0.0, 0.4, &[M(City)]), w("電車", 0.0, 0.5, &[M(City), A(Run)]), w("train", 0.0, 0.5, &[M(City), A(Run)]), w("窓", 0.0, 0.3, &[M(City)]), w("window", 0.0, 0.3, &[M(City)]),
    w("夢", 0.5, 0.4, &[M(Dream)]), w("dream", 0.5, 0.4, &[M(Dream)]), w("幻", 0.0, 0.3, &[M(Dream), A(Fade)]), w("魔法", 0.6, 0.5, &[M(Dream)]), w("magic", 0.6, 0.5, &[M(Dream)]), w("虹", 0.7, 0.5, &[M(Dream)]), w("rainbow", 0.7, 0.5, &[M(Dream)]),

    // ── 感情 ──
    w("嬉し", 0.8, 0.6, &[E(Joy)]), w("楽し", 0.8, 0.7, &[E(Joy)]), w("笑", 0.7, 0.6, &[E(Joy)]), w("幸せ", 0.9, 0.5, &[E(Joy)]), w("奇跡", 0.7, 0.6, &[E(Joy)]), w("ありがとう", 0.8, 0.4, &[E(Love)]),
    w("happy", 0.8, 0.6, &[E(Joy)]), w("smile", 0.7, 0.5, &[E(Joy)]), w("laugh", 0.7, 0.6, &[E(Joy)]), w("joy", 0.9, 0.7, &[E(Joy)]), w("fun", 0.8, 0.7, &[E(Joy)]),
    w("愛", 0.8, 0.5, &[M(Heart), E(Love)]), w("love", 0.8, 0.5, &[M(Heart), E(Love)]), w("好き", 0.8, 0.5, &[E(Love)]), w("恋", 0.6, 0.6, &[M(Heart), E(Love)]), w("kiss", 0.8, 0.6, &[E(Love)]), w("抱きしめ", 0.7, 0.5, &[E(Love), A(Connect)]), w("会いたい", 0.2, 0.5, &[E(Love)]), w("darling", 0.8, 0.4, &[E(Love)]),
    w("希望", 0.8, 0.6, &[E(Hope)]), w("未来", 0.5, 0.5, &[E(Hope)]), w("明日", 0.4, 0.4, &[E(Hope)]), w("自由", 0.7, 0.7, &[E(Hope), A(Fly)]), w("信じ", 0.6, 0.5, &[E(Hope)]), w("願", 0.5, 0.4, &[E(Hope)]), w("祈", 0.4, 0.3, &[E(Hope)]),
    w("hope", 0.7, 0.5, &[E(Hope)]), w("future", 0.5, 0.5, &[E(Hope)]), w("tomorrow", 0.4, 0.4, &[E(Hope)]), w("free", 0.6, 0.6, &[E(Hope)]), w("believe", 0.6, 0.5, &[E(Hope)]), w("wish", 0.5, 0.4, &[E(Hope)]), w("forever", 0.5, 0.4, &[E(Hope)]), w("永遠", 0.5, 0.4, &[E(Hope)]),
    w("悲し", -0.8, 0.3, &[E(Sadness)]), w("寂し", -0.7, 0.2, &[E(Sadness)]), w("淋し", -0.7, 0.2, &[E(Sadness)]), w("孤独", -0.7, 0.2, &[E(Sadness)]), w("さよなら", -0.6, 0.3, &[E(Sadness), A(Fade)]), w("サヨナラ", -0.6, 0.3, &[E(Sadness), A(Fade)]), w("別れ", -0.6, 0.3, &[E(Sadness)]), w("後悔", -0.6, 0.3, &[E(Sadness)]), w("切な", -0.5, 0.4, &[E(Sadness)]),
    w("sad", -0.8, 0.3, &[E(Sadness)]), w("lonely", -0.7, 0.2, &[E(Sadness)]), w("alone", -0.5, 0.2, &[E(Sadness)]), w("goodbye", -0.6, 0.3, &[E(Sadness), A(Fade)]), w("lost", -0.5, 0.3, &[E(Sadness)]), w("miss", -0.4, 0.3, &[E(Sadness)]),
    w("怒", -0.6, 0.9, &[E(Anger)]), w("憎", -0.8, 0.8, &[E(Anger)]), w("許さ", -0.6, 0.8, &[E(Anger)]), w("叫", -0.1, 0.9, &[E(Anger), A(Shout)]), w("戦", -0.1, 0.9, &[E(Anger)]), w("暴", -0.4, 0.9, &[E(Anger)]),
    w("angry", -0.6, 0.9, &[E(Anger)]), w("rage", -0.7, 0.95, &[E(Anger)]), w("hate", -0.8, 0.8, &[E(Anger)]), w("scream", -0.1, 0.9, &[E(Anger), A(Shout)]), w("fight", -0.1, 0.9, &[E(Anger)]), w("crazy", 0.0, 0.9, &[E(Anger)]),
    w("怖", -0.7, 0.7, &[E(Fear)]), w("恐", -0.7, 0.7, &[E(Fear)]), w("不安", -0.6, 0.6, &[E(Fear)]), w("震え", -0.5, 0.6, &[E(Fear), A(Sway)]), w("痛", -0.7, 0.6, &[E(Fear)]), w("嘘", -0.5, 0.5, &[E(Fear)]), w("死", -0.8, 0.6, &[E(Fear), A(Fade)]),
    w("fear", -0.7, 0.7, &[E(Fear)]), w("afraid", -0.7, 0.7, &[E(Fear)]), w("scared", -0.7, 0.7, &[E(Fear)]), w("pain", -0.7, 0.6, &[E(Fear)]), w("hurt", -0.7, 0.6, &[E(Fear)]), w("lie", -0.5, 0.5, &[E(Fear)]), w("die", -0.8, 0.6, &[E(Fear), A(Fade)]),
    w("静か", 0.2, 0.1, &[E(Calm)]), w("眠", 0.2, 0.1, &[E(Calm), M(Dream)]), w("優し", 0.6, 0.2, &[E(Calm)]), w("穏やか", 0.5, 0.1, &[E(Calm)]), w("そっと", 0.3, 0.1, &[E(Calm)]),
    w("quiet", 0.2, 0.1, &[E(Calm)]), w("sleep", 0.2, 0.1, &[E(Calm), M(Dream)]), w("gentle", 0.6, 0.2, &[E(Calm)]), w("calm", 0.4, 0.1, &[E(Calm)]), w("peace", 0.6, 0.1, &[E(Calm)]), w("slowly", 0.2, 0.1, &[E(Calm)]),

    // ── 動き ── (漢字の語幹で活用をまとめて拾う: 「昇る」「昇れ」「昇った」)
    w("昇", 0.5, 0.6, &[A(Rise)]), w("登", 0.4, 0.6, &[A(Rise)]), w("上が", 0.4, 0.6, &[A(Rise)]), w("rise", 0.5, 0.6, &[A(Rise)]), w("up", 0.2, 0.5, &[A(Rise)]), w("higher", 0.5, 0.6, &[A(Rise)]),
    w("落", -0.3, 0.5, &[A(Fall)]), w("降", -0.1, 0.4, &[A(Fall)]), w("沈", -0.4, 0.3, &[A(Fall)]), w("fall", -0.3, 0.5, &[A(Fall)]), w("fell", -0.3, 0.5, &[A(Fall)]), w("sink", -0.4, 0.3, &[A(Fall)]), w("drop", -0.2, 0.5, &[A(Fall)]), w("down", -0.2, 0.4, &[A(Fall)]),
    w("飛", 0.5, 0.7, &[A(Fly)]), w("翔", 0.6, 0.7, &[A(Fly)]), w("浮", 0.3, 0.3, &[A(Fly)]), w("fly", 0.5, 0.7, &[A(Fly)]), w("flew", 0.5, 0.7, &[A(Fly)]), w("soar", 0.6, 0.7, &[A(Fly)]), w("float", 0.3, 0.3, &[A(Fly)]),
    w("回", 0.2, 0.6, &[A(Spin)]), w("廻", 0.2, 0.6, &[A(Spin)]), w("巡", 0.2, 0.4, &[A(Spin)]), w("spin", 0.2, 0.7, &[A(Spin)]), w("turn", 0.1, 0.5, &[A(Spin)]), w("round", 0.1, 0.4, &[A(Spin)]),
    w("踊", 0.7, 0.9, &[A(Dance), E(Joy)]), w("舞", 0.5, 0.6, &[A(Dance)]), w("跳", 0.5, 0.8, &[A(Dance)]), w("dance", 0.7, 0.9, &[A(Dance), E(Joy)]), w("jump", 0.5, 0.8, &[A(Dance)]),
    w("走", 0.3, 0.8, &[A(Run)]), w("駆", 0.4, 0.8, &[A(Run)]), w("run", 0.3, 0.8, &[A(Run)]), w("ran", 0.3, 0.8, &[A(Run)]), w("chase", 0.2, 0.8, &[A(Run)]),
    w("壊", -0.6, 0.8, &[A(Break)]), w("砕", -0.5, 0.8, &[A(Break)]), w("崩", -0.5, 0.7, &[A(Break)]), w("割れ", -0.4, 0.7, &[A(Break)]), w("break", -0.5, 0.8, &[A(Break)]), w("broke", -0.6, 0.7, &[A(Break)]), w("broken", -0.6, 0.6, &[A(Break)]), w("shatter", -0.5, 0.8, &[A(Break)]), w("crash", -0.5, 0.9, &[A(Break)]),
    w("繋", 0.6, 0.4, &[A(Connect)]), w("結", 0.5, 0.4, &[A(Connect)]), w("つな", 0.6, 0.4, &[A(Connect)]), w("握", 0.4, 0.5, &[A(Connect)]), w("重ね", 0.4, 0.3, &[A(Connect)]), w("hold", 0.5, 0.4, &[A(Connect)]), w("connect", 0.5, 0.4, &[A(Connect)]), w("hand", 0.3, 0.3, &[A(Connect)]), w("embrace", 0.7, 0.5, &[A(Connect), E(Love)]),
    w("咲", 0.6, 0.4, &[A(Bloom), M(Flower)]), w("開", 0.4, 0.5, &[A(Bloom)]), w("広が", 0.4, 0.5, &[A(Bloom)]), w("bloom", 0.6, 0.4, &[A(Bloom), M(Flower)]), w("open", 0.4, 0.5, &[A(Bloom)]), w("grow", 0.5, 0.4, &[A(Bloom)]),
    w("消え", -0.5, 0.3, &[A(Fade)]), w("溶け", -0.1, 0.2, &[A(Fade)]), w("散", -0.2, 0.4, &[A(Fade)]), w("fade", -0.4, 0.2, &[A(Fade)]), w("vanish", -0.5, 0.3, &[A(Fade)]), w("melt", -0.1, 0.2, &[A(Fade)]), w("disappear", -0.5, 0.3, &[A(Fade)]),
    w("揺", 0.0, 0.4, &[A(Sway)]), w("sway", 0.1, 0.4, &[A(Sway)]), w("shake", -0.1, 0.6, &[A(Sway)]), w("tremble", -0.4, 0.6, &[A(Sway), E(Fear)]),
    w("輝", 0.7, 0.6, &[A(Shine), M(Sun)]), w("煌", 0.7, 0.6, &[A(Shine)]), w("照ら", 0.6, 0.5, &[A(Shine)]), w("shine", 0.6, 0.6, &[A(Shine)]), w("glow", 0.6, 0.5, &[A(Shine)]), w("bright", 0.6, 0.6, &[A(Shine)]), w("sparkle", 0.7, 0.7, &[A(Shine), M(Star)]),
    w("響", 0.3, 0.7, &[A(Shout)]), w("鳴", 0.2, 0.6, &[A(Shout)]), w("声", 0.2, 0.5, &[A(Shout)]), w("shout", 0.0, 0.9, &[A(Shout)]), w("sing", 0.6, 0.6, &[A(Shout), E(Joy)]), w("歌", 0.6, 0.5, &[A(Shout)]), w("voice", 0.3, 0.5, &[A(Shout)]),

    // ── 人称 ──
    n("私", &[P(Me)]), n("わたし", &[P(Me)]), n("僕", &[P(Me)]), n("ぼく", &[P(Me)]), n("俺", &[P(Me)]), n("あたし", &[P(Me)]),
    n("i", &[P(Me)]), n("me", &[P(Me)]), n("my", &[P(Me)]), n("myself", &[P(Me)]),
    n("君", &[P(You)]), n("きみ", &[P(You)]), n("キミ", &[P(You)]), n("あなた", &[P(You)]), n("貴方", &[P(You)]), n("お前", &[P(You)]), n("you", &[P(You)]), n("your", &[P(You)]),
    n("僕ら", &[P(Us)]), n("僕たち", &[P(Us)]), n("私たち", &[P(Us)]), n("二人", &[P(Us), A(Connect)]), n("ふたり", &[P(Us), A(Connect)]), n("みんな", &[P(Us)]), n("一緒", &[P(Us), A(Connect)]),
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

const JA_NEG: [&str; 5] = ["ない", "なく", "ません", "なかった", "ず"];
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
