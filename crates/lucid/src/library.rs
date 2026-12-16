//! 音楽ライブラリの楽曲モデルと、フォルダのスキャナ。
//!
//! フォルダ内の音声ファイルをバックグラウンドで走査し、タグ (曲名・アーティスト・アルバム・長さ) と
//! 同名の `.lrc` / `.txt` 歌詞ファイルの有無を調べる。結果は `library_db` で SQLite に保存する。
//! 歌詞の有無による絞り込みは表示側のフィルタで行う (要件定義書 8.5)。

use crate::i18n::tr;
use lucid_core::decode;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub const AUDIO_EXTS: [&str; 11] = ["mp3", "flac", "wav", "ogg", "oga", "m4a", "aac", "opus", "aiff", "aif", "caf"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LyricsKind {
    /// タイムスタンプ付き同期歌詞 (.lrc)
    Lrc,
    /// プレーンテキスト歌詞 (.txt)
    Txt,
    /// ローカル歌詞ファイルなし
    None,
}

impl LyricsKind {
    pub fn has_lyrics(self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Lrc => "lrc",
            Self::Txt => "txt",
            Self::None => "none",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "lrc" => Self::Lrc,
            "txt" => Self::Txt,
            _ => Self::None,
        }
    }
}

/// 楽曲の解析状態 (要件定義書 8.5)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalysisState {
    NotAnalyzed,
    /// 解析中 (保存はせず、実行中だけの状態)
    Analyzing,
    Completed,
    /// 解析は済んだが歌詞が見つからなかった
    LyricsMissing,
    Failed,
}

impl AnalysisState {
    pub fn key(self) -> &'static str {
        match self {
            Self::NotAnalyzed | Self::Analyzing => "not_analyzed",
            Self::Completed => "completed",
            Self::LyricsMissing => "lyrics_missing",
            Self::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "completed" => Self::Completed,
            "lyrics_missing" => Self::LyricsMissing,
            "failed" => Self::Failed,
            _ => Self::NotAnalyzed,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::NotAnalyzed => tr("未解析"),
            Self::Analyzing => tr("解析中"),
            Self::Completed => tr("解析済み"),
            Self::LyricsMissing => tr("歌詞なし"),
            Self::Failed => tr("解析失敗"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LibraryTrack {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// アルバム内の収録順 (ディスク番号 × 1000 + トラック番号)。タグに無ければ None
    pub track_no: Option<u32>,
    pub duration: Option<f64>,
    /// 拡張子 (大文字。例 "FLAC")
    pub format: String,
    pub lyrics: LyricsKind,
    pub lyric_lines: usize,
    /// ライブラリフォルダからの相対フォルダ ("/" 区切り)
    pub subdir: String,
    pub analysis: AnalysisState,
    /// ライブラリに登録した時刻 (UNIX 秒)
    pub added_at: i64,
    pub last_played: Option<i64>,
    pub play_count: u32,
    /// ファイルの更新時刻 (UNIX 秒) とサイズ。変わっていたら再解析の対象にする
    pub mtime: i64,
    pub size: i64,
}

impl LibraryTrack {
    /// 空白区切りの AND 検索 (曲名・アーティスト・アルバム・サブフォルダ・ファイル名・形式)。
    pub fn matches_query(&self, query: &str) -> bool {
        let q = query.trim();
        if q.is_empty() {
            return true;
        }
        let fname = self.path.file_name().and_then(|s| s.to_str()).unwrap_or_default();
        let hay = format!("{} {} {} {} {} {}", self.title, self.artist, self.album, self.subdir, fname, self.format).to_lowercase();
        q.split_whitespace().all(|tok| hay.contains(&tok.to_lowercase()))
    }
}

#[derive(Debug, Clone)]
pub struct ScanResult {
    pub folder: PathBuf,
    pub tracks: Vec<LibraryTrack>,
    pub error: Option<String>,
}

pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| AUDIO_EXTS.iter().any(|&a| ext.eq_ignore_ascii_case(a)))
}

/// バックグラウンドスレッドでフォルダをスキャンし、完了時にコールバックへ通知する。
pub fn spawn_scan(
    folder: PathBuf,
    recursive: bool,
    lyrics_only: bool,
    gen_counter: Arc<AtomicU64>,
    send: impl FnOnce(ScanResult) + Send + 'static,
) -> u64 {
    let my_gen = gen_counter.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        let result = scan_folder_sync(&folder, recursive, lyrics_only, &gen_counter, my_gen);
        if gen_counter.load(Ordering::SeqCst) == my_gen {
            send(result);
        }
    });
    my_gen
}

