//! 歌詞の取得と解析。
//!
//! 取得の優先順位:
//! 1. 音声ファイルと同じ名前の `.lrc` (タイムスタンプ付き)。言語の好みがあれば `曲名.ja.lrc` を先に
//! 2. 同じ名前の `.txt` (タイムスタンプなし: 表示はせず、曲全体のムード判定にだけ使う)
//! 3. 設定した歌詞フォルダの同じ名前のファイル
//! 4. LRCLIB (無料・登録不要の歌詞データベース) から曲名・アーティスト・長さで検索

pub mod lexicon;
#[cfg(feature = "llm")]
pub mod llm;
pub mod lrc;
#[cfg(feature = "lrclib")]
pub mod lrclib;

use crate::decode::TrackMeta;
use crate::score::Mood;
use crate::semantics::SceneId;
use crate::sketch::WirePrim;
use lexicon::{Action, Emotion, Hit, Motif, Person, Tag};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// 見つかった歌詞の生データ。
#[derive(Debug, Clone)]
pub enum LyricsSource {
    Synced { lines: Vec<lrc::LrcLine>, origin: String },
    Plain { text: String, origin: String },
}

/// 歌詞の解析結果 (Visual Score に入る)。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricsAnalysis {
    /// どこから取ってきたか ("file:xxx.lrc", "lrclib" など)
    pub origin: String,
    /// 時刻付きの行。プレーンテキストのみの場合は空
    pub lines: Vec<LyricLine>,
    pub mood: Mood,
    /// 曲全体の主な感情
    pub emotion: Emotion,
    /// 曲全体で目立つモチーフと、その重み (0..1、大きい順)
    pub motifs: Vec<(Motif, f32)>,
    /// 意味解析に使ったもの ("lexicon" = 辞書、"llm:<モデル名>" = ローカル LLM)
    #[serde(default)]
    pub analyzer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricLine {
    pub start: f64,
    pub end: f64,
    pub text: String,
    /// 拡張 LRC の単語タイミング (無ければ空)
    pub words: Vec<Word>,
    pub mood: Mood,
    /// この行の感情 (語が無ければ曲全体の感情を引き継ぐ)
    pub emotion: Emotion,
    /// 出てきた順の情景モチーフ
    pub motifs: Vec<Motif>,
    /// 出てきた順の動き
    pub actions: Vec<Action>,
    /// 主語・相手 (僕 / 君 / 僕ら)
    pub person: Option<Person>,
    /// 同じ歌詞が曲中に何回出てくるか (2 以上ならサビのフレーズの可能性が高い)
    pub repeat: u8,
    /// 行の強さ (0..1): 激しさ・感嘆符・繰り返しから
    pub intensity: f32,
    /// 表示で強調する語 (情景・動き・感情の語) のバイト範囲
    pub highlights: Vec<Highlight>,
    /// 語が歌われる (推定) 時刻。ワイヤーの変形のきっかけに使う
    pub events: Vec<LineEvent>,
    /// LLM が抜き出した情景の語 (辞書解析だけのときは空)
    #[serde(default)]
    pub imagery: Vec<String>,
    /// LLM が作ったワイヤーの絵コンテ (辞書解析だけのときは空 = 決まった形を使う)
    #[serde(default)]
    pub sketch: Vec<WirePrim>,
    /// LLM が選んだこの行のシーン (辞書解析だけのときは None)
    #[serde(default)]
    pub scene: Option<SceneId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Word {
    pub t: f64,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HighlightKind {
    Motif,
    Action,
    Emotion,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Highlight {
    pub start: usize,
    pub end: usize,
    pub kind: HighlightKind,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum EventKind {
    Motif(Motif),
    Action(Action),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct LineEvent {
    pub t: f64,
    pub kind: EventKind,
}

/// 1 つのテキスト (行または曲全体) の解析結果。
#[derive(Debug, Clone, Default)]
pub struct TextAnalysis {
    pub mood: Option<Mood>,
    pub emotion: Option<Emotion>,
    /// (モチーフ, 重み 0..1) 重い順
    pub motifs: Vec<(Motif, f32)>,
    pub actions: Vec<Action>,
    pub person: Option<Person>,
    pub hits: Vec<Hit>,
}

/// 歌詞の意味解析器。今は辞書ベースの実装だけだが、将来ローカル LLM 等に差し替えられるようにしておく。
pub trait Analyzer {
    fn analyze_text(&self, text: &str) -> TextAnalysis;
}

/// 辞書ベースの解析器 ([`lexicon`])。
pub struct LexiconAnalyzer;

impl Analyzer for LexiconAnalyzer {
    fn analyze_text(&self, text: &str) -> TextAnalysis {
        let hits = lexicon::find(text);
        let (mut v, mut a, mut n) = (0.0, 0.0, 0.0);
        let mut motifs: BTreeMap<Motif, f32> = BTreeMap::new();
        let mut emotions: BTreeMap<Emotion, f32> = BTreeMap::new();
        let mut actions: Vec<Action> = Vec::new();
        let (mut me, mut you, mut us) = (false, false, false);
        for (i, h) in hits.iter().enumerate() {
            // 日本語は文末の語 (述語) が意味を決めることが多いので、後ろの語ほどわずかに重くする
            let late = 0.05 * i as f32;
            if let Some((hv, ha)) = h.affect() {
                v += hv;
                a += ha;
                n += 1.0;
            }
            for t in h.tags() {
                match t {
                    Tag::M(m) => *motifs.entry(m).or_default() += 1.0,
                    Tag::E(e) => *emotions.entry(e).or_default() += 1.5 + late, // 明示的な感情語は重く数える
                    Tag::A(x) if !actions.contains(&x) => actions.push(x),
                    Tag::P(Person::Me) => me = true,
                    Tag::P(Person::You) => you = true,
                    Tag::P(Person::Us) => us = true,
                    _ => {}
                }
            }
        }
        let bangs = text.matches(['!', '！']).count() as f32;
        let mood = (n > 0.0).then(|| Mood { valence: (v / n).clamp(-1.0, 1.0), arousal: (a / n + 0.05 * bangs).clamp(0.0, 1.0) });
        // 感情語が無いときはムードの象限から推定する
        if let Some(m) = mood {
            let e = match (m.valence, m.arousal) {
                (v, a) if v > 0.2 && a > 0.5 => Emotion::Joy,
                (v, _) if v > 0.2 => Emotion::Calm,
                (v, a) if v < -0.1 && a > 0.7 => Emotion::Anger,
                (v, a) if v < -0.1 && a > 0.55 => Emotion::Fear,
                (v, _) if v < -0.1 => Emotion::Sadness,
                _ => Emotion::Neutral,
            };
            *emotions.entry(e).or_default() += 0.5;
        }
        let emotion = emotions.into_iter().filter(|(e, _)| *e != Emotion::Neutral).max_by(|x, y| x.1.total_cmp(&y.1)).map(|(e, _)| e);
        let max = motifs.values().cloned().fold(0.0, f32::max).max(1.0);
        let mut motifs: Vec<(Motif, f32)> = motifs.into_iter().map(|(m, c)| (m, c / max)).collect();
        motifs.sort_by(|x, y| y.1.total_cmp(&x.1));
        let person = if us || (me && you) { Some(Person::Us) } else if you { Some(Person::You) } else if me { Some(Person::Me) } else { None };
        TextAnalysis { mood, emotion, motifs, actions, person, hits }
    }
}

/// 歌詞ファイルを読む。UTF-8 でなければ Shift_JIS とみなす (日本語の古い LRC に多い)。
/// 歌詞ファイルを読む (UTF-8 / BOM 付き / Shift_JIS)。
pub fn read_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => Some(s.to_string()),
        Err(_) => Some(encoding_rs::SHIFT_JIS.decode(bytes).0.into_owned()),
    }
}

/// 歌詞ファイルの探し方 (アプリの設定から入れる)。
#[derive(Debug, Clone, Default)]
pub struct LyricsSearch {
    /// 音声ファイルの隣に無いときに探す歌詞フォルダ
    pub dirs: Vec<PathBuf>,
    /// 言語の好み ("ja" なら `曲名.ja.lrc` を先に探す)
    pub lang: Option<String>,
}

static SEARCH: RwLock<Option<LyricsSearch>> = RwLock::new(None);

/// 歌詞ファイルの探し方を設定する (全スレッド共通)。
pub fn set_search(s: LyricsSearch) {
    *SEARCH.write().unwrap_or_else(|e| e.into_inner()) = Some(s);
}

/// この曲の歌詞ファイルの候補 (探す順)。存在しないものも含む。
pub fn lyric_candidates(audio_path: &Path) -> Vec<PathBuf> {
    let search = SEARCH.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
    let stem = audio_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut names = Vec::new();
    if let Some(lang) = search.lang.as_deref().filter(|l| !l.is_empty()) {
        names.push(format!("{stem}.{lang}.lrc"));
        names.push(format!("{stem}.{lang}.txt"));
    }
    names.push(format!("{stem}.lrc"));
    names.push(format!("{stem}.txt"));
    let mut out = Vec::new();
    if let Some(dir) = audio_path.parent() {
        out.extend(names.iter().map(|n| dir.join(n)));
    }
    for d in &search.dirs {
        out.extend(names.iter().map(|n| d.join(n)));
    }
    out
}

pub fn find_lyrics(audio_path: &Path, meta: &TrackMeta, duration: f64, offline: bool) -> Option<LyricsSource> {
    for p in lyric_candidates(audio_path) {
        let Some(text) = read_text(&p) else { continue };
        let origin = format!("file:{}", p.file_name()?.to_string_lossy());
        let is_lrc = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lrc"));
        return Some(match lrc::parse(&text) {
            Some(lines) => LyricsSource::Synced { lines, origin },
            None if is_lrc || !text.trim().is_empty() => LyricsSource::Plain { text, origin },
            None => continue,
        });
    }
    #[cfg(feature = "lrclib")]
    if !offline {
        return lrclib::fetch(meta, duration);
    }
    let _ = (meta, duration, offline);
    None
}

/// 歌詞を解析して [`LyricsAnalysis`] を作る。
pub fn analyze(src: LyricsSource, duration: f64) -> LyricsAnalysis {
    analyze_with(&LexiconAnalyzer, src, duration)
}

pub fn analyze_with(an: &dyn Analyzer, src: LyricsSource, duration: f64) -> LyricsAnalysis {
    let (origin, full_text, synced) = match src {
        LyricsSource::Synced { lines, origin } => {
            let text = lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
            (origin, text, Some(lines))
        }
        LyricsSource::Plain { text, origin } => (origin, text, None),
    };
    let whole = an.analyze_text(&full_text);
    let mood = whole.mood.unwrap_or(Mood { valence: 0.0, arousal: 0.5 });
    let emotion = whole.emotion.unwrap_or_default();

    let mut lines = Vec::new();
    if let Some(raw) = synced {
        // 繰り返し (サビのフレーズ) を数える: 空白と記号を除いて比較
        let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
        let mut counts: HashMap<String, u8> = HashMap::new();
        for l in raw.iter().filter(|l| !l.text.trim().is_empty()) {
            *counts.entry(norm(&l.text)).or_default() += 1;
        }
        for (i, l) in raw.iter().enumerate() {
            if l.text.trim().is_empty() {
                continue; // 空行は「ここで前の行が終わる」という印としてだけ使う
            }
            let next = raw.get(i + 1).map(|n| n.t).unwrap_or(duration);
            let end = next.min(l.t + 12.0).max(l.t + 0.5);
            let words: Vec<Word> = l.words.iter().map(|w| Word { t: w.t, text: w.text.clone() }).collect();
            let ta = an.analyze_text(&l.text);
            let lmood = ta.mood.unwrap_or(mood);
            let repeat = counts.get(&norm(&l.text)).copied().unwrap_or(1);
            let bangs = l.text.matches(['!', '！']).count() as f32;
            // 1 行の中に「闇と光」「涙と笑顔」のような明暗コントラストがあれば、アニソン特有のドラマ性を強さに反映する
            let has_pos = ta.hits.iter().filter_map(|h| h.affect()).any(|(v, _)| v >= 0.4);
            let has_neg = ta.hits.iter().filter_map(|h| h.affect()).any(|(v, _)| v <= -0.4);
            let contrast = if has_pos && has_neg { 0.14 } else { 0.0 };
            let intensity = (0.58 * lmood.arousal + 0.1 * bangs + contrast + if repeat >= 2 { 0.18 } else { 0.0 } + 0.1).clamp(0.0, 1.0);

            let mut highlights = Vec::new();
            let mut events = Vec::new();
            let mut motifs = Vec::new();
            for h in &ta.hits {
                let tags: Vec<Tag> = h.tags().collect();
                let kind = if tags.iter().any(|t| matches!(t, Tag::M(_))) {
                    HighlightKind::Motif
                } else if tags.iter().any(|t| matches!(t, Tag::A(_))) {
                    HighlightKind::Action
                } else if tags.iter().any(|t| matches!(t, Tag::E(_))) {
                    HighlightKind::Emotion
                } else {
                    continue; // 人称は強調しない
                };
                highlights.push(Highlight { start: h.start, end: h.end, kind });
                let t = word_time(&l.text, h.start, l.t, end, &words);
                for tag in tags {
                    match tag {
                        Tag::M(m) => {
                            if !motifs.contains(&m) {
                                motifs.push(m);
                            }
                            events.push(LineEvent { t, kind: EventKind::Motif(m) });
                        }
                        Tag::A(a) => events.push(LineEvent { t, kind: EventKind::Action(a) }),
                        _ => {}
                    }
                }
            }
            lines.push(LyricLine {
                start: l.t,
                end,
                text: l.text.clone(),
                words,
                mood: lmood,
                emotion: ta.emotion.unwrap_or(emotion),
                motifs,
                actions: ta.actions,
                person: ta.person,
                repeat,
                intensity,
                highlights,
                events,
                imagery: vec![],
                sketch: vec![],
                scene: None,
            });
        }
    }
    LyricsAnalysis { origin, lines, mood, emotion, motifs: whole.motifs, analyzer: "lexicon".into() }
}

/// 行の中のバイト位置 `pos` が歌われる時刻を推定する。
/// 単語タイミングがあればそれを使い、無ければ文字数に比例させる (行の 85% の時間で歌い切ると仮定)。
fn word_time(text: &str, pos: usize, start: f64, end: f64, words: &[Word]) -> f64 {
    let visible = |s: &str| s.chars().filter(|c| !c.is_whitespace()).count();
    let before = visible(&text[..pos]);
    if !words.is_empty() {
        let mut acc = 0;
        for w in words {
            let n = visible(&w.text);
            if before < acc + n {
                let k = (before - acc) as f64 / n.max(1) as f64;
                let wend = words.iter().find(|x| x.t > w.t).map(|x| x.t).unwrap_or(end);
                return w.t + k * (wend - w.t);
            }
            acc += n;
        }
        return words.last().map(|w| w.t).unwrap_or(start);
    }
    let total = visible(text).max(1);
    start + (end - start) * 0.85 * before as f64 / total as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synced(text: &str) -> LyricsSource {
        LyricsSource::Synced { lines: lrc::parse(text).unwrap(), origin: "test".into() }
    }

    #[test]
    fn line_analysis() {
        let a = analyze(synced("[00:01.00]君と二人 空を飛ぶ\n[00:05.00]悲しくない 涙が止まらない\n[00:09.00]君と二人 空を飛ぶ\n[00:12.00]"), 20.0);
        let l0 = &a.lines[0];
        assert_eq!(l0.person, Some(Person::Us));
        assert!(l0.actions.contains(&Action::Fly) && l0.actions.contains(&Action::Connect), "{:?}", l0.actions);
        assert_eq!(l0.motifs, vec![Motif::Wind]);
        assert_eq!(l0.repeat, 2);
        // 「悲しくない」は否定されるので、悲しみは「涙」からだけ来る
        assert_eq!(a.lines[1].emotion, Emotion::Sadness);
        assert_eq!(a.lines[1].motifs, vec![Motif::Tears]);
    }

    #[test]
    fn event_times_follow_word_timing() {
        let a = analyze(synced("[00:10.00]<00:10.00>静かな <00:12.00>街で <00:14.00>壊れた"), 30.0);
        let l = &a.lines[0];
        let brk = l.events.iter().find(|e| matches!(e.kind, EventKind::Action(Action::Break))).unwrap();
        assert!((brk.t - 14.0).abs() < 0.01, "{}", brk.t);
        let city = l.events.iter().find(|e| matches!(e.kind, EventKind::Motif(Motif::City))).unwrap();
        assert!((city.t - 12.0).abs() < 0.01, "{}", city.t);
    }

    #[test]
    fn estimated_times_without_words() {
        let a = analyze(synced("[00:00.00]あいうえお雨\n[00:10.00]"), 20.0);
        let t = a.lines[0].events[0].t;
        assert!(t > 6.0 && t < 8.5, "{t}");
    }

    #[test]
    fn anime_op_dramatic_contrast_and_motifs() {
        let a = analyze(
            synced("[00:01.00]闇を切り裂く光 運命の扉を超えろ！\n[00:05.00]静かな部屋で眠る\n[00:09.00]電脳ノイズが響く世界\n[00:13.00]"),
            20.0,
        );
        assert!(a.lines[0].motifs.contains(&Motif::Blade) && a.lines[0].motifs.contains(&Motif::World), "{:?}", a.lines[0].motifs);
        assert!(a.lines[0].intensity > a.lines[1].intensity + 0.3, "{} vs {}", a.lines[0].intensity, a.lines[1].intensity);
        assert!(a.lines[2].motifs.contains(&Motif::Cyber), "{:?}", a.lines[2].motifs);
    }
}
