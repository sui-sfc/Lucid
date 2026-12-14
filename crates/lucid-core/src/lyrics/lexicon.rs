//! 歌詞の感情・モチーフ辞書 (オフライン・無料)。
//!
//! 各語に「快さ (valence)」「激しさ (arousal)」と、絵として描ける「モチーフ」を持たせている。
//! 形態素解析をしない代わりに、日本語は部分一致・英語は単語単位 (簡単な語形変化を含む) で数える。
//! 否定 (「悲しくない」) や比喩は扱えないので、あくまで曲全体の傾向をつかむための仕組み。
//! 精度を上げたい場合は [`super::Analyzer`] を差し替えられる設計にしてある。

use serde::{Deserialize, Serialize};

/// 歌詞から拾う情景モチーフ。レンダラが粒子の形や動き・色に変換する。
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

impl Motif {
    pub const ALL: [Motif; 14] = [
        Motif::Rain, Motif::Snow, Motif::Star, Motif::Moon, Motif::Sun, Motif::Sea, Motif::Fire,
        Motif::Flower, Motif::Wind, Motif::Heart, Motif::Tears, Motif::Night, Motif::City, Motif::Dream,
    ];
}

pub struct Entry {
    pub word: &'static str,
    pub valence: f32,
    pub arousal: f32,
    pub motif: Option<Motif>,
}

const fn e(word: &'static str, valence: f32, arousal: f32, motif: Option<Motif>) -> Entry {
    Entry { word, valence, arousal, motif }
}

use Motif::*;

