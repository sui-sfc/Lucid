//! ローカル LLM による歌詞解析 (任意)。
//!
//! LLM をアプリに組み込むのではなく、手元で動いている LLM サーバーに HTTP でつなぐ:
//! - Ollama            (既定 http://localhost:11434, ネイティブ API `/api/chat`)
//! - LM Studio         (既定 http://localhost:1234,  OpenAI 互換 API `/v1/chat/completions`)
//! - llama.cpp server  (既定 http://localhost:8080,  OpenAI 互換 API)
//!
//! どれも無料・登録不要でローカルだけで動く。見つからなければ何もせず、辞書ベースの解析結果がそのまま使われる。
//!
//! LLM には歌詞全体を見せたうえで、数行ずつ次の JSON を返させる:
//! 感情・強さ・人称・動き・情景の語・ワイヤーの絵コンテ (部品 1〜4 個、[`crate::sketch`])。
//! 返ってきた値は 1 つずつ検証し、知らない値は捨てる (小さいモデルの出力は崩れることがあるため)。

use super::lexicon::{self, Action, Emotion, Person, Tag};
use super::{EventKind, Highlight, HighlightKind, LineEvent, LyricsAnalysis, word_time};
use crate::score::{MusicFeatures, SectionKind};
use crate::semantics::SceneId;
use crate::sketch::{CustomGeom, Motion, Prim, Symmetry, WirePrim};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

mod parse;
mod prompt;
pub use parse::*;
use prompt::*;

/// LLM の設定。アプリでは `%APPDATA%\Lucid\config.json` の `"llm"` に書く。
/// ローカルサーバー (Ollama / LM Studio / llama.cpp) だけでなく、外部の OpenAI 互換 API
/// (友人の Qwen サーバー・OpenAI・Gemini・OpenRouter・DashScope・Groq 等) や Anthropic API にも対応。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LlmConfig {
    /// false なら LLM を使わない
    pub enabled: bool,
    /// サーバーまたは API の URL (例 "http://localhost:11434", "https://api.openai.com/v1")。空ならローカル既定ポートを順に探す
    pub endpoint: Option<String>,
    /// モデル名 (例 "qwen2.5:7b", "qwen3:32b", "gpt-4o-mini")。空ならサーバーにあるモデルから選ぶ
    pub model: Option<String>,
    /// 認証が必要な API 用のキー (Bearer / x-api-key)。空なら環境変数 (`LUCID_LLM_API_KEY` 等) も参照
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// 1 回の問い合わせの制限時間 (秒)
    pub timeout_secs: u64,
    /// 1 回の問い合わせで解析する行数
    pub batch: usize,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self { enabled: true, endpoint: None, model: None, api_key: None, timeout_secs: 180, batch: 8 }
    }
}

impl LlmConfig {
    /// 設定値または環境変数から有効な API キーを解決する。
    pub fn resolved_api_key(&self) -> Option<String> {
        if let Some(k) = self.api_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            return Some(k.to_string());
        }
        if let Ok(k) = std::env::var("LUCID_LLM_API_KEY") {
            let k = k.trim();
            if !k.is_empty() {
                return Some(k.to_string());
            }
        }
        let ep = self.endpoint.as_deref().unwrap_or("").to_ascii_lowercase();
        let env_name = if ep.contains("openai.com") {
            Some("OPENAI_API_KEY")
        } else if ep.contains("googleapis.com") {
            Some("GEMINI_API_KEY")
        } else if ep.contains("anthropic.com") {
            Some("ANTHROPIC_API_KEY")
        } else if ep.contains("openrouter.ai") {
            Some("OPENROUTER_API_KEY")
        } else if ep.contains("dashscope") {
            Some("DASHSCOPE_API_KEY")
        } else if ep.contains("groq.com") {
            Some("GROQ_API_KEY")
        } else if ep.contains("deepseek.com") {
            Some("DEEPSEEK_API_KEY")
        } else {
            None
        };
        env_name
            .and_then(|n| std::env::var(n).ok())
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }

    /// UI 表示用に API キーをマスクした文字列を返す (生のキーを画面に晒さない)。
    pub fn masked_api_key(&self) -> String {
        if let Some(k) = self.api_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            return mask_secret(k);
        }
        if self.resolved_api_key().is_some() {
            return "(ENV KEY)".into();
        }
        "(NONE)".into()
    }
}

