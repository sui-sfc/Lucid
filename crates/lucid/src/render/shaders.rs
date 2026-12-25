//! シェーダー (WGSL) の読み込みと、開発ビルドでのホットリロード。
//!
//! - リリースビルド: exe に埋め込んだ WGSL だけを使う (ファイルは読まず、見張りもしない)
//! - 開発ビルド (`debug_assertions`): `crates/lucid/src/shaders/*.wgsl` と lucid-city の `city.wgsl` を見張り、
//!   保存されたら描画パイプラインを作り直す。アプリの再起動も、曲の位置の戻し直しも要らない。
//!   文法の誤りなどで作れないときは前のシェーダーのまま描き続け、エラーをコンソールに出す
//!   (画面には短い通知。`Renderer::take_shader_reload`)

#[cfg(debug_assertions)]
use super::*;
use std::borrow::Cow;

/// 本体のシェーダー (ファイル名, exe に埋め込んだ中身)。`pipelines.rs` が名前で引く
const EMBEDDED: [(&str, &str); 10] = [
    ("scene.wgsl", include_str!("../shaders/scene.wgsl")),
    ("background.wgsl", include_str!("../shaders/background.wgsl")),
    ("ring.wgsl", include_str!("../shaders/ring.wgsl")),
    ("foreground.wgsl", include_str!("../shaders/foreground.wgsl")),
    ("composite.wgsl", include_str!("../shaders/composite.wgsl")),
    ("particles.wgsl", include_str!("../shaders/particles.wgsl")),
    ("wire.wgsl", include_str!("../shaders/wire.wgsl")),
    ("ui.wgsl", include_str!("../shaders/ui.wgsl")),
    ("bloom.wgsl", include_str!("../shaders/bloom.wgsl")),
    ("post.wgsl", include_str!("../shaders/post.wgsl")),
];

/// シェーダーの中身。`from_disk` なら (開発ビルドだけ) ディスクの最新を読み、読めなければ埋め込みを使う
pub(super) fn source(name: &str, from_disk: bool) -> Cow<'static, str> {
    let embedded = EMBEDDED.iter().find(|(n, _)| *n == name).map(|(_, s)| *s).unwrap_or_else(|| panic!("未登録のシェーダー: {name}"));
    #[cfg(debug_assertions)]
    if from_disk && let Ok(s) = std::fs::read_to_string(dir().join(name)) {
        return Cow::Owned(s);
    }
    #[cfg(not(debug_assertions))]
    let _ = from_disk;
    Cow::Borrowed(embedded)
}

/// 本体のシェーダーのフォルダ (開発ビルドだけ使う。exe をほかの PC で動かすと無いので、そのときは埋め込みを使う)
#[cfg(debug_assertions)]
fn dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/shaders")
}

/// lucid-city の city.wgsl (開発ビルドだけ使う)
#[cfg(debug_assertions)]
pub(super) fn city_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../lucid-city/src/shaders/city.wgsl")
}

/// シェーダーのファイルを見張り、保存されたものを知らせる (開発ビルドだけ)
#[cfg(debug_assertions)]
pub(super) struct ShaderWatcher {
    /// (ファイル, 最後に見た更新時刻)
    files: Vec<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    last_check: std::time::Instant,
}

#[cfg(debug_assertions)]
impl ShaderWatcher {
    pub(super) fn new() -> Self {
        let mut files: Vec<std::path::PathBuf> = EMBEDDED.iter().map(|(n, _)| dir().join(n)).collect();
        files.push(city_path());
        Self::with_files(files)
    }

    fn with_files(files: Vec<std::path::PathBuf>) -> Self {
        let files = files.into_iter().map(|p| (p.clone(), mtime(&p))).collect();
        Self { files, last_check: std::time::Instant::now() }
    }

    /// 前に調べてから保存されたファイルの名前 (調べるのは 0.3 秒に 1 回まで。消えたファイルは数えない)
    pub(super) fn changed(&mut self) -> Vec<String> {
        if self.last_check.elapsed() < std::time::Duration::from_millis(300) {
            return Vec::new();
        }
        self.last_check = std::time::Instant::now();
        let mut out = Vec::new();
        for (path, seen) in &mut self.files {
            let now = mtime(path);
            if now != *seen {
                *seen = now;
                if now.is_some()
                    && let Some(name) = path.file_name()
                {
                    out.push(name.to_string_lossy().into_owned());
                }
            }
        }
        out
    }
}

