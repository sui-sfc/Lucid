//! アルバムアートの読み込み。
//!
//! 埋め込みのジャケット画像、無ければ同じフォルダの `cover.jpg` / `folder.jpg` などを使う。
//! 読み込みと縮小は裏のスレッドで行い、画面に見えている曲だけを新しい順 (後入れ先出し) に処理する。
//! GPU に置く縮小画像は数に上限を設け、長く使っていないものから捨てる。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};

/// 縮小後の一辺 (px)。グリッドのカード (152pt) を高 DPI でも粗く見せない大きさ。
const THUMB: u32 = 256;
/// GPU に置いておく縮小画像の上限 (256×256×4 = 256KB/枚 → 約 75MB)。
const MAX_TEXTURES: usize = 300;
const FOLDER_IMAGES: [&str; 8] = ["cover", "folder", "front", "album", "Cover", "Folder", "Front", "Album"];

#[derive(Clone)]
pub struct ArtImage {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

/// 音声ファイルからアルバムアートを読み込み、縮小する。
pub fn load_art(path: &Path) -> Option<ArtImage> {
    let bytes = lucid_core::decode::probe_cover(path).or_else(|| folder_image(path))?;
    let img = image::load_from_memory(&bytes).ok()?;
    let thumb = img.thumbnail(THUMB, THUMB).to_rgba8();
    Some(ArtImage { size: [thumb.width() as usize, thumb.height() as usize], rgba: thumb.into_raw() })
}

fn folder_image(path: &Path) -> Option<Vec<u8>> {
    let dir = path.parent()?;
    for name in FOLDER_IMAGES {
        for ext in ["jpg", "jpeg", "png"] {
            let p = dir.join(format!("{name}.{ext}"));
            if p.is_file() {
                return std::fs::read(p).ok();
            }
        }
    }
    None
}

struct Queue {
    stack: Mutex<Vec<PathBuf>>,
    ready: Condvar,
}

enum Slot {
    Pending,
    Missing,
    Ready { tex: egui::TextureHandle, used: u64 },
}

/// 画面側のキャッシュ。`get` は見つからなければ読み込みを頼んで None を返す。
pub struct ArtCache {
    queue: Arc<Queue>,
    done: Receiver<(PathBuf, Option<ArtImage>)>,
    slots: HashMap<PathBuf, Slot>,
    frame: u64,
}

impl ArtCache {
    pub fn new() -> Self {
        let queue = Arc::new(Queue { stack: Mutex::new(Vec::new()), ready: Condvar::new() });
        let (send, done) = channel();
        let q = queue.clone();
        let _ = std::thread::Builder::new().name("album-art".into()).spawn(move || worker(q, send));
        Self { queue, done, slots: HashMap::new(), frame: 0 }
    }

    /// フレームの初めに呼ぶ。読み終わった画像を GPU へ送る。
    pub fn begin_frame(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        // 1 フレームで送る枚数を抑えて、スクロール中にカクつかないようにする
        for _ in 0..8 {
            let Ok((path, img)) = self.done.try_recv() else { break };
            let slot = match img {
                Some(img) => {
                    let color = egui::ColorImage::from_rgba_unmultiplied(img.size, &img.rgba);
                    let tex = ctx.load_texture(format!("art:{}", path.display()), color, egui::TextureOptions::LINEAR);
                    Slot::Ready { tex, used: self.frame }
                }
                None => Slot::Missing,
            };
            self.slots.insert(path, slot);
        }
        self.evict();
        // 見えなくなった曲の読み込み待ちは捨てる (次に見えたらまた頼む)
        if self.frame.is_multiple_of(30) {
            let mut stack = self.queue.stack.lock().unwrap();
            if stack.len() > 64 {
                let excess = stack.len() - 64;
                let drop: Vec<PathBuf> = stack.drain(..excess).collect();
                for p in drop {
                    self.slots.remove(&p);
                }
            }
        }
    }

    pub fn get(&mut self, path: &Path) -> Option<egui::TextureId> {
        match self.slots.get_mut(path) {
            Some(Slot::Ready { tex, used }) => {
                *used = self.frame;
                Some(tex.id())
            }
            Some(_) => None,
            None => {
                self.slots.insert(path.to_path_buf(), Slot::Pending);
                self.queue.stack.lock().unwrap().push(path.to_path_buf());
                self.queue.ready.notify_one();
                None
            }
        }
    }

    fn evict(&mut self) {
        let ready = self.slots.values().filter(|s| matches!(s, Slot::Ready { .. })).count();
        if ready <= MAX_TEXTURES {
            return;
        }
        let mut aged: Vec<(u64, PathBuf)> = self
            .slots
            .iter()
            .filter_map(|(p, s)| match s {
                Slot::Ready { used, .. } => Some((*used, p.clone())),
                _ => None,
            })
            .collect();
        aged.sort_unstable_by_key(|(u, _)| *u);
        for (_, p) in aged.into_iter().take(ready - MAX_TEXTURES) {
            self.slots.remove(&p);
        }
    }
}

fn worker(q: Arc<Queue>, send: Sender<(PathBuf, Option<ArtImage>)>) {
    loop {
        let path = {
            let mut stack = q.stack.lock().unwrap();
            loop {
                if let Some(p) = stack.pop() {
                    break p;
                }
                stack = q.ready.wait(stack).unwrap();
            }
        };
        let img = load_art(&path);
        if send.send((path, img)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_cover_is_used_and_shrunk() {
        let dir = std::env::temp_dir().join(format!("lucid-art-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = image::RgbImage::from_pixel(600, 400, image::Rgb([200, 40, 90]));
        img.save(dir.join("cover.png")).unwrap();
        // 音声として読めないファイルでも、フォルダの画像は拾う
        std::fs::write(dir.join("song.mp3"), b"not audio").unwrap();
        let art = load_art(&dir.join("song.mp3")).expect("cover.png should be found");
        assert_eq!(art.size, [256, 171]);
        assert_eq!(&art.rgba[..4], &[200, 40, 90, 255]);
        assert!(load_art(&dir.join("missing/song.mp3")).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// `LUCID_ART_DIR` のファイルすべてで埋め込み画像が読めるか (ffmpeg で作った確認用ファイル向け)。
    #[test]
    #[ignore]
    fn embedded_covers_in_dir() {
        let Ok(dir) = std::env::var("LUCID_ART_DIR") else { return };
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            let art = load_art(&p);
            println!("{}: {:?}", p.display(), art.as_ref().map(|a| (a.size, &a.rgba[..4])));
            assert!(art.is_some(), "{}", p.display());
        }
    }
}