pub fn mask_secret(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() >= 10 {
        let head: String = chars[..3].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}••••{tail}")
    } else if chars.len() >= 4 {
        let tail: String = chars[chars.len() - 2..].iter().collect();
        format!("••••{tail}")
    } else {
        "••••".into()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Api {
    /// Ollama のネイティブ API (JSON スキーマで出力を縛れる)
    Ollama,
    /// OpenAI 互換 API (LM Studio・llama.cpp・vLLM・OpenAI・Gemini・OpenRouter・DashScope 等)
    OpenAi,
    /// Anthropic Messages API (`x-api-key` + `/v1/messages`)
    Anthropic,
}

impl Api {
    pub fn label(self) -> &'static str {
        match self {
            Api::Ollama => "Ollama",
            Api::OpenAi => "OpenAI互換",
            Api::Anthropic => "Anthropic",
        }
    }
}

/// 接続できた LLM サーバー / API クライアント。
pub struct LlmClient {
    pub api: Api,
    pub base: String,
    pub model: String,
    api_key: Option<String>,
    agent: ureq::Agent,
}

/// LLM の 1 行分の解析結果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LlmLine {
    pub emotion: Option<Emotion>,
    pub intensity: Option<f32>,
    /// Some(None) = 人称なし、と LLM が明示した
    pub person: Option<Option<Person>>,
    pub actions: Vec<Action>,
    pub imagery: Vec<String>,
    /// 行の背景のシーン (未知の名前・"none" は None)
    pub scene: Option<SceneId>,
    pub wire: Vec<WirePrim>,
}

const DEFAULT_ENDPOINTS: [(&str, Api); 3] =
    [("http://localhost:11434", Api::Ollama), ("http://localhost:1234", Api::OpenAi), ("http://localhost:8080", Api::OpenAi)];

fn is_local_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let rest = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
        .unwrap_or(&lower);
    let host_port = rest.split('/').next().unwrap_or("");
    let host = if let Some(b) = host_port.strip_prefix('[') {
        b.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "0.0.0.0")
}

/// ユーザーが入力した URL (フルパス貼付も含む) を正規化し、試すべき API 候補を返す。
pub fn parse_endpoint(raw: &str, has_key: bool) -> (String, Vec<Api>) {
    let mut u = raw.trim().trim_end_matches('/').to_string();
    let lower = u.to_ascii_lowercase();
    if let Some(prefix) = lower.strip_suffix("/chat/completions") {
        let base = u[..prefix.len()].trim_end_matches('/').to_string();
        return (base, vec![Api::OpenAi]);
    }
    if let Some(prefix) = lower.strip_suffix("/api/chat") {
        let base = u[..prefix.len()].trim_end_matches('/').to_string();
        return (base, vec![Api::Ollama]);
    }
    if let Some(prefix) = lower.strip_suffix("/api/tags") {
        let base = u[..prefix.len()].trim_end_matches('/').to_string();
        return (base, vec![Api::Ollama]);
    }
    if let Some(prefix) = lower.strip_suffix("/messages") {
        let base = u[..prefix.len()].trim_end_matches('/').to_string();
        return (base, vec![Api::Anthropic]);
    }
    if lower.contains("anthropic.com") {
        return (u, vec![Api::Anthropic]);
    }
    if lower.contains(":11434") {
        return (u, vec![Api::Ollama, Api::OpenAi]);
    }
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        u = format!("https://{u}");
    }
    let l2 = u.to_ascii_lowercase();
    let looks_openai = has_key
        || l2.ends_with("/v1")
        || l2.ends_with("/openai")
        || l2.contains("/v1beta")
        || l2.contains("openai.com")
        || l2.contains("openrouter.ai")
        || l2.contains("googleapis.com")
        || l2.contains("dashscope")
        || l2.contains("groq.com")
        || l2.contains("deepseek.com");
    if looks_openai {
        (u, vec![Api::OpenAi, Api::Ollama])
    } else {
        (u, vec![Api::Ollama, Api::OpenAi])
    }
}