#[cfg(debug_assertions)]
fn mtime(p: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// シェーダーを読み直した結果 (画面の通知用)
#[cfg(debug_assertions)]
pub enum ShaderReload {
    /// 読み直したファイルの名前 (カンマ区切り)
    Done(String),
    /// 作れなかったファイルの名前 (前のまま描いている。エラーの全文はコンソールに出してある)
    Failed(String),
}

#[cfg(debug_assertions)]
impl Renderer {
    /// 保存されたシェーダーがあれば読み直す (毎フレーム呼ぶ。調べるのは 0.3 秒に 1 回)
    pub(super) fn hot_reload_shaders(&mut self) {
        let names = self.shader_watch.changed();
        if names.is_empty() {
            return;
        }
        let list = names.join(", ");
        let mut errors = Vec::new();
        if names.iter().any(|n| n != "city.wgsl") {
            match Pipelines::reload(&self.core.device, &self.core.layouts) {
                Ok(p) => self.core.pipes = p,
                Err(e) => errors.push(e),
            }
        }
        if names.iter().any(|n| n == "city.wgsl") {
            match std::fs::read_to_string(city_path()) {
                Ok(src) => {
                    if let Err(e) = self.core.city.reload_shader(&self.core.device, &src) {
                        errors.push(e);
                    }
                }
                Err(e) => errors.push(format!("city.wgsl を読めません: {e}")),
            }
        }
        self.shader_reload = Some(if errors.is_empty() {
            eprintln!("シェーダーを読み直しました: {list}");
            ShaderReload::Done(list)
        } else {
            for e in &errors {
                eprintln!("シェーダーに誤りがあります (前のシェーダーのまま描きます):\n{e}");
            }
            ShaderReload::Failed(list)
        });
    }

    /// 前のフレームから後にシェーダーを読み直した結果 (一度だけ返す)
    pub fn take_shader_reload(&mut self) -> Option<ShaderReload> {
        self.shader_reload.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 埋め込みのシェーダーはどれも名前で引ける (リリースビルドでは埋め込みだけを使う)
    #[test]
    fn embedded_shaders_are_found_by_name() {
        for (name, body) in EMBEDDED {
            assert_eq!(source(name, false), body, "{name}");
            assert!(body.contains("fn "), "{name} が空");
        }
    }

    /// 開発ビルドではディスクの中身を読む (チェックアウトしたばかりなら埋め込みと同じ)
    #[cfg(debug_assertions)]
    #[test]
    fn dev_build_reads_shaders_from_disk() {
        for (name, _) in EMBEDDED {
            assert!(dir().join(name).exists(), "{name} がない");
        }
        assert!(city_path().exists());
        assert_eq!(source("post.wgsl", true), std::fs::read_to_string(dir().join("post.wgsl")).unwrap());
    }

    /// 保存 (更新時刻が変わる) を拾い、変わっていないファイルは知らせない
    #[cfg(debug_assertions)]
    #[test]
    fn watcher_reports_saved_files_once() {
        let tmp = std::env::temp_dir().join(format!("lucid_shader_watch_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let (a, b) = (tmp.join("a.wgsl"), tmp.join("b.wgsl"));
        std::fs::write(&a, "fn a() {}").unwrap();
        std::fs::write(&b, "fn b() {}").unwrap();
        let mut w = ShaderWatcher::with_files(vec![a.clone(), b.clone()]);
        let back = |w: &mut ShaderWatcher| w.last_check -= std::time::Duration::from_secs(1);
        back(&mut w);
        assert!(w.changed().is_empty(), "保存していないのに知らせた");
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options().write(true).open(&a).unwrap().set_modified(later).unwrap();
        back(&mut w);
        assert_eq!(w.changed(), vec!["a.wgsl".to_string()]);
        back(&mut w);
        assert!(w.changed().is_empty(), "同じ保存を二度知らせた");
        // 調べるのは 0.3 秒に 1 回まで
        std::fs::File::options().write(true).open(&b).unwrap().set_modified(later).unwrap();
        assert!(w.changed().is_empty());
        back(&mut w);
        assert_eq!(w.changed(), vec!["b.wgsl".to_string()]);
        std::fs::remove_dir_all(&tmp).ok();
    }
}
