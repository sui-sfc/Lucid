//! 表示言語の切り替え (要件定義書 8.8 General › Language)。
//!
//! 画面の文字列は日本語で書き、`tr("日本語")` / `trf!("日本語 {}", x)` で包む。
//! English のときは下の対応表 (`en.rs`) から英語を引き、無ければ日本語のまま出す。
//! 対応表の抜けはテスト (`every_key_is_translated`) で見つける。

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

#[path = "i18n_en.rs"]
mod en;

static ENGLISH: AtomicBool = AtomicBool::new(false);

/// 設定値 ("auto" | "ja" | "en") から言語を決める。auto は OS の表示言語が日本語なら日本語、それ以外は英語。
pub fn set_language(setting: &str) {
    let en = match setting {
        "ja" => false,
        "en" => true,
        _ => !sys_locale::get_locale().is_some_and(|l| l.to_ascii_lowercase().starts_with("ja")),
    };
    ENGLISH.store(en, Ordering::Relaxed);
}

pub fn is_english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

fn table() -> &'static HashMap<&'static str, &'static str> {
    static T: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    T.get_or_init(|| en::EN.iter().copied().collect())
}

/// 日本語の文字列を今の言語にする。
pub fn tr(ja: &str) -> &str {
    if !is_english() {
        return ja;
    }
    table().get(ja).copied().unwrap_or(ja)
}

/// `{}` を順に `args` で置き換える (訳した後に置き換えるので、語順の違う言語でも `{}` の数が合えばよい)。
pub fn format(ja: &str, args: &[&dyn Display]) -> String {
    let pat = tr(ja);
    let mut out = String::with_capacity(pat.len() + 16);
    let mut it = args.iter();
    let mut rest = pat;
    while let Some(i) = rest.find("{}") {
        out.push_str(&rest[..i]);
        if let Some(a) = it.next() {
            out.push_str(&a.to_string());
        }
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}

/// `trf!("日本語 {}", x)`: 訳してから `{}` に値を入れる。
#[macro_export]
macro_rules! trf {
    ($k:literal $(, $a:expr)* $(,)?) => {
        $crate::i18n::format($k, &[$(&$a as &dyn ::std::fmt::Display),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ソースの `tr("…")` / `trf!("…"` の日本語がすべて対応表にあり、`{}` の数も合っていること。
    #[test]
    fn every_key_is_translated() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let re_key = |src: &str| -> Vec<String> {
            let mut keys = Vec::new();
            for pat in ["tr(\"", "trf!(\""] {
                let mut s = src;
                while let Some(i) = s.find(pat) {
                    let body = &s[i + pat.len()..];
                    let mut end = 0;
                    let b = body.as_bytes();
                    while end < b.len() && !(b[end] == b'"' && (end == 0 || b[end - 1] != b'\\')) {
                        end += 1;
                    }
                    keys.push(body[..end].replace("\\n", "\n").replace("\\\"", "\""));
                    s = &body[end..];
                }
            }
            keys
        };
        let mut missing = Vec::new();
        // 画面の文言を持つファイル (分割した gui/ と app/ の下も全部)
        let mut files: Vec<String> = ["gui.rs", "main.rs", "library.rs", "loader.rs"].map(String::from).to_vec();
        for sub in ["gui", "app"] {
            for e in std::fs::read_dir(dir.join(sub)).unwrap() {
                files.push(format!("{sub}/{}", e.unwrap().file_name().to_string_lossy()));
            }
        }
        for f in &files {
            let src = std::fs::read_to_string(dir.join(f)).unwrap();
            for k in re_key(&src) {
                match table().get(k.as_str()) {
                    None => missing.push(format!("{f}: {k:?}")),
                    Some(v) if v.matches("{}").count() != k.matches("{}").count() => missing.push(format!("{f}: {{}} の数が違う {k:?}")),
                    _ => {}
                }
            }
        }
        for extra in en::EXTRA_KEYS {
            assert!(table().contains_key(extra), "{extra}");
        }
        assert!(missing.is_empty(), "訳がありません:\n{}", missing.join("\n"));
    }

    #[test]
    fn formats_in_order() {
        ENGLISH.store(true, Ordering::Relaxed);
        assert_eq!(format("{} 曲", &[&3]), "3 tracks");
        ENGLISH.store(false, Ordering::Relaxed);
        assert_eq!(format("{} 曲", &[&3]), "3 曲");
    }
}
