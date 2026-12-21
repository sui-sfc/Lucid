//! `App`: 動画書き出しの開始と進み具合の確認。

use crate::*;

impl App {
    // ───────────── 動画の書き出し ─────────────

    pub(crate) fn song_title(&self, s: &Song) -> String {
        let t = self.tracks.iter().find(|t| t.path == s.path).map(|t| t.title.clone()).filter(|t| !t.is_empty());
        t.or_else(|| s.score.meta.title.clone()).unwrap_or_else(|| file_stem(&s.path).to_string())
    }

    /// 読み込んである曲の書き出しダイアログを開く。
    pub(crate) fn open_export_dialog(&mut self) {
        let Some(s) = &self.song else { return };
        let (path, title) = (s.path.clone(), self.song_title(s));
        if let Some(g) = self.gui.as_mut() {
            g.open_export(path, title, self.cfg.export.clone());
        }
    }

    pub(crate) fn request_export(&mut self, path: PathBuf) {
        if self.export_job.is_some() {
            self.ui.notify(tr("ほかの曲を書き出し中です"));
            return;
        }
        if self.song.as_ref().is_some_and(|s| s.path == path) {
            self.open_export_dialog();
        } else {
            // 曲を (一時停止で) 読み込んでから開く
            self.pending_export = Some(path.clone());
            self.start_paused = true;
            self.open(path, false);
        }
    }

    pub(crate) fn start_export(&mut self, path: PathBuf, settings: config::ExportConfig) {
        self.cfg.export = settings.clone();
        config::save_export(&self.cfg.export);
        let (Some(s), Some(r)) = (self.song.as_ref().filter(|s| s.path == path), self.renderer.as_ref()) else {
            self.ui.notify(tr("曲が読み込まれていないので書き出せません"));
            return;
        };
        let title = self.song_title(s);
        let safe: String = title.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) || c.is_control() { '_' } else { c }).collect();
        let dir = settings.dir.clone().filter(|d| d.is_dir()).or_else(dirs::video_dir).or_else(|| path.parent().map(Path::to_path_buf));
        let mut dlg = rfd::FileDialog::new().set_title(tr("動画の保存先")).add_filter("MP4", &["mp4"]).set_file_name(format!("{safe}.mp4"));
        if let Some(d) = dir {
            dlg = dlg.set_directory(d);
        }
        let Some(mut out) = dlg.save_file() else { return };
        if out.extension().is_none() {
            out.set_extension("mp4");
        }
        self.cfg.export.dir = out.parent().map(Path::to_path_buf);
        config::save_export(&self.cfg.export);
        let look = export::Look {
            mode: self.mode,
            theme: self.theme,
            fx: self.fx_level,
            scene_settings: self.visual.scene_settings,
            wire_user: self.visual.wire_user,
            bloom: self.visual.bloom_scale,
            scene_scale: self.cfg.visual.scene_scale(),
            motion_scale: self.motion.scale(),
            scan_lyrics: self.cfg.visual.scan_lyrics,
            scan_route: self.cfg.visual.scan_route,
            scan_hud: self.cfg.visual.scan_hud,
            show_next_lyric: self.cfg.visual.show_next_lyric,
            lyrics_center: self.cfg.stage.lyrics_position == "center",
            lyric_kinetic: self.lyric_kinetic,
        };
        let req = export::Request {
            samples: s.samples.clone(),
            channels: s.channels,
            sample_rate: s.sample_rate,
            score: s.score.clone(),
            title,
            art: self.city_art.clone(),
            look,
            settings: self.cfg.export.clone(),
            out,
        };
        let (device, queue) = r.gpu();
        self.export_job = Some(export::start(device, queue, req));
    }

    /// 書き出しが終わったら知らせる。
    pub(crate) fn poll_export(&mut self) {
        let Some(job) = &self.export_job else { return };
        let msg = match job.poll() {
            export::JobState::Running => return,
            export::JobState::Done => trf!("動画を書き出しました: {}", job.out.display()),
            export::JobState::Cancelled => tr("動画の書き出しを中止しました").into(),
            export::JobState::Failed(e) => trf!("動画を書き出せませんでした: {}", e),
        };
        self.ui.notify(msg);
        self.export_job = None;
    }

}
