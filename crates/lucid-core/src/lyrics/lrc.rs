//! LRC 形式の歌詞パーサ。
//!
//! 対応する書式:
//! - `[mm:ss.xx]歌詞`            行単位のタイムスタンプ (1 行に複数のタグも可)
//! - `[mm:ss.xx]<mm:ss.xx>単語 <mm:ss.xx>単語`  拡張 LRC (単語ごとのタイムスタンプ)
//! - `[offset:+500]`             全体のずれ補正 (ミリ秒、正の値で早める)
//! - `[ti:..] [ar:..]` などのメタ情報タグは読み飛ばす

#[derive(Debug, Clone)]
pub struct LrcWord {
    pub t: f64,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct LrcLine {
    pub t: f64,
    pub text: String,
    pub words: Vec<LrcWord>,
}

/// "mm:ss.xx" / "mm:ss:xx" / "mm:ss" を秒に変換する。
fn parse_time(s: &str) -> Option<f64> {
    let (m, rest) = s.split_once(':')?;
    let m: f64 = m.trim().parse().ok()?;
    let rest = rest.replacen(':', ".", 1);
    let sec: f64 = rest.trim().parse().ok()?;
    Some(m * 60.0 + sec)
}

/// テキスト全体を解析する。タイムスタンプ付きの行が 1 つも無ければ None。
pub fn parse(text: &str) -> Option<Vec<LrcLine>> {
    let mut offset = 0.0;
    let mut lines = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let tag = &stripped[..end];
            if let Some(t) = parse_time(tag) {
                times.push(t);
            } else if let Some(v) = tag.strip_prefix("offset:") {
                offset = v.trim().parse::<f64>().unwrap_or(0.0) / 1000.0;
            }
            rest = stripped[end + 1..].trim_start();
        }
        if times.is_empty() {
            continue;
        }
        let (text, words) = parse_words(rest);
        for t in times {
            lines.push(LrcLine { t, text: text.clone(), words: words.clone() });
        }
    }
    if lines.is_empty() {
        return None;
    }
    for l in &mut lines {
        l.t = (l.t - offset).max(0.0);
        l.words.iter_mut().for_each(|w| w.t = (w.t - offset).max(0.0));
    }
    lines.sort_by(|a, b| a.t.total_cmp(&b.t));
    Some(lines)
}

/// `<mm:ss.xx>` 区切りの単語タイムスタンプを取り出し、タグを除いた本文も返す。
fn parse_words(s: &str) -> (String, Vec<LrcWord>) {
    if !s.contains('<') {
        return (s.trim().to_string(), Vec::new());
    }
    let mut words = Vec::new();
    let mut plain = String::new();
    let mut rest = s;
    let mut current: Option<f64> = None;
    loop {
        let (before, after) = match rest.find('<') {
            Some(i) => (&rest[..i], Some(&rest[i + 1..])),
            None => (rest, None),
        };
        if !before.is_empty() {
            plain.push_str(before);
            if let Some(t) = current {
                words.push(LrcWord { t, text: before.to_string() });
            }
        }
        let Some(after) = after else { break };
        let Some(end) = after.find('>') else {
            plain.push_str(after);
            break;
        };
        current = parse_time(&after[..end]);
        rest = &after[end + 1..];
    }
    (plain.trim().to_string(), words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_basic_and_multi_tags() {
        let l = parse("[ti:Song]\n[00:01.50]hello\n[00:10.00][00:20.00]again\n").unwrap();
        assert_eq!(l.len(), 3);
        assert!((l[0].t - 1.5).abs() < 1e-9);
        assert_eq!(l[2].text, "again");
        assert!((l[2].t - 20.0).abs() < 1e-9);
    }

    #[test]
    fn parses_enhanced_words_and_offset() {
        let l = parse("[offset:+500]\n[00:02.00]<00:02.00>雨が <00:02.80>降る").unwrap();
        assert_eq!(l[0].text, "雨が 降る");
        assert_eq!(l[0].words.len(), 2);
        assert!((l[0].words[1].t - 2.3).abs() < 1e-9);
    }

    #[test]
    fn plain_text_is_not_lrc() {
        assert!(parse("ただの歌詞\nもう一行").is_none());
    }
}
