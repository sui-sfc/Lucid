//! LRCLIB (https://lrclib.net) から歌詞を取得する。
//!
//! LRCLIB は無料・会員登録不要・API キー不要の歌詞データベースで、
//! タイムスタンプ付き (synced) の歌詞も多く登録されている。
//! 曲名・アーティスト・長さを使って検索するので、タグの無いファイルでは当たりにくい。

use super::{LyricsSource, lrc};
use crate::decode::TrackMeta;
use serde::Deserialize;
use std::time::Duration;

const BASE: &str = "https://lrclib.net/api";
const USER_AGENT: &str = concat!("Lucid/", env!("CARGO_PKG_VERSION"), " (audio visualizer)");

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    synced_lyrics: Option<String>,
    #[serde(default)]
    plain_lyrics: Option<String>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .into()
}

/// 検索して見つかればタイムスタンプ付きを優先して返す。通信エラーや未登録なら None。
pub fn fetch(meta: &TrackMeta, duration: f64) -> Option<LyricsSource> {
    let title = meta.title.as_deref()?;
    let agent = agent();

    // 1. 完全一致の検索 (/api/get)。アーティストが分かるときだけ使える
    if let Some(artist) = meta.artist.as_deref() {
        let mut req = agent
            .get(format!("{BASE}/get"))
            .header("User-Agent", USER_AGENT)
            .query("track_name", title)
            .query("artist_name", artist)
            .query("duration", format!("{}", duration.round() as u64));
        if let Some(album) = meta.album.as_deref() {
            req = req.query("album_name", album);
        }
        if let Ok(mut res) = req.call()
            && let Ok(rec) = res.body_mut().read_json::<Record>()
            && let Some(src) = to_source(rec)
        {
            return Some(src);
        }
    }

    // 2. あいまい検索 (/api/search) で、長さが近いものを選ぶ
    let mut req = agent.get(format!("{BASE}/search")).header("User-Agent", USER_AGENT).query("track_name", title);
    if let Some(artist) = meta.artist.as_deref() {
        req = req.query("artist_name", artist);
    }
    let mut res = req.call().ok()?;
    let mut recs: Vec<Record> = res.body_mut().read_json().ok()?;
    recs.retain(|r| r.duration.is_none_or(|d| (d - duration).abs() < 5.0));
    // タイムスタンプ付きを優先
    recs.sort_by_key(|r| r.synced_lyrics.is_none());
    recs.into_iter().find_map(to_source)
}

fn to_source(rec: Record) -> Option<LyricsSource> {
    let origin = "lrclib".to_string();
    if let Some(lines) = rec.synced_lyrics.as_deref().and_then(lrc::parse) {
        return Some(LyricsSource::Synced { lines, origin });
    }
    rec.plain_lyrics.filter(|t| !t.trim().is_empty()).map(|text| LyricsSource::Plain { text, origin })
}