/// OpenAI 互換 API のベース URL に `chat/completions` や `models` を結合する。
/// `/v1` や `/v1beta/openai` のようなバージョン付きパスは重複させずにそのまま活かす。
pub fn openai_url(base: &str, leaf: &str) -> String {
    let b = base.trim_end_matches('/');
    let after_scheme = b
        .strip_prefix("https://")
        .or_else(|| b.strip_prefix("http://"))
        .unwrap_or(b);
    let path = after_scheme.split_once('/').map(|(_, p)| p).unwrap_or("");
    let last_seg = path.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    let has_version_or_compat = matches!(last_seg.as_str(), "v1" | "v2" | "v3" | "v4" | "v1beta" | "openai");
    if has_version_or_compat {
        format!("{b}/{leaf}")
    } else {
        format!("{b}/v1/{leaf}")
    }
}

fn anthropic_url(base: &str, leaf: &str) -> String {
    let b = base.trim_end_matches('/');
    if b.to_ascii_lowercase().ends_with("/v1") {
        format!("{b}/{leaf}")
    } else {
        format!("{b}/v1/{leaf}")
    }
}

fn agent(connect: Duration, global: Duration, local: bool) -> ureq::Agent {
    let mut b = ureq::Agent::config_builder()
        .timeout_connect(Some(connect))
        .timeout_global(Some(global))
        .http_status_as_error(true);
    if local {
        // ローカルのサーバーなので、環境変数のプロキシ設定は使わない
        b = b.proxy(None);
    }
    b.build().into()
}

fn is_auth_error(err: &str) -> bool {
    err.contains("401") || err.to_ascii_lowercase().contains("unauthorized")
}

fn is_network_error(err: &str) -> bool {
    let l = err.to_ascii_lowercase();
    l.contains("connect") || l.contains("dns") || l.contains("timed out") || l.contains("timeout") || l.contains("refused")
}

impl LlmClient {
    /// 設定に従って LLM サーバーまたは外部 API に接続する。
    pub fn connect(cfg: &LlmConfig) -> Result<LlmClient, String> {
        if !cfg.enabled {
            return Err("LLM は設定で無効になっています".into());
        }
        let api_key = cfg.resolved_api_key();
        let explicit_endpoint = cfg.endpoint.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let explicit_model = cfg.model.as_deref().map(str::trim).filter(|s| !s.is_empty());

        let candidates: Vec<(String, Vec<Api>, bool)> = match explicit_endpoint {
            Some(e) => {
                let (base, apis) = parse_endpoint(e, api_key.is_some());
                let local = is_local_url(&base);
                // 暗号化されない http:// で外部のサーバーに API キーを送ると、途中の経路で盗み見られる
                if api_key.is_some() && !local && base.to_ascii_lowercase().starts_with("http://") {
                    return Err(format!("API キーを暗号化されない http:// で送ることはできません。https:// の URL を使ってください ({base})"));
                }
                vec![(base, apis, local)]
            }
            None => DEFAULT_ENDPOINTS.iter().map(|(u, a)| (u.to_string(), vec![*a], true)).collect(),
        };

        let mut why = Vec::new();
        for (base, apis, local) in candidates {
            let probe = if local {
                agent(Duration::from_millis(500), Duration::from_secs(3), true)
            } else {
                agent(Duration::from_secs(5), Duration::from_secs(10), false)
            };
            let timeout = Duration::from_secs(cfg.timeout_secs.max(5));
            let chat_connect = if local { Duration::from_secs(3) } else { Duration::from_secs(10) };

            let mut auth_failed = false;
            let mut network_failed = false;

            for &api in &apis {
                match list_models(&probe, &base, api, api_key.as_deref()) {
                    Ok(models) => {
                        let model = match explicit_model {
                            Some(m) => m.to_string(),
                            None => match pick_model(&models) {
                                Some(m) => m,
                                None => {
                                    why.push(format!("{base}: モデルがありません"));
                                    continue;
                                }
                            },
                        };
                        return Ok(LlmClient {
                            api,
                            base,
                            model,
                            api_key,
                            agent: agent(chat_connect, timeout, local),
                        });
                    }
                    Err(e) => {
                        if is_auth_error(&e) {
                            auth_failed = true;
                        }
                        if is_network_error(&e) {
                            network_failed = true;
                        }
                        why.push(format!("{base} ({}): {e}", api.label()));
                    }
                }
            }

            // 外部 API やリバースプロキシ等で `/models` が無効/404/405/403 でも、
            // URL とモデル名が明示されていれば直接チャットエンドポイントへ接続する
            if explicit_endpoint.is_some()
                && !auth_failed
                && !network_failed
                && let Some(m) = explicit_model
            {
                let api = apis[0];
                return Ok(LlmClient {
                    api,
                    base,
                    model: m.to_string(),
                    api_key,
                    agent: agent(chat_connect, timeout, local),
                });
            }
            if auth_failed {
                return Err(format!("認証エラー (401): API キーを確認してください ({base})"));
            }
        }
        Err(format!("LLM API に接続できません ({})", why.join(" / ")))
    }

