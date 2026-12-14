//! 設定ファイル (`%APPDATA%\Lucid\config.json`)。
//!
//! 無ければ既定値で作るので、利用者はそれを書き換えればよい。読めない・壊れているときは既定値で動く。
//! ```json
//! {
//!   "llm": { "enabled": true, "endpoint": null, "model": null, "timeout_secs": 180, "batch": 8 },
//!   "visual": { "mode": "cyberwire", "theme": "cyberpunk", "fx": "normal" }
//! }
//! ```

use lucid_core::lyrics::llm::LlmConfig;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// 描画モード・カラーテーマ・ポストエフェクト強度の保存設定。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VisualConfig {
    /// "cyberwire" | "cybergrid" | "aurora"
    pub mode: String,
    /// "cyberpunk" | "neontokyo" | "netrunner" | "original"
    pub theme: String,
    /// "normal" | "overdrive" | "minimal"
    pub fx: String,
}

impl Default for VisualConfig {
    fn default() -> Self {
        Self { mode: "cyberwire".into(), theme: "cyberpunk".into(), fx: "normal".into() }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// ローカル LLM による歌詞解析
    pub llm: LlmConfig,
    /// 表示モード・カラーテーマ・ポストエフェクト設定
    pub visual: VisualConfig,
}

pub fn path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("Lucid").join("config.json"))
}

pub fn load() -> Config {
    let Some(p) = path() else { return Config::default() };
    match std::fs::read(&p) {
        Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
        Err(_) => {
            let c = Config::default();
            save(&c);
            c
        }
    }
}

/// 表示設定だけを書き戻す。ファイルの他の項目は、ファイルにある値のまま残す
/// (起動オプション `--llm-model` などの一時的な上書きを保存しないため)。
/// ファイルが壊れていて読めないときは、利用者の書いた内容を消さないよう何もしない。
pub fn save_visual(v: &VisualConfig) {
    let Some(p) = path() else { return };
    let mut c = match std::fs::read(&p) {
        Ok(b) => match serde_json::from_slice::<Config>(&b) {
            Ok(c) => c,
            Err(_) => return,
        },
        Err(_) => Config::default(),
    };
    c.visual = v.clone();
    save(&c);
}

pub fn save(c: &Config) {
    let Some(p) = path() else { return };
    if let (Some(dir), Ok(json)) = (p.parent(), serde_json::to_string_pretty(c)) {
        let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&p, json));
    }
}
