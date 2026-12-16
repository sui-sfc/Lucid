//! ライブラリの保存先 (SQLite、`%LOCALAPPDATA%\Lucid\library.db`)。要件定義書 10 章。
//!
//! 楽曲ファイルは複製せず、パスとタグ・解析状態・再生履歴だけを持つ。
//! Visual Score 本体は従来どおり楽曲ごとの JSON キャッシュ (`loader.rs`) に置く。

use crate::library::{AnalysisState, LibraryTrack, LyricsKind, now_unix};
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const SCHEMA_VERSION: i32 = 2;

pub struct LibraryDb {
    conn: Connection,
}

#[derive(Debug, Clone)]
pub struct Folder {
    pub path: PathBuf,
    pub recursive: bool,
}

pub fn default_path() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("Lucid").join("library.db"))
}

impl LibraryDb {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        let conn = Connection::open(path).with_context(|| format!("ライブラリを開けません: {}", path.display()))?;
        Self::init(conn)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS folders (
                 path TEXT PRIMARY KEY,
                 recursive INTEGER NOT NULL DEFAULT 1
             );
             CREATE TABLE IF NOT EXISTS tracks (
                 path TEXT PRIMARY KEY,
                 folder TEXT,
                 title TEXT NOT NULL,
                 artist TEXT NOT NULL,
                 album TEXT NOT NULL,
                 duration REAL,
                 format TEXT NOT NULL,
                 lyrics TEXT NOT NULL,
                 lyric_lines INTEGER NOT NULL,
                 subdir TEXT NOT NULL,
                 mtime INTEGER NOT NULL,
                 size INTEGER NOT NULL,
                 analysis TEXT NOT NULL DEFAULT 'not_analyzed',
                 added_at INTEGER NOT NULL,
                 last_played INTEGER,
                 play_count INTEGER NOT NULL DEFAULT 0,
                 hidden INTEGER NOT NULL DEFAULT 0,
                 track_no INTEGER
             );
             CREATE INDEX IF NOT EXISTS tracks_folder ON tracks(folder);
             CREATE TABLE IF NOT EXISTS history (
                 id INTEGER PRIMARY KEY,
                 path TEXT NOT NULL,
                 played_at INTEGER NOT NULL
             );",
        )?;
        // v1 → v2: アルバムの収録順 (track_no) を足す。次のフォルダ読み込みで埋まる
        let has_track_no = conn.prepare("SELECT track_no FROM tracks LIMIT 0").is_ok();
        if !has_track_no {
            conn.execute_batch("ALTER TABLE tracks ADD COLUMN track_no INTEGER;")?;
        }
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(Self { conn })
    }

    pub fn folders(&self) -> Result<Vec<Folder>> {
        let mut st = self.conn.prepare("SELECT path, recursive FROM folders ORDER BY path")?;
        let rows = st.query_map([], |r| Ok(Folder { path: PathBuf::from(r.get::<_, String>(0)?), recursive: r.get::<_, i64>(1)? != 0 }))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn add_folder(&self, path: &Path, recursive: bool) -> Result<()> {
        self.conn.execute(
            "INSERT INTO folders(path, recursive) VALUES(?1, ?2) ON CONFLICT(path) DO UPDATE SET recursive = ?2",
            params![path_key(path), recursive as i64],
        )?;
        Ok(())
    }

    /// フォルダの登録を外し、そのフォルダから読み込んだ曲もライブラリから外す (ファイルは消さない)。
    pub fn remove_folder(&self, path: &Path) -> Result<()> {
        let key = path_key(path);
        self.conn.execute("DELETE FROM folders WHERE path = ?1", params![key])?;
        self.conn.execute("DELETE FROM tracks WHERE folder = ?1", params![key])?;
        Ok(())
    }

    pub fn set_all_recursive(&self, recursive: bool) -> Result<()> {
        self.conn.execute("UPDATE folders SET recursive = ?1", params![recursive as i64])?;
        Ok(())
    }

    /// 表示する曲 (登録解除したものを除く) をすべて読む。
    pub fn tracks(&self) -> Result<Vec<LibraryTrack>> {
        let mut st = self.conn.prepare(
            "SELECT path, title, artist, album, duration, format, lyrics, lyric_lines, subdir, analysis,
                    added_at, last_played, play_count, mtime, size, track_no
             FROM tracks WHERE hidden = 0
             ORDER BY lower(subdir), lower(title), path",
        )?;
        let rows = st.query_map([], |r| {
            Ok(LibraryTrack {
                path: PathBuf::from(r.get::<_, String>(0)?),
                title: r.get(1)?,
                artist: r.get(2)?,
                album: r.get(3)?,
                duration: r.get(4)?,
                format: r.get(5)?,
                lyrics: LyricsKind::parse(&r.get::<_, String>(6)?),
                lyric_lines: r.get::<_, i64>(7)? as usize,
                subdir: r.get(8)?,
                analysis: AnalysisState::parse(&r.get::<_, String>(9)?),
                added_at: r.get(10)?,
                last_played: r.get(11)?,
                play_count: r.get::<_, i64>(12)? as u32,
                mtime: r.get(13)?,
                size: r.get(14)?,
                track_no: r.get::<_, Option<i64>>(15)?.and_then(|n| u32::try_from(n).ok()),
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// フォルダのスキャン結果を反映する。
    /// - 既にある曲はタグを更新し、登録日時・再生履歴・解析状態は残す (ファイルが変わっていたら未解析に戻す)
    /// - スキャンで見つからなかった曲はライブラリから外す
    /// - 新しい曲は、解析キャッシュがあれば解析済みとして登録する
    pub fn apply_scan(&mut self, folder: &Path, scanned: &[LibraryTrack], has_cache: impl Fn(&Path) -> bool) -> Result<()> {
        let folder_key = path_key(folder);
        let tx = self.conn.transaction()?;
        {
            let mut existing = tx.prepare("SELECT path, mtime, size FROM tracks WHERE folder = ?1")?;
            let old: Vec<(String, i64, i64)> =
                existing.query_map(params![folder_key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.filter_map(|r| r.ok()).collect();
            let seen: HashSet<String> = scanned.iter().map(|t| path_key(&t.path)).collect();
            for (p, _, _) in &old {
                if !seen.contains(p) {
                    tx.execute("DELETE FROM tracks WHERE path = ?1", params![p])?;
                }
            }
            let mut upsert = tx.prepare(
                "INSERT INTO tracks(path, folder, title, artist, album, duration, format, lyrics, lyric_lines, subdir,
                                    mtime, size, analysis, added_at, track_no)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                 ON CONFLICT(path) DO UPDATE SET
                    folder = ?2, title = ?3, artist = ?4, album = ?5, duration = ?6, format = ?7, lyrics = ?8,
                    lyric_lines = ?9, subdir = ?10, mtime = ?11, size = ?12, track_no = ?15,
                    analysis = CASE WHEN tracks.mtime != ?11 OR tracks.size != ?12 THEN 'not_analyzed' ELSE tracks.analysis END",
            )?;
            for t in scanned {
                let analysis = if has_cache(&t.path) {
                    if t.lyrics.has_lyrics() { AnalysisState::Completed } else { AnalysisState::LyricsMissing }
                } else {
                    AnalysisState::NotAnalyzed
                };
                upsert.execute(params![
                    path_key(&t.path),
                    folder_key,
                    t.title,
                    t.artist,
                    t.album,
                    t.duration,
                    t.format,
                    t.lyrics.key(),
                    t.lyric_lines as i64,
                    t.subdir,
                    t.mtime,
                    t.size,
                    analysis.key(),
                    t.added_at,
                    t.track_no,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// フォルダに属さない単独の曲を追加する (登録解除済みなら戻す)。
    pub fn add_track(&self, t: &LibraryTrack) -> Result<()> {
        self.conn.execute(
            "INSERT INTO tracks(path, folder, title, artist, album, duration, format, lyrics, lyric_lines, subdir,
                                mtime, size, analysis, added_at, track_no)
             VALUES(?1, NULL, ?2, ?3, ?4, ?5, ?6, ?7, ?8, '', ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(path) DO UPDATE SET hidden = 0",
            params![
                path_key(&t.path),
                t.title,
                t.artist,
                t.album,
                t.duration,
                t.format,
                t.lyrics.key(),
                t.lyric_lines as i64,
                t.mtime,
                t.size,
                t.analysis.key(),
                t.added_at,
                t.track_no
            ],
        )?;
        Ok(())
    }

    /// ライブラリから外す。ファイルは消さない。フォルダの再スキャンでも戻らないよう印を付ける。
    pub fn hide_track(&self, path: &Path) -> Result<()> {
        self.conn.execute("UPDATE tracks SET hidden = 1 WHERE path = ?1", params![path_key(path)])?;
        Ok(())
    }

    pub fn set_analysis(&self, path: &Path, state: AnalysisState) -> Result<()> {
        if state == AnalysisState::Analyzing {
            return Ok(());
        }
        self.conn.execute("UPDATE tracks SET analysis = ?2 WHERE path = ?1", params![path_key(path), state.key()])?;
        Ok(())
    }

    pub fn record_play(&self, path: &Path) -> Result<()> {
        let now = now_unix();
        let key = path_key(path);
        self.conn.execute(
            "UPDATE tracks SET last_played = ?2, play_count = play_count + 1 WHERE path = ?1",
            params![key, now],
        )?;
        self.conn.execute("INSERT INTO history(path, played_at) VALUES(?1, ?2)", params![key, now])?;
        // 履歴は直近 500 件だけ残す
        self.conn.execute(
            "DELETE FROM history WHERE id NOT IN (SELECT id FROM history ORDER BY id DESC LIMIT 500)",
            [],
        )?;
        Ok(())
    }

    /// 直近に再生した曲 (重複なし、新しい順)。
    pub fn recent(&self, limit: usize) -> Result<Vec<PathBuf>> {
        let mut st = self.conn.prepare(
            "SELECT path FROM history GROUP BY path ORDER BY max(id) DESC LIMIT ?1",
        )?;
        let rows = st.query_map(params![limit as i64], |r| r.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok()).map(PathBuf::from).collect())
    }

    #[cfg(test)]
    pub fn track_count(&self) -> Result<usize> {
        let n: i64 = self.conn.query_row("SELECT count(*) FROM tracks WHERE hidden = 0", [], |r| r.get(0))?;
        Ok(n as usize)
    }
}

/// DB のキーにするパス文字列 (Windows の区切り文字のまま保存する)。
fn path_key(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(path: &str, lyrics: LyricsKind) -> LibraryTrack {
        LibraryTrack {
            track_no: None,
            path: PathBuf::from(path),
            title: path.rsplit('/').next().unwrap().into(),
            artist: "A".into(),
            album: String::new(),
            duration: Some(120.0),
            format: "MP3".into(),
            lyrics,
            lyric_lines: 0,
            subdir: String::new(),
            analysis: AnalysisState::NotAnalyzed,
            added_at: 100,
            last_played: None,
            play_count: 0,
            mtime: 1,
            size: 10,
        }
    }

    /// v1 (track_no 列なし) の DB を開くと列が足され、曲の収録順を保存・読み出せる。
    #[test]
    fn migrates_v1_and_keeps_track_no() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE tracks (path TEXT PRIMARY KEY, folder TEXT, title TEXT NOT NULL, artist TEXT NOT NULL, album TEXT NOT NULL,
                 duration REAL, format TEXT NOT NULL, lyrics TEXT NOT NULL, lyric_lines INTEGER NOT NULL, subdir TEXT NOT NULL,
                 mtime INTEGER NOT NULL, size INTEGER NOT NULL, analysis TEXT NOT NULL DEFAULT 'not_analyzed',
                 added_at INTEGER NOT NULL, last_played INTEGER, play_count INTEGER NOT NULL DEFAULT 0, hidden INTEGER NOT NULL DEFAULT 0);
             INSERT INTO tracks(path, title, artist, album, format, lyrics, lyric_lines, subdir, mtime, size, added_at)
                 VALUES('/old.mp3', 'Old', 'A', 'Alb', 'MP3', 'none', 0, '', 0, 0, 0);",
        )
        .unwrap();
        let db = LibraryDb::init(conn).unwrap();
        assert_eq!(db.tracks().unwrap()[0].track_no, None);
        let mut t = track("/Music/02 b.mp3", LyricsKind::None);
        t.track_no = Some(1002);
        db.add_track(&t).unwrap();
        let got = db.tracks().unwrap().into_iter().find(|x| x.title == t.title).unwrap();
        assert_eq!(got.track_no, Some(1002));
    }

    #[test]
    fn scan_upsert_keeps_history_and_resets_changed_files() {
        let mut db = LibraryDb::open_in_memory().unwrap();
        let folder = Path::new("/music");
        db.add_folder(folder, true).unwrap();
        let a = track("/music/a.mp3", LyricsKind::Lrc);
        let b = track("/music/b.mp3", LyricsKind::None);
        db.apply_scan(folder, &[a.clone(), b.clone()], |p| p.ends_with("a.mp3")).unwrap();
        let ts = db.tracks().unwrap();
        assert_eq!(ts.len(), 2);
        assert_eq!(ts.iter().find(|t| t.path == a.path).unwrap().analysis, AnalysisState::Completed);
        assert_eq!(ts.iter().find(|t| t.path == b.path).unwrap().analysis, AnalysisState::NotAnalyzed);

        db.record_play(&a.path).unwrap();
        db.set_analysis(&b.path, AnalysisState::LyricsMissing).unwrap();

        // a のファイルが変わり、b が消えた
        let mut a2 = a.clone();
        a2.mtime = 2;
        db.apply_scan(folder, &[a2], |_| false).unwrap();
        let ts = db.tracks().unwrap();
        assert_eq!(ts.len(), 1);
        assert_eq!(ts[0].analysis, AnalysisState::NotAnalyzed);
        assert_eq!(ts[0].play_count, 1);
        assert_eq!(db.recent(10).unwrap(), vec![a.path.clone()]);
    }

    #[test]
    fn hidden_tracks_stay_hidden_after_rescan() {
        let mut db = LibraryDb::open_in_memory().unwrap();
        let folder = Path::new("/music");
        let a = track("/music/a.mp3", LyricsKind::Lrc);
        db.apply_scan(folder, std::slice::from_ref(&a), |_| false).unwrap();
        db.hide_track(&a.path).unwrap();
        db.apply_scan(folder, std::slice::from_ref(&a), |_| false).unwrap();
        assert!(db.tracks().unwrap().is_empty());
        // 手動で追加し直すと戻る
        db.add_track(&a).unwrap();
        assert_eq!(db.tracks().unwrap().len(), 1);
    }

    #[test]
    fn remove_folder_drops_its_tracks() {
        let mut db = LibraryDb::open_in_memory().unwrap();
        let folder = Path::new("/music");
        db.add_folder(folder, true).unwrap();
        db.apply_scan(folder, &[track("/music/a.mp3", LyricsKind::None)], |_| false).unwrap();
        db.remove_folder(folder).unwrap();
        assert!(db.folders().unwrap().is_empty());
        assert_eq!(db.track_count().unwrap(), 0);
    }
}