/// `lyrics_only` なら同名の歌詞ファイル (.lrc / .txt) がある曲だけを取り込む (タグも読まないので速い)。
pub fn scan_folder_sync(root: &Path, recursive: bool, lyrics_only: bool, gen_counter: &AtomicU64, my_gen: u64) -> ScanResult {
    let mut res = ScanResult { folder: root.to_path_buf(), tracks: Vec::new(), error: None };
    if !root.is_dir() {
        res.error = Some(trf!("フォルダが見つかりません: {}", root.display()));
        return res;
    }

    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if gen_counter.load(Ordering::SeqCst) != my_gen {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = Vec::new();
        let mut subdirs: Vec<PathBuf> = Vec::new();
        // stem(小文字) -> 歌詞ファイル
        let mut lrc_map: HashMap<String, PathBuf> = HashMap::new();
        let mut txt_map: HashMap<String, PathBuf> = HashMap::new();

        for ent in entries.flatten() {
            let p = ent.path();
            if p.is_dir() {
                if recursive {
                    subdirs.push(p);
                }
            } else if p.is_file()
                && let (Some(stem), Some(ext)) = (p.file_stem().and_then(|s| s.to_str()), p.extension().and_then(|s| s.to_str()))
            {
                if ext.eq_ignore_ascii_case("lrc") {
                    lrc_map.insert(stem.to_lowercase(), p);
                } else if ext.eq_ignore_ascii_case("txt") {
                    txt_map.insert(stem.to_lowercase(), p);
                } else if is_audio_file(&p) {
                    files.push(p);
                }
            }
        }
        subdirs.sort();
        for sd in subdirs.into_iter().rev() {
            stack.push(sd);
        }

        let subdir = dir
            .strip_prefix(root)
            .ok()
            .and_then(|r| (!r.as_os_str().is_empty()).then(|| r.to_string_lossy().replace('\\', "/")))
            .unwrap_or_default();

        for audio_path in files {
            if gen_counter.load(Ordering::SeqCst) != my_gen {
                break;
            }
            let stem_key = audio_path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_lowercase();
            let lyrics_file = lrc_map
                .get(&stem_key)
                .map(|p| (LyricsKind::Lrc, p.as_path()))
                .or_else(|| txt_map.get(&stem_key).map(|p| (LyricsKind::Txt, p.as_path())));
            // 隣に無ければ歌詞フォルダ (設定) や言語付きの名前も探す
            let elsewhere = match lyrics_file {
                Some(_) => None,
                None => lucid_core::lyrics::lyric_candidates(&audio_path).into_iter().find(|p| p.is_file()),
            };
            let lyrics_file = lyrics_file.or_else(|| elsewhere.as_deref().map(|p| (lyrics_kind_of(p), p)));
            if lyrics_only && lyrics_file.is_none() {
                continue;
            }
            res.tracks.push(read_track(&audio_path, &subdir, lyrics_file));
        }
    }

    res.tracks.sort_by(|a, b| {
        a.subdir
            .to_lowercase()
            .cmp(&b.subdir.to_lowercase())
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then_with(|| a.path.cmp(&b.path))
    });
    res
}

fn lyrics_kind_of(p: &Path) -> LyricsKind {
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lrc")) { LyricsKind::Lrc } else { LyricsKind::Txt }
}

/// 単独のファイルをライブラリに追加するときの読み取り (同名の歌詞ファイルも探す)。
pub fn read_single(audio_path: &Path) -> LibraryTrack {
    let upper = ["LRC", "TXT"].map(|e| audio_path.with_extension(e));
    let lyric = lucid_core::lyrics::lyric_candidates(audio_path).into_iter().chain(upper).find(|p| p.is_file());
    read_track(audio_path, "", lyric.as_deref().map(|p| (lyrics_kind_of(p), p)))
}

fn read_track(audio_path: &Path, subdir: &str, lyrics_file: Option<(LyricsKind, &Path)>) -> LibraryTrack {
    let lyrics = lyrics_file.map(|(k, _)| k).unwrap_or(LyricsKind::None);
    let (mut title, mut artist, album, track_no, duration, from_filename) = match decode::probe_meta(audio_path) {
        Ok((m, dur)) => {
            let stem = audio_path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            let inferred = m.title.as_deref() == Some(stem) && m.artist.is_none();
            let no = m.track.map(|t| m.disc.unwrap_or(1).min(99) * 1000 + t.min(999));
            (m.title.unwrap_or_default(), m.artist.unwrap_or_default(), m.album.unwrap_or_default(), no, dur, inferred)
        }
        Err(_) => {
            let (a, t) = infer_from_filename(audio_path);
            (t, a, String::new(), None, None, true)
        }
    };

    let mut lyric_lines = 0usize;
    if let Some((kind, lf)) = lyrics_file {
        let info = inspect_lyrics_file(lf, kind);
        lyric_lines = info.lines;
        if (title.is_empty() || from_filename) && !info.title.is_empty() {
            title = info.title;
        }
        if artist.is_empty() && !info.artist.is_empty() {
            artist = info.artist;
        }
    }
    if title.is_empty() {
        let (a, t) = infer_from_filename(audio_path);
        title = t;
        if artist.is_empty() {
            artist = a;
        }
    }

    let (mtime, size) = file_stamp(audio_path);
    LibraryTrack {
        path: audio_path.to_path_buf(),
        title,
        artist,
        album,
        track_no,
        duration,
        format: audio_path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_uppercase(),
        lyrics,
        lyric_lines,
        subdir: subdir.to_string(),
        analysis: AnalysisState::NotAnalyzed,
        added_at: now_unix(),
        last_played: None,
        play_count: 0,
        mtime,
        size,
    }
}