    /// 接続テスト用の要約メッセージ。
    pub fn summary_label(&self) -> String {
        format!("{} // {}", self.api.label(), self.model)
    }

    /// Visual Score に記録する解析器の名前。
    pub fn id(&self) -> String {
        format!("llm:{}", self.model)
    }

    /// システムとユーザーのメッセージを送り、返ってきた本文 (JSON 文字列のはず) を返す。
    fn chat(&self, system: &str, user: &str, schema: &Value) -> Result<String, String> {
        let messages = json!([{ "role": "system", "content": system }, { "role": "user", "content": user }]);
        match self.api {
            Api::Ollama => {
                let body = json!({
                    "model": self.model,
                    "messages": messages,
                    "stream": false,
                    "format": schema,
                    "options": { "temperature": 0.2, "num_ctx": 8192 },
                });
                let url = format!("{}/api/chat", self.base);
                let v: Value = post(&self.agent, &url, &body, self.api, self.api_key.as_deref())?;
                v["message"]["content"].as_str().map(str::to_string).ok_or_else(|| "応答に本文がありません".into())
            }
            Api::OpenAi => {
                let url = openai_url(&self.base, "chat/completions");
                let mut body = json!({
                    "model": self.model,
                    "messages": messages,
                    "temperature": 0.2,
                    "stream": false,
                    "response_format": { "type": "json_schema", "json_schema": { "name": "lyrics", "schema": schema } },
                });
                // JSON スキーマ指定に対応していないサーバー (vLLM / DashScope / 一部プロキシ等) もあるので、断られたら外して送り直す
                let v: Value = match post(&self.agent, &url, &body, self.api, self.api_key.as_deref()) {
                    Ok(v) => v,
                    Err(e) if e.contains("400") || e.contains("422") || e.contains("500") || e.contains("501") => {
                        body.as_object_mut().unwrap().remove("response_format");
                        post(&self.agent, &url, &body, self.api, self.api_key.as_deref())?
                    }
                    Err(e) => return Err(e),
                };
                extract_openai_content(&v).ok_or_else(|| "応答に本文がありません".into())
            }
            Api::Anthropic => {
                let url = anthropic_url(&self.base, "messages");
                let body = json!({
                    "model": self.model,
                    "max_tokens": 4096,
                    "temperature": 0.2,
                    "system": system,
                    "messages": [{ "role": "user", "content": user }],
                });
                let v: Value = post(&self.agent, &url, &body, self.api, self.api_key.as_deref())?;
                v["content"]
                    .as_array()
                    .and_then(|arr| arr.iter().find_map(|b| (b["type"] == "text").then(|| b["text"].as_str()).flatten()))
                    .map(str::to_string)
                    .ok_or_else(|| "応答に本文がありません".into())
            }
        }
    }

    /// 行のテキストをまとめて解析する。`progress(済, 全体)` が false を返したら途中でやめる。
    /// 戻り値は `lines` と同じ並びで、解析できなかった行は None。
    pub fn analyze_lines(&self, lines: &[String], batch: usize, progress: impl FnMut(usize, usize) -> bool) -> Vec<Option<LlmLine>> {
        self.analyze_lines_with_context(lines, None, batch, progress)
    }

