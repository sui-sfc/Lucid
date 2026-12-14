//! 設定ファイル (`%APPDATA%\Lucid\config.json`)。
//!
//! 無ければ既定値で作るので、利用者はそれを書き換えればよい。読めない・壊れているときは既定値で動く。
//! ```json
//! { "llm": { "enabled": true, "endpoint": null, "model": null, "timeout_secs": 180, "batch": 8 } }
//! ```

use lucid_core::lyrics::llm::LlmConfig;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// ローカル LLM による歌詞解析
    pub llm: LlmConfig,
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
            if let (Some(dir), Ok(json)) = (p.parent(), serde_json::to_string_pretty(&c)) {
                let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&p, json));
            }
            c
        }
    }
}
