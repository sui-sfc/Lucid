//! 音楽フォルダのライブラリ・スキャナ。
//!
//! 指定フォルダ内の音声ファイルをバックグラウンドで走査し、
//! デフォルトでは同名の `.lrc` / `.txt` 歌詞ファイルが存在する曲だけを読み込む。
//! (設定から「歌詞なしも含めてすべて表示」へいつでも切り替え可能)

use crate::loader;
use lucid_core::decode;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub const AUDIO_EXTS: [&str; 9] = ["mp3", "flac", "wav", "ogg", "m4a", "aac", "opus", "aiff", "caf"];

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
    pub fn badge(self) -> &'static str {
        match self {
            Self::Lrc => "LRC",
            Self::Txt => "TXT",
            Self::None => "AUDIO",
        }
    }

    pub fn has_lyrics(self) -> bool {
        !matches!(self, Self::None)
    }
}

#[derive(Debug, Clone)]
pub struct LibraryTrack {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub duration: Option<f64>,
    pub lyrics: LyricsKind,
    pub lyric_lines: usize,
    pub subdir: String,
    pub cached: bool,
}

impl LibraryTrack {
    /// 空白区切りの AND 検索 (曲名・アーティスト・サブフォルダ・ファイル名・歌詞種別)。
    pub fn matches_query(&self, query: &str) -> bool {
        let q = query.trim();
        if q.is_empty() {
            return true;
        }
        let fname = self.path.file_name().and_then(|s| s.to_str()).unwrap_or_default();
        let hay = format!(
            "{} {} {} {} {}",
            self.title,
            self.artist,
            self.subdir,
            fname,
            self.lyrics.badge()
        )
        .to_lowercase();
        q.split_whitespace().all(|tok| hay.contains(&tok.to_lowercase()))
    }
}

#[derive(Debug, Clone)]
pub struct ScanResult {
    pub generation: u64,
    pub tracks: Vec<LibraryTrack>,
    pub total_audio: usize,
    pub hidden_without_lyrics: usize,
    pub lyrics_only: bool,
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
    lyrics_only: bool,
    recursive: bool,
    gen_counter: Arc<AtomicU64>,
    send: impl FnOnce(ScanResult) + Send + 'static,
) -> u64 {
    let my_gen = gen_counter.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        let result = scan_folder_sync(&folder, lyrics_only, recursive, &gen_counter, my_gen);
        if gen_counter.load(Ordering::SeqCst) == my_gen {
            send(result);
        }
    });
    my_gen
}

pub fn scan_folder_sync(
    root: &Path,
    lyrics_only: bool,
    recursive: bool,
    gen_counter: &AtomicU64,
    my_gen: u64,
) -> ScanResult {
    if !root.is_dir() {
        return ScanResult {
            generation: my_gen,
            tracks: Vec::new(),
            total_audio: 0,
            hidden_without_lyrics: 0,
            lyrics_only,
            error: Some(format!("フォルダが見つかりません: {}", root.display())),
        };
    }

    let mut tracks = Vec::new();
    let mut total_audio = 0usize;
    let mut hidden_without_lyrics = 0usize;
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
        // stem(小文字) -> (lrc_path, txt_path)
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
            total_audio += 1;
            let stem_key = audio_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_lowercase();
            let (lyrics, lyrics_file) = if let Some(p) = lrc_map.get(&stem_key) {
                (LyricsKind::Lrc, Some(p.as_path()))
            } else if let Some(p) = txt_map.get(&stem_key) {
                (LyricsKind::Txt, Some(p.as_path()))
            } else {
                (LyricsKind::None, None)
            };

            if lyrics_only && !lyrics.has_lyrics() {
                hidden_without_lyrics += 1;
                continue;
            }

            let (mut title, mut artist, duration, from_filename) = match decode::probe_meta(&audio_path) {
                Ok((m, dur)) => {
                    let stem = audio_path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
                    let inferred = m.title.as_deref() == Some(stem) && m.artist.is_none();
                    (m.title.unwrap_or_default(), m.artist.unwrap_or_default(), dur, inferred)
                }
                Err(_) => {
                    let (a, t) = infer_from_filename(&audio_path);
                    (t, a, None, true)
                }
            };

            let mut lyric_lines = 0usize;
            if let Some(lf) = lyrics_file {
                let info = inspect_lyrics_file(lf, lyrics);
                lyric_lines = info.lines;
                if (title.is_empty() || from_filename) && !info.title.is_empty() {
                    title = info.title;
                }
                if artist.is_empty() && !info.artist.is_empty() {
                    artist = info.artist;
                }
            }

            if title.is_empty() {
                let (a, t) = infer_from_filename(&audio_path);
                title = t;
                if artist.is_empty() {
                    artist = a;
                }
            }
            if artist.is_empty() {
                artist = if subdir.is_empty() { "UNKNOWN ARTIST".into() } else { subdir.clone() };
            }

            let cached = loader::has_cache(&audio_path);
            tracks.push(LibraryTrack {
                path: audio_path,
                title,
                artist,
                duration,
                lyrics,
                lyric_lines,
                subdir: subdir.clone(),
                cached,
            });
        }
    }

    // LRC → TXT → AUDIO の優先度で同フォルダ内の曲名・アーティスト順に並べる
    tracks.sort_by(|a, b| {
        a.subdir
            .to_lowercase()
            .cmp(&b.subdir.to_lowercase())
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then_with(|| a.path.cmp(&b.path))
    });

    ScanResult {
        generation: my_gen,
        tracks,
        total_audio,
        hidden_without_lyrics,
        lyrics_only,
        error: None,
    }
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
    fn scans_folder_with_lyrics_only_filter_by_default() {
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

        // lyrics_only = true (既定): 歌詞ありの 2 曲のみ読み込み、1 曲を除外
        let filtered = scan_folder_sync(&tmp, true, true, &scan_gen, 1);
        assert_eq!(filtered.total_audio, 3);
        assert_eq!(filtered.hidden_without_lyrics, 1);
        assert_eq!(filtered.tracks.len(), 2);
        let neon = filtered.tracks.iter().find(|t| t.lyrics == LyricsKind::Lrc).unwrap();
        assert_eq!(neon.title, "Neon Blade");
        assert_eq!(neon.artist, "Cyber Unit");
        assert_eq!(neon.lyric_lines, 2);
        let star = filtered.tracks.iter().find(|t| t.lyrics == LyricsKind::Txt).unwrap();
        assert_eq!(star.title, "Starlight");
        assert_eq!(star.artist, "Artist");
        assert_eq!(star.subdir, "anime_op");
        assert!(neon.matches_query("cyber blade"));
        assert!(!neon.matches_query("starlight"));

        // lyrics_only = false: 歌詞なしも含めて 3 曲すべて読み込む
        let all = scan_folder_sync(&tmp, false, true, &scan_gen, 1);
        assert_eq!(all.tracks.len(), 3);
        assert_eq!(all.hidden_without_lyrics, 0);

        // recursive = false: サブフォルダは含めない
        let shallow = scan_folder_sync(&tmp, true, false, &scan_gen, 1);
        assert_eq!(shallow.tracks.len(), 1);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
