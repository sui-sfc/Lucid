//! 歌詞の取得と解析。
//!
//! 取得の優先順位:
//! 1. 音声ファイルと同じ名前の `.lrc` (タイムスタンプ付き)
//! 2. 同じ名前の `.txt` (タイムスタンプなし: 表示はせず、曲全体のムード判定にだけ使う)
//! 3. LRCLIB (無料・登録不要の歌詞データベース) から曲名・アーティスト・長さで検索

pub mod lexicon;
pub mod lrc;
#[cfg(feature = "lrclib")]
pub mod lrclib;

use crate::decode::TrackMeta;
use crate::score::Mood;
use lexicon::Motif;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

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
    /// 曲全体で目立つモチーフと、その重み (0..1、大きい順)
    pub motifs: Vec<(Motif, f32)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricLine {
    pub start: f64,
    pub end: f64,
    pub text: String,
    /// 拡張 LRC の単語タイミング (無ければ空)
    pub words: Vec<Word>,
    pub mood: Mood,
    pub motifs: Vec<Motif>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Word {
    pub t: f64,
    pub text: String,
}

/// 歌詞の意味解析器。今は辞書ベースの実装だけだが、将来ローカル LLM 等に差し替えられるようにしておく。
pub trait Analyzer {
    /// テキストのムードとモチーフを返す。語が 1 つも見つからなければ None。
    fn analyze_text(&self, text: &str) -> Option<(Mood, Vec<(Motif, f32)>)>;
}

/// 辞書ベースの解析器 ([`lexicon`])。
pub struct LexiconAnalyzer;

impl Analyzer for LexiconAnalyzer {
    fn analyze_text(&self, text: &str) -> Option<(Mood, Vec<(Motif, f32)>)> {
        let hits = lexicon::matches(text);
        if hits.is_empty() {
            return None;
        }
        let (mut v, mut a, mut n) = (0.0, 0.0, 0.0);
        let mut motifs: BTreeMap<Motif, f32> = BTreeMap::new();
        for (e, c) in &hits {
            let c = *c as f32;
            v += e.valence * c;
            a += e.arousal * c;
            n += c;
            if let Some(m) = e.motif {
                *motifs.entry(m).or_default() += c;
            }
        }
        // 感嘆符は激しさを少し上げる
        let bangs = text.matches(['!', '！']).count() as f32;
        let mood = Mood { valence: (v / n).clamp(-1.0, 1.0), arousal: (a / n + 0.05 * bangs).clamp(0.0, 1.0) };
        let max = motifs.values().cloned().fold(0.0, f32::max).max(1.0);
        let mut motifs: Vec<(Motif, f32)> = motifs.into_iter().map(|(m, c)| (m, c / max)).collect();
        motifs.sort_by(|x, y| y.1.total_cmp(&x.1));
        Some((mood, motifs))
    }
}

/// 歌詞ファイルを読む。UTF-8 でなければ Shift_JIS とみなす (日本語の古い LRC に多い)。
fn read_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => Some(s.to_string()),
        Err(_) => Some(encoding_rs::SHIFT_JIS.decode(bytes).0.into_owned()),
    }
}

pub fn find_lyrics(audio_path: &Path, meta: &TrackMeta, duration: f64, offline: bool) -> Option<LyricsSource> {
    let lrc_path = audio_path.with_extension("lrc");
    if let Some(text) = read_text(&lrc_path) {
        let origin = format!("file:{}", lrc_path.file_name()?.to_string_lossy());
        return Some(match lrc::parse(&text) {
            Some(lines) => LyricsSource::Synced { lines, origin },
            None => LyricsSource::Plain { text, origin },
        });
    }
    let txt_path = audio_path.with_extension("txt");
    if let Some(text) = read_text(&txt_path) {
        let origin = format!("file:{}", txt_path.file_name()?.to_string_lossy());
        if let Some(lines) = lrc::parse(&text) {
            return Some(LyricsSource::Synced { lines, origin });
        }
        return Some(LyricsSource::Plain { text, origin });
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
    let (mood, motifs) = an.analyze_text(&full_text).unwrap_or((Mood { valence: 0.0, arousal: 0.5 }, Vec::new()));

    let mut lines = Vec::new();
    if let Some(raw) = synced {
        for (i, l) in raw.iter().enumerate() {
            if l.text.trim().is_empty() {
                continue; // 空行は「ここで前の行が終わる」という印としてだけ使う
            }
            let next = raw.get(i + 1).map(|n| n.t).unwrap_or(duration);
            let end = next.min(l.t + 12.0).max(l.t + 0.5);
            let (lm, lmot) = match an.analyze_text(&l.text) {
                Some((m, mot)) => (m, mot.into_iter().map(|(m, _)| m).collect()),
                None => (mood, Vec::new()),
            };
            lines.push(LyricLine {
                start: l.t,
                end,
                text: l.text.clone(),
                words: l.words.iter().map(|w| Word { t: w.t, text: w.text.clone() }).collect(),
                mood: lm,
                motifs: lmot,
            });
        }
    }
    LyricsAnalysis { origin, lines, mood, motifs }
}
