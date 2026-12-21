//! `App`: ライブラリのフォルダ追加・スキャン・一括解析。

use crate::*;

impl App {
    // ───────────── ライブラリ ─────────────

    pub(crate) fn reload_library(&mut self) {
        let Some(db) = &self.db else { return };
        match db.tracks() {
            Ok(t) => self.tracks = t,
            Err(e) => eprintln!("ライブラリを読めません: {e:#}"),
        }
        self.folders = db.folders().unwrap_or_default();
        self.recent = db.recent(12).unwrap_or_default();
        self.refresh_batch();
    }

    /// 未解析の曲を裏の解析に回す (設定でオフなら止める)。
    pub(crate) fn refresh_batch(&mut self) {
        if !self.background_analysis {
            self.batch.clear();
            return;
        }
        let todo: Vec<PathBuf> = self.tracks.iter().filter(|t| t.analysis == AnalysisState::NotAnalyzed).map(|t| t.path.clone()).collect();
        self.batch.set_queue(todo);
    }

    pub(crate) fn on_batch(&mut self, ev: batch::BatchEvent) {
        self.batch.on_event(&ev);
        if let batch::BatchEvent::Finished(path, state) = ev {
            // 再生中の読み込みが先に結果を書いていれば、そちらを残す
            if self.tracks.iter().any(|t| t.path == path && t.analysis == AnalysisState::NotAnalyzed) {
                self.set_analysis(&path, state);
            }
        }
    }

    pub(crate) fn scan_all(&mut self) {
        if self.folders.is_empty() {
            self.scan_error = None;
            return;
        }
        let folders = self.folders.clone();
        for f in folders {
            self.scan_folder(f.path, f.recursive);
        }
    }

    pub(crate) fn scan_folder(&mut self, folder: PathBuf, recursive: bool) {
        self.scans_in_flight += 1;
        self.scan_error = None;
        let proxy = self.proxy.clone();
        library::spawn_scan(folder, recursive, self.cfg.library.import_lyrics_only, Arc::new(AtomicU64::new(0)), move |res| {
            let _ = proxy.send_event(AppEvent::Library(res));
        });
    }

    pub(crate) fn on_scanned(&mut self, res: ScanResult) {
        self.scans_in_flight = self.scans_in_flight.saturating_sub(1);
        if let Some(e) = res.error {
            self.scan_error = Some(e);
            return;
        }
        let n = res.tracks.len();
        if let Some(db) = &mut self.db {
            if let Err(e) = db.apply_scan(&res.folder, &res.tracks, loader::has_cache) {
                self.scan_error = Some(trf!("ライブラリに保存できません: {}", format!("{:#}", e)));
            }
            self.reload_library();
        } else {
            // DB が無いときはメモリ上で差し替える
            self.tracks.retain(|t| !t.path.starts_with(&res.folder));
            self.tracks.extend(res.tracks);
            self.refresh_batch();
        }
        if self.scans_in_flight == 0 {
            self.ui.notify(trf!("ライブラリを更新しました ({} 曲)", self.tracks.len().max(n)));
        }
    }

    pub(crate) fn add_folder(&mut self, folder: PathBuf) {
        if let Some(db) = &self.db {
            let _ = db.add_folder(&folder, self.recursive);
            self.folders = db.folders().unwrap_or_default();
        } else if !self.folders.iter().any(|f| f.path == folder) {
            self.folders.push(Folder { path: folder.clone(), recursive: self.recursive });
        }
        self.scan_folder(folder, self.recursive);
        if self.ui.view != ViewMode::Stage {
            self.switch_view(ViewMode::Library);
        }
    }

    /// 単独のファイルをライブラリに登録する。
    pub(crate) fn add_file(&mut self, path: &Path) {
        if self.tracks.iter().any(|t| t.path == path) {
            return;
        }
        let t = library::read_single(path);
        match &self.db {
            Some(db) => {
                let _ = db.add_track(&t);
                self.reload_library();
            }
            None => self.tracks.push(t),
        }
    }

    pub(crate) fn set_analysis(&mut self, path: &Path, state: AnalysisState) {
        if let Some(t) = self.tracks.iter_mut().find(|t| t.path == path) {
            t.analysis = state;
        }
        if let Some(db) = &self.db {
            let _ = db.set_analysis(path, state);
        }
    }

    pub(crate) fn pick_folder_dialog(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title(tr("音楽フォルダを追加"));
        if let Some(dir) = self.folders.last().map(|f| f.path.clone())
            && dir.is_dir()
        {
            dlg = dlg.set_directory(dir);
        }
        if let Some(folder) = dlg.pick_folder() {
            self.add_folder(folder);
        }
    }

    pub(crate) fn open_dialog(&mut self) {
        let picked = rfd::FileDialog::new().add_filter(tr("音声ファイル"), &AUDIO_EXTS).set_title(tr("曲を開く")).pick_file();
        if let Some(p) = picked {
            self.add_file(&p);
            self.open(p, false);
        }
    }

    pub(crate) fn add_files_dialog(&mut self) {
        let Some(files) = rfd::FileDialog::new().add_filter(tr("音声ファイル"), &AUDIO_EXTS).set_title(tr("ライブラリに曲を追加")).pick_files() else {
            return;
        };
        for f in &files {
            self.add_file(f);
        }
        self.ui.notify(trf!("{} 曲を追加しました", files.len()));
    }

}
