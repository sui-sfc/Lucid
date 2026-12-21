//! `App`: 曲の読み込みと再生、次の曲・前の曲。

use crate::*;

impl App {
    // ───────────── 再生 ─────────────

    /// 読み込み・解析をやめる (要件定義書 12.2)。裏のスレッドは次の段階に進まずに終わる。
    pub(crate) fn cancel_load(&mut self) {
        if !self.loading {
            return;
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.loading = false;
        self.pending_path = None;
        self.status = None;
        self.batch.set_paused(false);
    }

    pub(crate) fn open(&mut self, path: PathBuf, force: bool) {
        // 読み込み中に別の曲を選んだら、前の読み込みをやめて新しい曲を開く
        self.cancel_load();
        if let Some(s) = &self.song {
            s.source.set_playing(false);
        }
        self.song = None;
        self.loading = true;
        self.pending_path = Some(path.clone());
        self.status = Some(tr("解析の準備中…").into());
        self.llm_status = None;
        let my_gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.batch.set_paused(true);
        let proxy = self.proxy.clone();
        let llm = self.llm_enabled.then(|| self.llm_override.clone());
        let opts = LoadOptions { offline: self.offline, force, llm, send_music: self.cfg.ai.send_music, generation: self.generation.clone() };
        loader::spawn(path, opts, move |ev| {
            let _ = proxy.send_event(AppEvent::Load(my_gen, ev));
        });
    }

    pub(crate) fn on_loaded(&mut self, l: Loaded) {
        self.loading = false;
        if self.score_other.as_ref().is_some_and(|(p, _)| *p == l.path) {
            self.score_other = None;
        }
        self.batch.set_paused(false);
        self.pending_path = None;
        let source: Box<dyn AudioSource> = Box::new(LocalAudioSource::new(l.samples.clone(), l.channels, l.sample_rate, self.cfg.audio.output_device.as_deref()));
        // 記憶しているマスター音量を新しいトラックへ確実に引き継ぐ
        source.set_volume(self.effective_volume());
        source.seek(std::mem::take(&mut self.start_at));
        source.set_playing(!std::mem::take(&mut self.start_paused));
        self.visual.reset_for(&l.score);
        self.status = None;
        let has_lyrics = loader::score_has_lyrics(&l.score);
        self.set_analysis(&l.path, if has_lyrics { AnalysisState::Completed } else { AnalysisState::LyricsMissing });
        if let Some(db) = &self.db {
            let _ = db.record_play(&l.path);
            self.recent = db.recent(12).unwrap_or_default();
            if let Some(t) = self.tracks.iter_mut().find(|t| t.path == l.path) {
                t.play_count += 1;
                t.last_played = Some(library::now_unix());
            }
        }
        // アルバムアートは裏で読む (スキャン都市のサビで街に投影する)
        {
            let (tx, rx) = std::sync::mpsc::channel();
            let path = l.path.clone();
            std::thread::spawn(move || {
                let img = art::load_art(&path);
                let _ = tx.send((path, img));
            });
            self.city_art_rx = Some(rx);
            self.city_art = None;
            self.city_art_sent = false;
        }
        let open_export = self.pending_export.take_if(|p| *p == l.path).is_some();
        self.song = Some(Song {
            samples: l.samples,
            channels: l.channels,
            sample_rate: l.sample_rate,
            spectrum: RealtimeSpectrum::new(l.sample_rate as f32),
            source,
            score: l.score,
            path: l.path,
            from_cache: l.from_cache,
            was_playing: true,
        });
        self.last_input = Instant::now();
        if let Some(w) = &self.window {
            w.set_title(&self.title());
        }
        if open_export {
            self.open_export_dialog();
        }
    }

    pub(crate) fn current_path(&self) -> Option<&Path> {
        self.song.as_ref().map(|s| s.path.as_path()).or(self.pending_path.as_deref())
    }

    /// 前後の曲の候補。Library から再生したときはその表示順、そうでなければライブラリ全体。
    pub(crate) fn play_list(&self) -> Vec<PathBuf> {
        if !self.play_context.is_empty() {
            return self.play_context.clone();
        }
        self.tracks.iter().filter(|t| !self.filter_lyrics || t.lyrics.has_lyrics()).map(|t| t.path.clone()).collect()
    }

    pub(crate) fn play_adjacent(&mut self, step: isize, auto_triggered: bool) {
        // 次の曲はキューを優先する
        if step > 0 && !self.queue.is_empty() {
            let next = self.queue.remove(0);
            self.open(next, false);
            return;
        }
        let list = self.play_list();
        if list.is_empty() {
            return;
        }
        let cur_idx = self.current_path().and_then(|cp| list.iter().position(|p| p.as_path() == cp));
        let next_idx = if self.shuffle && list.len() > 1 {
            let mut pick = (self.next_rand() as usize) % list.len();
            if Some(pick) == cur_idx {
                pick = (pick + 1) % list.len();
            }
            Some(pick)
        } else {
            match cur_idx {
                Some(i) => {
                    let raw = i as isize + step;
                    if raw >= 0 && (raw as usize) < list.len() {
                        Some(raw as usize)
                    } else if !auto_triggered || self.repeat == RepeatMode::All {
                        Some(raw.rem_euclid(list.len() as isize) as usize)
                    } else {
                        None
                    }
                }
                None => Some(0),
            }
        };
        if let Some(idx) = next_idx {
            self.open(list[idx].clone(), false);
        }
    }

    pub(crate) fn next_rand(&mut self) -> u64 {
        self.rng_state ^= self.rng_state << 13;
        self.rng_state ^= self.rng_state >> 7;
        self.rng_state ^= self.rng_state << 17;
        self.rng_state
    }

}