    /// 音楽解析コンテキスト付きで行のテキストをまとめて解析する。
    pub fn analyze_lines_with_context(
        &self,
        lines: &[String],
        music_ctx: Option<&MusicContext>,
        batch: usize,
        mut progress: impl FnMut(usize, usize) -> bool,
    ) -> Vec<Option<LlmLine>> {
        // 同じ歌詞 (サビの繰り返し) は 1 回だけ聞く
        let mut uniq: Vec<usize> = Vec::new();
        let mut first: HashMap<String, usize> = HashMap::new();
        let map: Vec<usize> = lines
            .iter()
            .enumerate()
            .map(|(i, l)| {
                *first.entry(norm(l)).or_insert_with(|| {
                    uniq.push(i);
                    uniq.len() - 1
                })
            })
            .collect();
        let system = system_prompt(lines, music_ctx);
        let schema = schema();
        let mut got: Vec<Option<LlmLine>> = vec![None; uniq.len()];
        let batch = batch.clamp(1, 24);
        let total = uniq.len();
        let mut failures = 0;
        for (bi, chunk) in uniq.chunks(batch).enumerate() {
            if !progress(bi * batch, total) {
                break;
            }
            let user = user_prompt(chunk, lines, music_ctx);
            // 失敗したら 1 回だけやり直す。2 回続けて失敗したら、その行は辞書の結果のまま
            let mut parsed = None;
            for _ in 0..2 {
                match self.chat(&system, &user, &schema) {
                    Ok(text) => {
                        let p = parse_response(&text, chunk);
                        if p.iter().any(Option::is_some) {
                            parsed = Some(p);
                            break;
                        }
                    }
                    Err(e) if e.contains("connect") || e.contains("Connection") => {
                        failures = 99; // サーバーが落ちた: 以降も無理なのでやめる
                        break;
                    }
                    Err(_) => {}
                }
            }
            match parsed {
                Some(p) => {
                    for (k, r) in p.into_iter().enumerate() {
                        got[bi * batch + k] = r;
                    }
                }
                None => failures += 1,
            }
            if failures >= 3 {
                break;
            }
        }
        progress(total, total);
        map.into_iter().map(|u| got[u].clone()).collect()
    }
}

/// LLM プロンプトへ渡す音楽解析の要約コンテキスト。
#[derive(Debug, Clone, Default)]
pub struct MusicContext {
    pub summary: String,
    pub line_hints: Vec<String>,
}

impl MusicContext {
    /// `MusicFeatures` と歌詞行の開始時刻から、LLM 向けの簡潔な音楽コンテキストを組み立てる。
    pub fn from_analysis(music: &MusicFeatures, an: &LyricsAnalysis) -> Self {
        let mut parts = vec![format!("{:.0} BPM ({}/4)", music.bpm, music.beats_per_bar.max(1)), music.key.name()];
        if !music.summary.progressions.is_empty() {
            parts.push(format!("進行: {}", music.summary.progressions.join("/")));
        }
        parts.push(format!(
            "打撃感 {:.2} · ダイナミクス {:.2} · 歪み感 {:.2}",
            music.summary.percussiveness, music.summary.dynamic_range, music.summary.noisiness
        ));
        if !music.modulations.is_empty() {
            parts.push(format!("転調 {}回", music.modulations.len()));
        }
        let summary = parts.join(" / ");

        let line_hints = an
            .lines
            .iter()
            .map(|l| {
                let t = l.start;
                let sec = music.sections.iter().find(|s| t >= s.start && t < s.end).or_else(|| music.sections.last());
                let sec_name = sec.map(|s| match s.kind {
                    SectionKind::Intro => "Intro",
                    SectionKind::Verse => "Verse",
                    SectionKind::Build => "BuildUp",
                    SectionKind::Climax => "Climax",
                    SectionKind::Chorus => "Chorus",
                    SectionKind::Bridge => "Bridge",
                    SectionKind::Break => "Break",
                    SectionKind::Outro => "Outro",
                });
                let energy = music.envelope.sample(&music.envelope.energy, t);
                let chord = music.chords.iter().find(|c| t >= c.start && t < c.end).map(|c| c.name());
                let modulated = music.modulations.iter().any(|m| (m.t - t).abs() <= 4.0);
                let mut tags = Vec::new();
                if let Some(sn) = sec_name {
                    tags.push(sn.to_string());
                }
                tags.push(format!("E={energy:.2}"));
                if let Some(ch) = chord {
                    tags.push(ch);
                }
                if modulated {
                    tags.push("転調!".into());
                }
                tags.join(" ")
            })
            .collect();

        Self { summary, line_hints }
    }
}

