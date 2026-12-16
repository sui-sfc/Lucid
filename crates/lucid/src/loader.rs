//! 曲の読み込み (別スレッド)。デコード → キャッシュ確認 → 解析 → 歌詞 → 演出 の順に進める。
//!
//! 解析結果 (Visual Score) は `%LOCALAPPDATA%\Lucid\scores\` に JSON で保存し、
//! 同じファイルを再生するときは解析を省略する。
//!
//! ローカル LLM が使えるときは、まず辞書ベースの解析結果で再生を始め、
//! 裏で LLM に歌詞を解析させて、終わったら譜面を差し替える (LLM の解析は数十秒〜数分かかるため)。

use crate::i18n::tr;
use lucid_core::lyrics::llm::{LlmClient, LlmConfig};
use lucid_core::score::SCORE_VERSION;
use lucid_core::{VisualScore, analysis, decode, director, lyrics};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub struct LoadOptions {
    pub offline: bool,
    /// キャッシュを使わずに解析し直す
    pub force: bool,
    pub llm: Option<LlmConfig>,
    /// LLM に曲の解析結果も送る (送らなければ歌詞だけ)
    pub send_music: bool,
    /// 別の曲を開いたら増える番号。自分の番号と違ったら裏の LLM 解析をやめる
    pub generation: Arc<AtomicU64>,
}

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
    /// 裏で動いている LLM 解析の状況 (HUD に出す)
    LlmStatus(PathBuf, String),
    /// LLM の解析結果で作り直した譜面
    Refined(PathBuf, Box<VisualScore>),
}

pub fn spawn(path: PathBuf, opts: LoadOptions, send: impl Fn(LoadEvent) + Send + 'static) {
    let my_gen = opts.generation.load(Ordering::SeqCst);
    let generation = opts.generation.clone();
    // 別の曲を開くかキャンセルすると番号が変わる。そうしたら次の段階に進まずにやめる
    let alive = move || generation.load(Ordering::SeqCst) == my_gen;
    std::thread::spawn(move || match load(&path, opts.offline, opts.force, &alive, &send) {
        Ok(l) => {
            let score = l.score.clone();
            send(LoadEvent::Done(Box::new(l)));
            if let Some(cfg) = &opts.llm {
                refine(&path, score, cfg, opts.send_music, &opts.generation, my_gen, &send);
            }
        }
        Err(e) => send(LoadEvent::Failed(format!("{e:#}"))),
    });
}

/// 歌詞があり、まだ LLM で解析していなければ、LLM で解析して譜面を作り直す。
fn refine(path: &Path, mut score: VisualScore, cfg: &LlmConfig, send_music: bool, generation: &AtomicU64, my_gen: u64, send: &impl Fn(LoadEvent)) {
    let Some(mut an) = score.lyrics.take() else { return };
    if an.lines.is_empty() || an.analyzer.starts_with("llm:") {
        return;
    }
    let status = |msg: String| send(LoadEvent::LlmStatus(path.to_path_buf(), msg));
    let client = match LlmClient::connect(cfg) {
        Ok(c) => c,
        // 既定のポートを探して見つからないのは普通のこと (LLM を入れていない) なので、短く知らせる
        Err(_) if cfg.endpoint.is_none() => return status(tr("LLM サーバーなし: 辞書で解析しています").into()),
        Err(e) => return status(e),
    };
    let used = client.enrich_with_music(&mut an, send_music.then_some(&score.music), cfg.batch, |done, total| {
        status(trf!("LLM ({}) で歌詞を解析中… {}/{} 行", client.model, done, total));
        generation.load(Ordering::SeqCst) == my_gen
    });
    if generation.load(Ordering::SeqCst) != my_gen {
        return;
    }
    if used == 0 {
        return status(trf!("LLM ({}) から使える答えが返りませんでした。辞書の解析を使います", client.model));
    }
    let refined = director::direct(&score.meta, score.music.clone(), Some(an));
    if let Some(c) = cache_path(path)
        && let Ok(json) = serde_json::to_vec(&refined) {
            let _ = std::fs::write(c, json);
        }
    status(String::new());
    send(LoadEvent::Refined(path.to_path_buf(), Box::new(refined)));
}

