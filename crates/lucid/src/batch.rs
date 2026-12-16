//! ライブラリの裏での一括解析 (要件定義書 10 章: 解析状態の管理)。
//!
//! 未解析の曲を 1 曲ずつ解析して Visual Score のキャッシュを作っておき、再生を待たせないようにする。
//! 解析は 1 スレッドで順に行い、再生する曲の読み込み中は止める (前面の読み込みを遅くしないため)。
//! LLM による歌詞の解析はここでは行わない (再生したときに裏で行う)。

use crate::library::AnalysisState;
use crate::loader;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub enum BatchEvent {
    Started(PathBuf),
    Finished(PathBuf, AnalysisState),
}

struct Shared {
    queue: Mutex<VecDeque<PathBuf>>,
    wake: Condvar,
    paused: AtomicBool,
    offline: AtomicBool,
    /// 今の曲の解析をやめる (次の段階に進まない)
    cancel: AtomicBool,
}

pub struct BatchAnalyzer {
    shared: Arc<Shared>,
    /// 今解析している曲 (画面の「解析中」表示用)
    current: Option<PathBuf>,
    done: usize,
    total: usize,
}

impl BatchAnalyzer {
    pub fn new(offline: bool, send: impl Fn(BatchEvent) + Send + 'static) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
            paused: AtomicBool::new(false),
            offline: AtomicBool::new(offline),
            cancel: AtomicBool::new(false),
        });
        let s = shared.clone();
        let _ = std::thread::Builder::new().name("batch-analysis".into()).spawn(move || worker(s, send));
        Self { shared, current: None, done: 0, total: 0 }
    }

    /// 解析待ちを入れ替える (既に入っているものは重ねない)。
    pub fn set_queue(&mut self, paths: Vec<PathBuf>) {
        let mut q = self.shared.queue.lock().unwrap();
        q.clear();
        q.extend(paths.into_iter().filter(|p| Some(p) != self.current.as_ref()));
        self.total = self.done + q.len() + usize::from(self.current.is_some());
        if q.is_empty() && self.current.is_none() {
            self.done = 0;
            self.total = 0;
        }
        self.shared.wake.notify_one();
    }

    /// 待っている曲を空にして、解析中の曲もやめる。
    pub fn clear(&mut self) {
        self.shared.cancel.store(true, Ordering::SeqCst);
        self.set_queue(Vec::new());
    }

    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.store(paused, Ordering::SeqCst);
        if !paused {
            self.shared.wake.notify_one();
        }
    }

    pub fn set_offline(&self, offline: bool) {
        self.shared.offline.store(offline, Ordering::SeqCst);
    }

    pub fn on_event(&mut self, ev: &BatchEvent) {
        match ev {
            BatchEvent::Started(p) => self.current = Some(p.clone()),
            BatchEvent::Finished(..) => {
                self.current = None;
                self.done += 1;
                if self.shared.queue.lock().unwrap().is_empty() {
                    self.done = 0;
                    self.total = 0;
                }
            }
        }
    }

    pub fn current(&self) -> Option<&std::path::Path> {
        self.current.as_deref()
    }

    /// (終わった数, 全体の数)。何もしていなければ None。
    pub fn progress(&self) -> Option<(usize, usize)> {
        (self.total > 0).then_some((self.done, self.total))
    }
}

fn worker(s: Arc<Shared>, send: impl Fn(BatchEvent)) {
    loop {
        let path = {
            let mut q = s.queue.lock().unwrap();
            loop {
                if !s.paused.load(Ordering::SeqCst)
                    && let Some(p) = q.pop_front()
                {
                    break p;
                }
                q = s.wake.wait_timeout(q, Duration::from_millis(500)).unwrap().0;
            }
        };
        s.cancel.store(false, Ordering::SeqCst);
        send(BatchEvent::Started(path.clone()));
        let alive = || !s.cancel.load(Ordering::SeqCst);
        let state = match loader::analyze_only(&path, s.offline.load(Ordering::SeqCst), &alive) {
            Ok(true) => AnalysisState::Completed,
            Ok(false) => AnalysisState::LyricsMissing,
            Err(_) if !alive() => AnalysisState::NotAnalyzed,
            Err(_) => AnalysisState::Failed,
        };
        send(BatchEvent::Finished(path, state));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// `LUCID_BATCH_DIR` の音声ファイルを裏で解析し、止める・再開する・結果が届くことを確かめる。
    /// (キャッシュを実際の保存先に書くので手動でだけ動かす)
    #[test]
    #[ignore]
    fn analyzes_queue_with_pause() {
        let Ok(dir) = std::env::var("LUCID_BATCH_DIR") else { return };
        let files: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
        let (tx, rx) = channel();
        let mut b = BatchAnalyzer::new(true, move |ev| tx.send(ev).unwrap());
        b.set_paused(true);
        b.set_queue(files.clone());
        assert!(rx.recv_timeout(Duration::from_millis(800)).is_err(), "止めている間は解析しない");
        b.set_paused(false);
        let mut finished = 0;
        while finished < files.len() {
            let ev = rx.recv_timeout(Duration::from_secs(60)).expect("解析が終わらない");
            if let BatchEvent::Finished(p, s) = &ev {
                println!("{} -> {:?}", p.display(), s);
                finished += 1;
            }
            b.on_event(&ev);
        }
        assert_eq!(b.progress(), None);
    }
}
