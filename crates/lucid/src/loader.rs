//! 曲の読み込み (別スレッド)。デコード → キャッシュ確認 → 解析 → 歌詞 → 演出 の順に進める。
//!
//! 解析結果 (Visual Score) は `%LOCALAPPDATA%\Lucid\scores\` に JSON で保存し、
//! 同じファイルを再生するときは解析を省略する。

use lucid_core::score::SCORE_VERSION;
use lucid_core::{VisualScore, analysis, decode, director, lyrics};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Loaded {
    pub path: PathBuf,
    pub samples: Arc<Vec<f32>>,
    pub channels: usize,
    pub sample_rate: u32,
    pub score: VisualScore,
    pub from_cache: bool,
}

pub enum LoadEvent {
    Progress(String),
    Done(Box<Loaded>),
    Failed(String),
}

pub fn spawn(path: PathBuf, offline: bool, force: bool, send: impl Fn(LoadEvent) + Send + 'static) {
    std::thread::spawn(move || match load(&path, offline, force, &send) {
        Ok(l) => send(LoadEvent::Done(Box::new(l))),
        Err(e) => send(LoadEvent::Failed(format!("{e:#}"))),
    });
}

fn load(path: &Path, offline: bool, force: bool, send: &impl Fn(LoadEvent)) -> anyhow::Result<Loaded> {
    send(LoadEvent::Progress("デコード中…".into()));
    let audio = decode::decode_file(path)?;

    let cache = cache_path(path);
    let cached = (!force)
        .then(|| cache.as_ref().and_then(|c| std::fs::read(c).ok()))
        .flatten()
        .and_then(|b| serde_json::from_slice::<VisualScore>(&b).ok())
        .filter(|s| s.version == SCORE_VERSION);

    let (score, from_cache) = match cached {
        Some(s) => (s, true),
        None => {
            let features = analysis::analyze(&audio, |stage| send(LoadEvent::Progress(format!("解析中: {stage}"))));
            send(LoadEvent::Progress("歌詞を探しています…".into()));
            let src = lyrics::find_lyrics(path, &audio.meta, audio.duration(), offline);
            let lyr = src.map(|s| lyrics::analyze(s, audio.duration()));
            let score = director::direct(&audio.meta, features, lyr);
            if let Some(c) = &cache {
                let _ = std::fs::create_dir_all(c.parent().unwrap());
                let _ = std::fs::write(c, serde_json::to_vec(&score)?);
            }
            (score, false)
        }
    };
    Ok(Loaded {
        path: path.to_path_buf(),
        channels: audio.channels,
        sample_rate: audio.sample_rate,
        samples: Arc::new(audio.samples),
        score,
        from_cache,
    })
}

/// パス・サイズ・更新日時から作ったキー。どれかが変われば再解析になる。
/// 同名の歌詞ファイルの更新日時も含めるので、.lrc を置き直したときも反映される。
fn cache_path(path: &Path) -> Option<PathBuf> {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325; // FNV-1a (バージョン間で値が変わらない)
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    };
    feed(path.to_string_lossy().as_bytes());
    for p in [path.to_path_buf(), path.with_extension("lrc"), path.with_extension("txt")] {
        if let Ok(m) = std::fs::metadata(&p) {
            feed(&m.len().to_le_bytes());
            if let Ok(t) = m.modified().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).map_err(std::io::Error::other)) {
                feed(&t.as_secs().to_le_bytes());
            }
        }
    }
    Some(dirs::cache_dir()?.join("Lucid").join("scores").join(format!("{h:016x}.json")))
}