fn load(path: &Path, offline: bool, force: bool, alive: &impl Fn() -> bool, send: &impl Fn(LoadEvent)) -> anyhow::Result<Loaded> {
    send(LoadEvent::Progress(tr("デコード中…").into()));
    let audio = decode::decode_file(path)?;
    anyhow::ensure!(alive(), "キャンセルしました");

    let cache = cache_path(path);
    let cached = (!force).then(|| read_cache(cache.as_deref())).flatten();

    let (score, from_cache) = match cached {
        Some(s) => (s, true),
        None => (analyze_and_cache(path, &audio, offline, cache.as_deref(), alive, |m| send(LoadEvent::Progress(m)))?, false),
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

fn read_cache(cache: Option<&Path>) -> Option<VisualScore> {
    let b = std::fs::read(cache?).ok()?;
    let mut score = serde_json::from_slice::<VisualScore>(&b).ok().filter(|s| s.version == SCORE_VERSION)?;
    // 手で編集されたキャッシュや範囲外の値でも描画が壊れないように丸める
    lucid_core::semantics::sanitize(&mut score.direction.scenes);
    Some(score)
}

fn analyze_and_cache(
    path: &Path,
    audio: &decode::DecodedAudio,
    offline: bool,
    cache: Option<&Path>,
    alive: &impl Fn() -> bool,
    progress: impl Fn(String),
) -> anyhow::Result<VisualScore> {
    let features = analysis::analyze(audio, |stage| progress(trf!("解析中: {}", tr(stage))));
    anyhow::ensure!(alive(), "キャンセルしました");
    progress(tr("歌詞を探しています…").into());
    let src = lyrics::find_lyrics(path, &audio.meta, audio.duration(), offline);
    let lyr = src.map(|s| lyrics::analyze(s, audio.duration()));
    let score = director::direct(&audio.meta, features, lyr);
    if let Some(c) = cache {
        let _ = std::fs::create_dir_all(c.parent().unwrap());
        let _ = std::fs::write(c, serde_json::to_vec(&score)?);
    }
    Ok(score)
}

/// 解析済みのキャッシュがあれば読む (Visual Score 画面で、再生していない曲を開くとき)。
pub fn cached_score(path: &Path) -> Option<VisualScore> {
    read_cache(cache_path(path).as_deref())
}

/// 歌詞の演出が付いたか (無ければ「歌詞なし」)。
pub fn score_has_lyrics(score: &VisualScore) -> bool {
    score.lyrics.as_ref().is_some_and(|ly| !ly.lines.is_empty() || !ly.origin.is_empty())
}

/// 再生せずに解析だけしてキャッシュに保存する (ライブラリの裏での一括解析用)。
/// 戻り値は歌詞の演出が付いたか。キャッシュが既にあれば解析しない。
pub fn analyze_only(path: &Path, offline: bool, alive: &impl Fn() -> bool) -> anyhow::Result<bool> {
    let cache = cache_path(path);
    if let Some(s) = read_cache(cache.as_deref()) {
        return Ok(score_has_lyrics(&s));
    }
    let audio = decode::decode_file(path)?;
    anyhow::ensure!(alive(), "キャンセルしました");
    let score = analyze_and_cache(path, &audio, offline, cache.as_deref(), alive, |_| {})?;
    Ok(score_has_lyrics(&score))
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
    let mut files = vec![path.to_path_buf()];
    files.extend(lyrics::lyric_candidates(path));
    for p in files {
        if let Ok(m) = std::fs::metadata(&p) {
            feed(&m.len().to_le_bytes());
            if let Ok(t) = m.modified().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).map_err(std::io::Error::other)) {
                feed(&t.as_secs().to_le_bytes());
            }
        }
    }
    Some(cache_dir()?.join(format!("{h:016x}.json")))
}

/// この音声ファイルに対応する解析キャッシュが既に存在するか。
pub fn has_cache(path: &Path) -> bool {
    cache_path(path).is_some_and(|p| p.is_file())
}

fn cache_dir() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("Lucid").join("scores"))
}

fn cache_files() -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let Some(dir) = cache_dir() else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then(|| (e.path(), m.len(), m.accessed().or_else(|_| m.modified()).unwrap_or(std::time::UNIX_EPOCH)))
        })
        .collect()
}

/// 解析キャッシュの合計サイズ (バイト)。
pub fn cache_usage() -> u64 {
    cache_files().iter().map(|(_, n, _)| n).sum()
}

/// 解析キャッシュが `max_bytes` を超えていたら、長く使っていないものから消す。消した数を返す。
pub fn prune_cache(max_bytes: u64) -> usize {
    let mut files = cache_files();
    let mut total: u64 = files.iter().map(|(_, n, _)| n).sum();
    if total <= max_bytes {
        return 0;
    }
    files.sort_by_key(|(_, _, t)| *t);
    let mut removed = 0;
    for (p, n, _) in files {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(n);
            removed += 1;
        }
    }
    removed
}

/// 解析キャッシュをすべて消す。
pub fn clear_cache() -> usize {
    cache_files().into_iter().filter(|(p, ..)| std::fs::remove_file(p).is_ok()).count()
}