#[rustfmt::skip]
pub const LEXICON: &[Entry] = &[
    // ── 情景 (モチーフ) ──
    e("雨", -0.2, 0.3, Some(Rain)), e("rain", -0.2, 0.3, Some(Rain)),
    e("雪", 0.1, 0.2, Some(Snow)), e("snow", 0.1, 0.2, Some(Snow)), e("冬", 0.0, 0.2, Some(Snow)), e("winter", 0.0, 0.2, Some(Snow)),
    e("星", 0.4, 0.3, Some(Star)), e("star", 0.4, 0.3, Some(Star)), e("銀河", 0.4, 0.4, Some(Star)), e("galaxy", 0.4, 0.4, Some(Star)),
    e("月", 0.2, 0.2, Some(Moon)), e("moon", 0.2, 0.2, Some(Moon)),
    e("太陽", 0.6, 0.6, Some(Sun)), e("sun", 0.6, 0.6, Some(Sun)), e("光", 0.6, 0.5, Some(Sun)), e("light", 0.5, 0.5, Some(Sun)),
    e("輝", 0.7, 0.6, Some(Sun)), e("shine", 0.6, 0.6, Some(Sun)), e("夏", 0.5, 0.7, Some(Sun)), e("summer", 0.5, 0.7, Some(Sun)), e("朝", 0.4, 0.4, Some(Sun)),
    e("海", 0.3, 0.4, Some(Sea)), e("sea", 0.3, 0.4, Some(Sea)), e("ocean", 0.3, 0.4, Some(Sea)), e("波", 0.1, 0.5, Some(Sea)), e("wave", 0.1, 0.5, Some(Sea)), e("水", 0.1, 0.3, Some(Sea)),
    e("炎", 0.0, 0.9, Some(Fire)), e("火", 0.0, 0.8, Some(Fire)), e("fire", 0.0, 0.9, Some(Fire)), e("flame", 0.0, 0.9, Some(Fire)), e("burn", -0.1, 0.9, Some(Fire)), e("燃", 0.0, 0.9, Some(Fire)),
    e("花", 0.6, 0.3, Some(Flower)), e("flower", 0.6, 0.3, Some(Flower)), e("桜", 0.5, 0.3, Some(Flower)), e("bloom", 0.6, 0.4, Some(Flower)), e("春", 0.6, 0.4, Some(Flower)), e("spring", 0.5, 0.4, Some(Flower)),
    e("風", 0.2, 0.5, Some(Wind)), e("wind", 0.2, 0.5, Some(Wind)), e("空", 0.4, 0.4, Some(Wind)), e("sky", 0.4, 0.4, Some(Wind)), e("飛", 0.5, 0.7, Some(Wind)), e("fly", 0.5, 0.7, Some(Wind)),
    e("愛", 0.8, 0.5, Some(Heart)), e("love", 0.8, 0.5, Some(Heart)), e("好き", 0.8, 0.5, Some(Heart)), e("恋", 0.6, 0.6, Some(Heart)), e("heart", 0.5, 0.5, Some(Heart)), e("心", 0.3, 0.4, Some(Heart)), e("kiss", 0.8, 0.6, Some(Heart)),
    e("涙", -0.6, 0.4, Some(Tears)), e("tear", -0.6, 0.4, Some(Tears)), e("泣", -0.6, 0.5, Some(Tears)), e("cry", -0.6, 0.5, Some(Tears)),
    e("夜", -0.1, 0.3, Some(Night)), e("night", -0.1, 0.3, Some(Night)), e("闇", -0.5, 0.4, Some(Night)), e("dark", -0.5, 0.4, Some(Night)), e("影", -0.3, 0.3, Some(Night)), e("shadow", -0.3, 0.3, Some(Night)),
    e("街", 0.1, 0.5, Some(City)), e("city", 0.1, 0.5, Some(City)), e("都会", 0.1, 0.5, Some(City)), e("street", 0.1, 0.5, Some(City)), e("ネオン", 0.2, 0.7, Some(City)), e("neon", 0.2, 0.7, Some(City)),
    e("夢", 0.5, 0.4, Some(Dream)), e("dream", 0.5, 0.4, Some(Dream)), e("幻", 0.0, 0.3, Some(Dream)), e("魔法", 0.6, 0.5, Some(Dream)), e("magic", 0.6, 0.5, Some(Dream)),

    // ── 感情 (モチーフなし) ──
    e("嬉し", 0.8, 0.6, None), e("楽し", 0.8, 0.7, None), e("笑", 0.7, 0.6, None), e("幸せ", 0.9, 0.5, None), e("希望", 0.8, 0.6, None), e("未来", 0.5, 0.5, None),
    e("自由", 0.7, 0.7, None), e("奇跡", 0.7, 0.6, None), e("ありがとう", 0.8, 0.4, None), e("抱きしめ", 0.7, 0.5, None),
    e("happy", 0.8, 0.6, None), e("smile", 0.7, 0.5, None), e("laugh", 0.7, 0.6, None), e("hope", 0.7, 0.5, None), e("free", 0.6, 0.6, None), e("joy", 0.9, 0.7, None), e("forever", 0.5, 0.4, None),
    e("悲し", -0.8, 0.3, None), e("寂し", -0.7, 0.2, None), e("孤独", -0.7, 0.2, None), e("さよなら", -0.6, 0.3, None), e("別れ", -0.6, 0.3, None), e("消え", -0.5, 0.3, None),
    e("痛", -0.7, 0.6, None), e("怖", -0.7, 0.7, None), e("壊", -0.6, 0.8, None), e("死", -0.8, 0.6, None), e("嘘", -0.5, 0.5, None), e("後悔", -0.6, 0.3, None),
    e("sad", -0.8, 0.3, None), e("lonely", -0.7, 0.2, None), e("alone", -0.5, 0.2, None), e("goodbye", -0.6, 0.3, None), e("pain", -0.7, 0.6, None), e("hurt", -0.7, 0.6, None),
    e("fear", -0.7, 0.7, None), e("broken", -0.6, 0.6, None), e("die", -0.8, 0.6, None), e("lie", -0.5, 0.5, None), e("lost", -0.5, 0.3, None),
    e("走", 0.3, 0.8, None), e("叫", -0.1, 0.9, None), e("踊", 0.7, 0.9, None), e("跳", 0.5, 0.8, None), e("戦", -0.1, 0.9, None), e("暴", -0.4, 0.9, None),
    e("run", 0.3, 0.8, None), e("scream", -0.1, 0.9, None), e("shout", 0.0, 0.9, None), e("dance", 0.7, 0.9, None), e("jump", 0.5, 0.8, None), e("fight", -0.1, 0.9, None), e("crazy", 0.0, 0.9, None),
    e("静か", 0.2, 0.1, None), e("眠", 0.2, 0.1, None), e("優し", 0.6, 0.2, None), e("quiet", 0.2, 0.1, None), e("sleep", 0.2, 0.1, None), e("gentle", 0.6, 0.2, None), e("calm", 0.4, 0.1, None),
];

/// 1 つのテキストに含まれる語を数える。戻り値は (該当エントリ, 出現回数) の列。
pub fn matches(text: &str) -> Vec<(&'static Entry, usize)> {
    let lower = text.to_lowercase();
    let tokens: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).collect();
    LEXICON
        .iter()
        .filter_map(|e| {
            let count = if e.word.is_ascii() {
                tokens.iter().filter(|t| english_form(t, e.word)).count()
            } else {
                lower.matches(e.word).count()
            };
            (count > 0).then_some((e, count))
        })
        .collect()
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

    #[test]
    fn finds_japanese_and_english() {
        let m = matches("雨の夜に crying alone");
        let words: Vec<&str> = m.iter().map(|(e, _)| e.word).collect();
        assert!(words.contains(&"雨") && words.contains(&"夜") && words.contains(&"cry") && words.contains(&"alone"));
    }

    #[test]
    fn english_short_words_need_exact_match() {
        // "sun" は "sunday" に一致してはいけない
        assert!(matches("sunday").iter().all(|(e, _)| e.word != "sun"));
    }
}