/// ファイルの更新時刻 (UNIX 秒) とサイズ。
pub fn file_stamp(path: &Path) -> (i64, i64) {
    let Ok(md) = std::fs::metadata(path) else { return (0, 0) };
    let mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    (mtime, md.len() as i64)
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn infer_from_filename(path: &Path) -> (String, String) {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    match stem.split_once(" - ") {
        Some((a, t)) => (a.trim().to_string(), t.trim().to_string()),
        None => (String::new(), stem.to_string()),
    }
}

struct LyricsSummary {
    title: String,
    artist: String,
    lines: usize,
}

fn inspect_lyrics_file(path: &Path, kind: LyricsKind) -> LyricsSummary {
    let Ok(bytes) = std::fs::read(path) else {
        return LyricsSummary { title: String::new(), artist: String::new(), lines: 0 };
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut title = String::new();
    let mut artist = String::new();
    let mut lines = 0usize;
    for raw in text.lines() {
        let l = raw.trim();
        if l.is_empty() {
            continue;
        }
        if kind == LyricsKind::Lrc {
            if let Some(v) = l.strip_prefix("[ti:").and_then(|s| s.strip_suffix(']')) {
                title = v.trim().to_string();
                continue;
            }
            if let Some(v) = l.strip_prefix("[ar:").and_then(|s| s.strip_suffix(']')) {
                artist = v.trim().to_string();
                continue;
            }
            if l.starts_with('[') && l.as_bytes().get(1).is_some_and(|b| b.is_ascii_digit()) {
                lines += 1;
            }
        } else {
            lines += 1;
        }
    }
    LyricsSummary { title, artist, lines }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_all_audio_and_detects_lyrics() {
        let tmp = std::env::temp_dir().join(format!("lucid_lib_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let sub = tmp.join("anime_op");
        std::fs::create_dir_all(&sub).unwrap();

        // 曲1: 同名 .lrc あり
        std::fs::write(tmp.join("neon_blade.mp3"), b"dummy").unwrap();
        std::fs::write(tmp.join("neon_blade.lrc"), "[ti:Neon Blade]\n[ar:Cyber Unit]\n[00:01.00]光を切り裂け\n[00:05.00]未来へ\n").unwrap();
        // 曲2: 歌詞なし
        std::fs::write(tmp.join("instrumental_only.flac"), b"dummy").unwrap();
        // 曲3: サブフォルダに .TXT (大文字拡張子) あり
        std::fs::write(sub.join("Artist - Starlight.wav"), b"dummy").unwrap();
        std::fs::write(sub.join("Artist - Starlight.TXT"), "星降る夜に\n君と走る\n").unwrap();

        let scan_gen = AtomicU64::new(1);

        let all = scan_folder_sync(&tmp, true, false, &scan_gen, 1);
        assert_eq!(all.tracks.len(), 3);
        let neon = all.tracks.iter().find(|t| t.lyrics == LyricsKind::Lrc).unwrap();
        assert_eq!(neon.title, "Neon Blade");
        assert_eq!(neon.artist, "Cyber Unit");
        assert_eq!(neon.lyric_lines, 2);
        assert_eq!(neon.format, "MP3");
        let star = all.tracks.iter().find(|t| t.lyrics == LyricsKind::Txt).unwrap();
        assert_eq!(star.title, "Starlight");
        assert_eq!(star.artist, "Artist");
        assert_eq!(star.subdir, "anime_op");
        assert!(neon.matches_query("cyber blade"));
        assert!(!neon.matches_query("starlight"));
        assert!(all.tracks.iter().any(|t| t.lyrics == LyricsKind::None));

        // recursive = false: サブフォルダは含めない
        let shallow = scan_folder_sync(&tmp, false, false, &scan_gen, 1);
        assert_eq!(shallow.tracks.len(), 2);

        // 歌詞ファイルがある曲だけ
        let with_lyrics = scan_folder_sync(&tmp, true, true, &scan_gen, 1);
        assert_eq!(with_lyrics.tracks.len(), 2);
        assert!(with_lyrics.tracks.iter().all(|t| t.lyrics != LyricsKind::None));

        let single = read_single(&sub.join("Artist - Starlight.wav"));
        assert_eq!(single.lyrics, LyricsKind::Txt);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