impl LlmClient {
    /// 解析済みの歌詞に LLM の結果を重ねる。戻り値は LLM の結果を使えた行の数。
    pub fn enrich(&self, an: &mut LyricsAnalysis, batch: usize, progress: impl FnMut(usize, usize) -> bool) -> usize {
        self.enrich_with_music(an, None, batch, progress)
    }

    /// 音楽解析結果 (`MusicFeatures`) も LLM に共有したうえで、歌詞と自由図形絵コンテを生成する。
    pub fn enrich_with_music(
        &self,
        an: &mut LyricsAnalysis,
        music: Option<&MusicFeatures>,
        batch: usize,
        progress: impl FnMut(usize, usize) -> bool,
    ) -> usize {
        if an.lines.is_empty() {
            return 0;
        }
        let texts: Vec<String> = an.lines.iter().map(|l| l.text.clone()).collect();
        let ctx = music.map(|m| MusicContext::from_analysis(m, an));
        let results = self.analyze_lines_with_context(&texts, ctx.as_ref(), batch, progress);
        merge(an, &results, &self.id())
    }
}

fn extract_openai_content(v: &Value) -> Option<String> {
    let content = &v["choices"][0]["message"]["content"];
    if let Some(s) = content.as_str() {
        return Some(s.to_string());
    }
    if let Some(arr) = content.as_array() {
        let joined: String = arr
            .iter()
            .filter_map(|p| p["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if !joined.is_empty() {
            return Some(joined);
        }
    }
    None
}

fn post(agent: &ureq::Agent, url: &str, body: &Value, api: Api, api_key: Option<&str>) -> Result<Value, String> {
    let mut req = agent.post(url);
    match api {
        Api::Anthropic => {
            req = req.header("anthropic-version", "2023-06-01");
            if let Some(k) = api_key {
                req = req.header("x-api-key", k);
            }
        }
        Api::Ollama | Api::OpenAi => {
            if let Some(k) = api_key {
                req = req.header("Authorization", &format!("Bearer {k}"));
            }
        }
    }
    let mut res = req.send_json(body).map_err(|e| e.to_string())?;
    res.body_mut().with_config().limit(16 * 1024 * 1024).read_json::<Value>().map_err(|e| e.to_string())
}

fn list_models(agent: &ureq::Agent, base: &str, api: Api, api_key: Option<&str>) -> Result<Vec<String>, String> {
    let (url, list, key) = match api {
        Api::Ollama => (format!("{base}/api/tags"), "models", "name"),
        Api::OpenAi => (openai_url(base, "models"), "data", "id"),
        Api::Anthropic => (anthropic_url(base, "models"), "data", "id"),
    };
    let mut req = agent.get(&url);
    match api {
        Api::Anthropic => {
            req = req.header("anthropic-version", "2023-06-01");
            if let Some(k) = api_key {
                req = req.header("x-api-key", k);
            }
        }
        Api::Ollama | Api::OpenAi => {
            if let Some(k) = api_key {
                req = req.header("Authorization", &format!("Bearer {k}"));
            }
        }
    }
    let mut res = req.call().map_err(|e| e.to_string())?;
    let v: Value = res.body_mut().read_json().map_err(|e| e.to_string())?;
    let arr = v[list].as_array().ok_or("モデル一覧の形式が違います")?;
    Ok(arr.iter().filter_map(|m| m[key].as_str().map(str::to_string)).collect())
}

/// 指定が無いときのモデル選び: 埋め込み専用モデルを除き、日本語に強い系統を優先する。
pub fn pick_model(models: &[String]) -> Option<String> {
    let usable: Vec<&String> = models.iter().filter(|m| !m.to_lowercase().contains("embed")).collect();
    for pref in ["qwen", "gemma", "llama", "mistral", "phi"] {
        if let Some(m) = usable.iter().find(|m| m.to_lowercase().contains(pref)) {
            return Some(m.to_string());
        }
    }
    usable.first().map(|m| m.to_string())
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}



#[cfg(test)]
mod tests;
