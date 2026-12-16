//! API キーなどの秘密情報の保存先。
//!
//! Windows では資格情報マネージャー (Credential Manager) に保存し、設定ファイルには書かない
//! (要件定義書 13 章)。それ以外の OS (開発用) では保存せず、起動中のメモリにだけ持つ。

use anyhow::Result;

/// 資格情報マネージャー上のユーザー名 (サービス名は "Lucid")
const LLM_API_KEY: &str = "llm-api-key";

/// LLM の API キーを読み出す。無ければ `None`。
pub fn load_llm_api_key() -> Option<String> {
    imp::load(LLM_API_KEY)
}

/// LLM の API キーを保存する。空文字列か `None` なら削除する。
pub fn store_llm_api_key(key: Option<&str>) -> Result<()> {
    match key.map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => imp::store(LLM_API_KEY, k),
        None => imp::delete(LLM_API_KEY),
    }
}

/// 安全な保存先があるか (無い環境では設定ファイルからの移行を行わない)。
pub fn is_supported() -> bool {
    cfg!(windows)
}

#[cfg(windows)]
mod imp {
    use anyhow::{Context, Result};
    use keyring_core::{Entry, Error};
    use std::sync::Once;

    const SERVICE: &str = "Lucid";

    fn entry(user: &str) -> Result<Entry> {
        static INIT: Once = Once::new();
        INIT.call_once(|| match windows_native_keyring_store::Store::new() {
            Ok(store) => keyring_core::set_default_store(store),
            Err(e) => eprintln!("資格情報マネージャーを開けません: {e}"),
        });
        Entry::new(SERVICE, user).context("資格情報マネージャーの項目を作れません")
    }

    pub fn load(user: &str) -> Option<String> {
        match entry(user).ok()?.get_password() {
            Ok(k) => Some(k),
            Err(Error::NoEntry) => None,
            Err(e) => {
                eprintln!("資格情報マネージャーから読めません: {e}");
                None
            }
        }
    }

    pub fn store(user: &str, value: &str) -> Result<()> {
        entry(user)?.set_password(value).context("資格情報マネージャーに保存できません")
    }

    pub fn delete(user: &str) -> Result<()> {
        match entry(user)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(e) => Err(e).context("資格情報マネージャーから削除できません"),
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use anyhow::Result;
    use std::collections::HashMap;
    use std::sync::Mutex;

    // 開発用: プロセスのメモリにだけ持つ (ディスクには書かない)
    static MEM: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

    pub fn load(user: &str) -> Option<String> {
        MEM.lock().ok()?.as_ref()?.get(user).cloned()
    }

    pub fn store(user: &str, value: &str) -> Result<()> {
        if let Ok(mut m) = MEM.lock() {
            m.get_or_insert_with(HashMap::new).insert(user.into(), value.into());
        }
        Ok(())
    }

    pub fn delete(user: &str) -> Result<()> {
        if let Ok(mut m) = MEM.lock()
            && let Some(m) = m.as_mut()
        {
            m.remove(user);
        }
        Ok(())
    }
}

// Windows では本物の資格情報マネージャーに触れてしまうので、テストはメモリ版だけで行う
#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_empty_key_deletes() {
        store_llm_api_key(Some("sk-test")).unwrap();
        assert_eq!(load_llm_api_key().as_deref(), Some("sk-test"));
        store_llm_api_key(Some("  ")).unwrap();
        assert_eq!(load_llm_api_key(), None);
    }
}
