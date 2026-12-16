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

const EMOTIONS: [(&str, Emotion); 8] = [
    ("joy", Emotion::Joy),
    ("sadness", Emotion::Sadness),
    ("anger", Emotion::Anger),
    ("fear", Emotion::Fear),
    ("love", Emotion::Love),
    ("calm", Emotion::Calm),
    ("hope", Emotion::Hope),
    ("neutral", Emotion::Neutral),
];
const ACTIONS: [(&str, Action); 13] = [
    ("rise", Action::Rise),
    ("fall", Action::Fall),
    ("fly", Action::Fly),
    ("spin", Action::Spin),
    ("dance", Action::Dance),
    ("run", Action::Run),
    ("break", Action::Break),
    ("connect", Action::Connect),
    ("bloom", Action::Bloom),
    ("fade", Action::Fade),
    ("sway", Action::Sway),
    ("shine", Action::Shine),
    ("shout", Action::Shout),
];
const PERSONS: [&str; 4] = ["none", "me", "you", "us"];

fn format_line_with_hint(i: usize, line: &str, music_ctx: Option<&MusicContext>) -> String {
    match music_ctx.and_then(|c| c.line_hints.get(i)).filter(|h| !h.is_empty()) {
        Some(hint) => format!("[{i}] ({hint}) {line}"),
        None => format!("[{i}] {line}"),
    }
}

fn system_prompt(lines: &[String], music_ctx: Option<&MusicContext>) -> String {
    let numbered: Vec<String> = lines
        .iter()
        .enumerate()
        .map(|(i, l)| format_line_with_hint(i, l, music_ctx))
        .collect();
    let music_block = match music_ctx {
        Some(c) if !c.summary.is_empty() => format!("\n音楽解析結果: {}\n", c.summary),
        _ => String::new(),
    };
    let names = |v: &[&str]| v.join("|");
    let prims: Vec<&str> = Prim::ALL.iter().map(|p| p.name()).collect();
    let motions: Vec<&str> = Motion::ALL.iter().map(|m| m.name()).collect();
    let syms: Vec<&str> = Symmetry::ALL.iter().map(|s| s.name()).collect();
    let emotions: Vec<&str> = EMOTIONS.iter().map(|e| e.0).collect();
    let actions: Vec<&str> = ACTIONS.iter().map(|e| e.0).collect();
    format!(
        r#"あなたは歌詞と音楽解析結果 (テンポ・キー・区間・エネルギー・コード・転調) を読み、ミュージックビデオ用の洗練された 3D ワイヤーフレームの絵コンテを作るアシスタントです。
比喩・否定・文脈・曲の盛り上がりも考えて、各行の気持ちと情景を読み取ってください。出力は JSON だけにします。

各行について次を決めます:
- emotion: {emotions} のどれか
- intensity: 0〜1 (その行の激しさ・高まり。Chorus / 転調 / 高エネルギー区間では高めに)
- person: {persons} (行の主語や相手。「僕」= me、「君」= you、「僕ら」や二人 = us)
- actions: {actions} から 0〜3 個 (歌詞に表れている動きだけ)
- imagery: 行に出てくる情景の語を、歌詞の文字列からそのまま抜き出す (0〜3 個)
- scene: この行の背景にふさわしい情景を {scenes} から 1 つ (比喩や文脈も考える。合うものが無ければ none)
- wire: その行を表す線画を、部品 1〜4 個で組み立てる
  - shape: {prims}
  - x, y: 画面上の位置 (-1〜1。y は上が正。歌詞の文字が画面下に出るので y は -0.5 以上にする)
  - size: 0.1〜1
  - count: 1〜12 (雨粒・星・花びらのように同じ部品を散らすとき。custom では通常 1)
  - motion: {motions}
  - ★自由図形 (`shape: "custom"`): 既製部品に無い具体的なモチーフ (傘・翼・蝶・砂時計・鍵・鳥居・王冠・音符・十字架・魔法陣・ギター・電車・ヘッドホン・紙飛行機など) や、曲の雰囲気・サビ・転調に合わせた独自の象徴図形を描きたいときは、積極的に `shape: "custom"` にして次を追加する:
    - label: 描いたモチーフの短い英名 (例: "umbrella", "wings", "hourglass")
    - symmetry: {syms}
      - mirror_x: 片側だけ書けば左右対称に展開 (翼・蝶・鳥居・王冠・仮面・ヘッドホンに最適)
      - lathe: 輪郭の片側だけ書けば Y 軸回転体の 3D 立体になる (砂時計・杯・ランタン・タワー・ロケットに最適)
      - radial: 1 パーツだけ書けば 6 回放射対称に展開 (魔法陣・観覧車・花火・結晶に最適)
      - extrude: 2D の輪郭に前後の奥行き厚みを自動追加 (傘・鍵・十字架・ギター・音符・電車・紙飛行機に最適)
      - none: 折れ線をそのまま描く
    - smooth: true で滑らかな曲線補間、false で直線ポリゴン
    - paths: ストローク配列 `[[[x,y], [x,y], ...], ...]` (座標は -1〜1、3D なら `[x,y,z]` も可。1〜6 本・各 3〜10 点程度でシンプルに輪郭を描く)
  主役の部品を先に、背景の部品を後に並べる。既製部品と custom は自由に混ぜてよい。

例1 (既製部品): 「夜空に星が降る 君の手を握る」 →
{{"i":0,"emotion":"love","intensity":0.6,"person":"us","actions":["fall","connect"],"imagery":["夜空","星"],"scene":"night_sky","wire":[{{"shape":"sparkles","x":0,"y":0.5,"size":0.9,"count":10,"motion":"fall"}},{{"shape":"heart","x":0,"y":0,"size":0.45,"count":1,"motion":"pulse"}}]}}

例2 (自由図形 custom + 既製部品): 「赤い傘をさして雨の中を歩く」 →
{{"i":1,"emotion":"sadness","intensity":0.5,"person":"me","actions":["fall"],"imagery":["傘","雨"],"scene":"rainy_city","wire":[{{"shape":"custom","label":"umbrella","symmetry":"extrude","smooth":true,"paths":[[[-0.85,0.1],[-0.55,0.65],[0,0.85],[0.55,0.65],[0.85,0.1]],[[0,0.85],[0,-0.75],[0.16,-0.9],[0.3,-0.75]]],"x":0,"y":0.05,"size":0.65,"count":1,"motion":"sway"}},{{"shape":"rain","x":0,"y":0.4,"size":0.9,"count":8,"motion":"fall"}}]}}

例3 (自由図形 mirror_x): 「天使の翼で夜空へ飛び立つ」 →
{{"i":2,"emotion":"hope","intensity":0.8,"person":"me","actions":["fly","rise"],"imagery":["翼","夜空"],"scene":"night_sky","wire":[{{"shape":"custom","label":"wings","symmetry":"mirror_x","smooth":true,"paths":[[[0.08,0.0],[0.38,0.55],[0.92,0.82],[0.78,0.22],[0.52,-0.15],[0.12,-0.22]],[[0.15,0.1],[0.55,0.42],[0.80,0.52]]],"x":0,"y":0.12,"size":0.78,"count":1,"motion":"sway"}},{{"shape":"sparkles","x":0,"y":0.35,"size":0.9,"count":8,"motion":"rise"}}]}}
{music_block}
歌詞全体:
{lyrics}"#,
        emotions = names(&emotions),
        persons = PERSONS.join("|"),
        actions = names(&actions),
        prims = names(&prims),
        motions = names(&motions),
        syms = names(&syms),
        scenes = scene_names().join("|"),
        music_block = music_block,
        lyrics = numbered.join("\n"),
    )
}

fn user_prompt(chunk: &[usize], lines: &[String], music_ctx: Option<&MusicContext>) -> String {
    let list: Vec<String> = chunk.iter().map(|&i| format_line_with_hint(i, &lines[i], music_ctx)).collect();
    format!("次の {} 行を解析して {{\"lines\":[{{\"i\":行番号, ...}}, ...]}} の形で返してください。\n{}", chunk.len(), list.join("\n"))
}

/// LLM が選べるシーンの名前 (Scene ID と "none")。
fn scene_names() -> Vec<&'static str> {
    SceneId::ALL.iter().filter(|s| s.auto_selectable()).map(|s| s.key()).chain(["none"]).collect()
}

/// LLM に渡す出力の JSON スキーマ。Ollama はこれで出力を縛れる (他のサーバーでは目安)。
fn schema() -> Value {
    let e: Vec<&str> = EMOTIONS.iter().map(|e| e.0).collect();
    let a: Vec<&str> = ACTIONS.iter().map(|e| e.0).collect();
    let p: Vec<&str> = Prim::ALL.iter().map(|p| p.name()).collect();
    let m: Vec<&str> = Motion::ALL.iter().map(|m| m.name()).collect();
    let s: Vec<&str> = Symmetry::ALL.iter().map(|s| s.name()).collect();
    json!({
        "type": "object",
        "properties": {
            "lines": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "i": { "type": "integer" },
                        "emotion": { "type": "string", "enum": e },
                        "intensity": { "type": "number" },
                        "person": { "type": "string", "enum": PERSONS },
                        "actions": { "type": "array", "items": { "type": "string", "enum": a } },
                        "imagery": { "type": "array", "items": { "type": "string" } },
                        "scene": { "type": "string", "enum": scene_names() },
                        "wire": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "shape": { "type": "string", "enum": p },
                                    "x": { "type": "number" },
                                    "y": { "type": "number" },
                                    "size": { "type": "number" },
                                    "count": { "type": "integer" },
                                    "motion": { "type": "string", "enum": m },
                                    "label": { "type": "string" },
                                    "symmetry": { "type": "string", "enum": s },
                                    "smooth": { "type": "boolean" },
                                    "paths": {
                                        "type": "array",
                                        "items": {
                                            "type": "array",
                                            "items": {
                                                "type": "array",
                                                "items": { "type": "number" }
                                            }
                                        }
                                    }
                                },
                                "required": ["shape", "x", "y", "size", "count", "motion"]
                            }
                        }
                    },
                    "required": ["i", "emotion", "intensity", "person", "actions", "imagery", "scene", "wire"]
                }
            }
        },
        "required": ["lines"]
    })
}

/// Qwen3 / QwQ / DeepSeek-R1 などの思考タグ (`<think>...</think>`) を除去してから JSON を読む。
fn strip_think_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<think>") {
        out.push_str(&rest[..start]);
        let after = &rest[start + "<think>".len()..];
        if let Some(end) = after.find("</think>") {
            rest = &after[end + "</think>".len()..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

/// LLM の応答を読む。思考タグやコードブロック・前置きが付いていても、最初の `{` から最後の `}` までを JSON として読む。
/// 返り値は `chunk` と同じ並び。
pub fn parse_response(text: &str, chunk: &[usize]) -> Vec<Option<LlmLine>> {
    let mut out = vec![None; chunk.len()];
    let cleaned = strip_think_tags(text);
    let text = cleaned.as_str();
    let v: Value = match serde_json::from_str(text.trim()) {
        Ok(v) => v,
        Err(_) => {
            let (Some(a), Some(b)) = (text.find(['{', '[']), text.rfind(['}', ']'])) else { return out };
            match serde_json::from_str(&text[a..=b]) {
                Ok(v) => v,
                Err(_) => return out,
            }
        }
    };
    let items: Vec<Value> = match v {
        Value::Array(a) => a,
        Value::Object(ref o) => match o.get("lines") {
            Some(Value::Array(a)) => a.clone(),
            _ if o.contains_key("emotion") || o.contains_key("wire") => vec![v.clone()],
            _ => return out,
        },
        _ => return out,
    };
    for (k, item) in items.iter().enumerate() {
        // 行番号があればそれで、無ければ並び順で対応させる
        let slot = item["i"].as_u64().and_then(|i| chunk.iter().position(|&c| c as u64 == i)).or((k < chunk.len()).then_some(k));
        if let Some(slot) = slot
            && out[slot].is_none() {
                out[slot] = parse_line(item);
            }
    }
    out
}

fn lookup<T: Copy>(table: &[(&str, T)], s: &str) -> Option<T> {
    let s = s.trim().to_ascii_lowercase();
    table.iter().find(|(n, _)| *n == s || s.starts_with(n)).map(|x| x.1)
}

fn num(v: &Value) -> Option<f32> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).map(|x| x as f32)
}

fn parse_point(v: &Value) -> Option<[f32; 3]> {
    if let Some(a) = v.as_array() {
        let x = num(a.first()?)?;
        let y = num(a.get(1)?)?;
        let z = a.get(2).and_then(num).unwrap_or(0.0);
        return Some([x, y, z]);
    }
    if v.is_object() {
        let x = num(&v["x"])?;
        let y = num(&v["y"])?;
        let z = num(&v["z"]).unwrap_or(0.0);
        return Some([x, y, z]);
    }
    None
}

fn parse_custom_geom(p: &Value, fallback_label: &str) -> Option<CustomGeom> {
    let raw_paths = p["paths"].as_array().or_else(|| p["points"].as_array())?;
    let mut paths: Vec<Vec<[f32; 3]>> = Vec::new();
    // paths が `[[x,y], ...]` (単一ストローク) か `[[[x,y], ...], ...]` (複数ストローク) の両方を受け付ける
    if raw_paths.first().and_then(parse_point).is_some() {
        let pts: Vec<[f32; 3]> = raw_paths.iter().filter_map(parse_point).collect();
        if pts.len() >= 2 {
            paths.push(pts);
        }
    } else {
        for st in raw_paths {
            if let Some(arr) = st.as_array() {
                let pts: Vec<[f32; 3]> = arr.iter().filter_map(parse_point).collect();
                if pts.len() >= 2 {
                    paths.push(pts);
                }
            }
        }
    }
    if paths.is_empty() {
        return None;
    }
    let label = p["label"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_label)
        .to_string();
    let symmetry = p["symmetry"].as_str().and_then(Symmetry::parse).unwrap_or_default();
    let smooth = p["smooth"].as_bool().unwrap_or(false);
    CustomGeom { label, symmetry, smooth, paths }.sanitized()
}

fn parse_line(v: &Value) -> Option<LlmLine> {
    if !v.is_object() {
        return None;
    }
    let strings = |key: &str| -> Vec<String> {
        match &v[key] {
            Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
            Value::String(s) => s.split([',', '、']).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
            _ => vec![],
        }
    };
    let emotion = v["emotion"].as_str().and_then(|s| lookup(&EMOTIONS, s));
    let intensity = num(&v["intensity"]).filter(|x| x.is_finite()).map(|x| x.clamp(0.0, 1.0));
    let person = v["person"].as_str().map(|s| match s.trim().to_ascii_lowercase().as_str() {
        "me" | "i" => Some(Person::Me),
        "you" => Some(Person::You),
        "us" | "we" => Some(Person::Us),
        _ => None,
    });
    let mut actions = Vec::new();
    for a in strings("actions").iter().filter_map(|s| lookup(&ACTIONS, s)) {
        if !actions.contains(&a) && actions.len() < 4 {
            actions.push(a);
        }
    }
    let imagery: Vec<String> = strings("imagery").into_iter().take(4).collect();
    let scene = v["scene"].as_str().and_then(SceneId::parse);
    let wire: Vec<WirePrim> = v["wire"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    let raw_shape = p["shape"].as_str()?;
                    let parsed = Prim::parse(raw_shape);
                    let (shape, custom) = match parsed {
                        Some(Prim::Custom) => {
                            let cg = parse_custom_geom(p, "custom")?;
                            (Prim::Custom, Some(cg))
                        }
                        Some(known) => (known, None),
                        // 既製名に無い単語でも `paths` が添えられていれば自由図形として救済する
                        None => {
                            let cg = parse_custom_geom(p, raw_shape)?;
                            (Prim::Custom, Some(cg))
                        }
                    };
                    Some(
                        WirePrim {
                            shape,
                            x: num(&p["x"]).unwrap_or(0.0),
                            y: num(&p["y"]).unwrap_or(0.0),
                            size: num(&p["size"]).unwrap_or(0.5),
                            count: num(&p["count"]).map(|c| c.round().clamp(1.0, 12.0) as u8).unwrap_or(1),
                            motion: p["motion"].as_str().and_then(Motion::parse).unwrap_or_default(),
                            custom,
                        }
                        .clamped(),
                    )
                })
                .take(5)
                .collect()
        })
        .unwrap_or_default();
    let line = LlmLine { emotion, intensity, person, actions, imagery, scene, wire };
    (line != LlmLine::default()).then_some(line)
}

/// 辞書ベースの解析結果に LLM の結果を重ねる。LLM が答えなかった行は辞書の結果のまま残る。
/// 戻り値は LLM の結果を使えた行の数。
pub fn merge(an: &mut LyricsAnalysis, results: &[Option<LlmLine>], analyzer: &str) -> usize {
    let mut used = 0;
    for (line, r) in an.lines.iter_mut().zip(results) {
        let Some(r) = r else { continue };
        used += 1;
        if let Some(e) = r.emotion {
            line.emotion = e;
        }
        if let Some(x) = r.intensity {
            line.intensity = (0.4 * line.intensity + 0.6 * x).clamp(0.0, 1.0);
        }
        if let Some(p) = r.person {
            line.person = p;
        }
        // LLM だけが見つけた動きは、歌われる時刻が分からないので行の中ほどに置く
        let half = (0..=line.text.len() / 2).rev().find(|&i| line.text.is_char_boundary(i)).unwrap_or(0);
        let mid = word_time(&line.text, half, line.start, line.end, &line.words);
        for &a in &r.actions {
            if !line.actions.contains(&a) {
                line.actions.push(a);
                line.events.push(LineEvent { t: mid, kind: EventKind::Action(a) });
            }
        }
        // 情景の語: 歌詞の中にあれば強調表示し、辞書で引けるならモチーフにも加える
        for img in &r.imagery {
            let img = img.trim();
            if img.is_empty() {
                continue;
            }
            if let Some(pos) = line.text.find(img) {
                let end = pos + img.len();
                if !line.highlights.iter().any(|h| h.start < end && pos < h.end) {
                    line.highlights.push(Highlight { start: pos, end, kind: HighlightKind::Motif });
                }
                for h in lexicon::find(img) {
                    for tag in h.tags() {
                        if let Tag::M(m) = tag
                            && !line.motifs.contains(&m) {
                                line.motifs.push(m);
                                let t = word_time(&line.text, pos, line.start, line.end, &line.words);
                                line.events.push(LineEvent { t, kind: EventKind::Motif(m) });
                            }
                    }
                }
            }
        }
        line.highlights.sort_by_key(|h| h.start);
        line.events.sort_by(|a, b| a.t.total_cmp(&b.t));
        line.imagery = r.imagery.clone();
        if r.scene.is_some() {
            line.scene = r.scene;
        }
        line.sketch = r.wire.clone();
    }
    if used > 0 {
        an.analyzer = analyzer.to_string();
        // 曲全体の感情: LLM が付けた行の感情を、強さで重み付けして多数決
        let mut votes: HashMap<Emotion, f32> = HashMap::new();
        for l in an.lines.iter().filter(|l| l.emotion != Emotion::Neutral) {
            *votes.entry(l.emotion).or_default() += 0.5 + l.intensity;
        }
        if let Some((e, _)) = votes.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then((a.0 as u8).cmp(&(b.0 as u8)))) {
            an.emotion = e;
        }
    }
    used
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_clean_and_messy_responses() {
        let clean = r#"{"lines":[{"i":3,"emotion":"sadness","intensity":0.7,"person":"me","actions":["fall"],"imagery":["涙"],"wire":[{"shape":"drop","x":0,"y":0.3,"size":0.5,"count":3,"motion":"fall"}]}]}"#;
        let r = parse_response(clean, &[3]);
        let l = r[0].as_ref().unwrap();
        assert_eq!(l.emotion, Some(Emotion::Sadness));
        assert_eq!(l.person, Some(Some(Person::Me)));
        assert_eq!(l.actions, vec![Action::Fall]);
        assert_eq!(l.wire[0].shape, Prim::Drop);
        assert_eq!(l.wire[0].count, 3);

        // コードブロック付き・範囲外の値・知らない部品・行番号なし・文字列の数値
        let messy = "はい、どうぞ。\n```json\n{\"lines\":[{\"emotion\":\"Joy\",\"intensity\":\"1.5\",\"actions\":\"dance, jump\",\"wire\":[{\"shape\":\"Circle\",\"x\":3,\"y\":-0.2,\"size\":2,\"count\":40,\"motion\":\"spin\"},{\"shape\":\"dragon\"}]},{\"i\":8,\"emotion\":\"???\"}]}\n```";
        let r = parse_response(messy, &[7, 8]);
        let l = r[0].as_ref().unwrap();
        assert_eq!(l.emotion, Some(Emotion::Joy));
        assert_eq!(l.intensity, Some(1.0));
        assert_eq!(l.actions, vec![Action::Dance]);
        assert_eq!(l.wire.len(), 1);
        let w = &l.wire[0];
        assert_eq!((w.shape, w.x, w.size, w.count, w.motion), (Prim::Ring, 1.0, 1.0, 12, Motion::Rotate));
        assert!(r[1].is_none(), "中身の無い行は None");

        assert!(parse_response("ごめんなさい、分かりません", &[0]).iter().all(Option::is_none));
    }

    #[test]
    fn parses_custom_freeform_shapes_and_salvages_unknown_with_paths() {
        let resp = r#"{"lines":[
            {"i":0,"emotion":"hope","intensity":0.8,"person":"me","actions":["fly"],"imagery":["翼"],
             "wire":[
               {"shape":"custom","label":"wings","symmetry":"mirror_x","smooth":true,
                "paths":[[[0.1,0.0],[0.5,0.6],[0.9,0.8],[0.6,-0.2]]],
                "x":0,"y":0.1,"size":0.75,"count":1,"motion":"sway"},
               {"shape":"umbrella","symmetry":"extrude","smooth":true,
                "paths":[[[-0.8,0.1],[0.0,0.8],[0.8,0.1]],[[0.0,0.8],[0.0,-0.8]]],
                "x":0.2,"y":0.0,"size":0.5,"count":1,"motion":"none"},
               {"shape":"custom","label":"empty","paths":[],"x":0,"y":0,"size":0.5,"count":1,"motion":"none"}
             ]}
        ]}"#;
        let r = parse_response(resp, &[0]);
        let l = r[0].as_ref().unwrap();
        // 空の custom は安全に除外され、有効な 2 つ (wings と umbrella 救済) が残る
        assert_eq!(l.wire.len(), 2);
        assert_eq!(l.wire[0].shape, Prim::Custom);
        assert_eq!(l.wire[0].display_name(), "wings");
        let cg0 = l.wire[0].custom.as_ref().unwrap();
        assert_eq!(cg0.symmetry, Symmetry::MirrorX);
        assert!(cg0.smooth);
        assert_eq!(cg0.paths[0].len(), 4);

        // 未知の shape 名 "umbrella" でも paths があれば Custom として救済される
        assert_eq!(l.wire[1].shape, Prim::Custom);
        assert_eq!(l.wire[1].display_name(), "umbrella");
        assert_eq!(l.wire[1].custom.as_ref().unwrap().symmetry, Symmetry::Extrude);
        assert_eq!(l.wire[1].custom.as_ref().unwrap().paths.len(), 2);
    }

    #[test]
    fn picks_a_chat_model() {
        let ms = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(pick_model(&ms(&["nomic-embed-text", "llama3.2:3b", "qwen2.5:7b"])).as_deref(), Some("qwen2.5:7b"));
        assert_eq!(pick_model(&ms(&["nomic-embed-text"])), None);
        assert_eq!(pick_model(&ms(&["my-model"])).as_deref(), Some("my-model"));
    }

    #[test]
    fn music_context_embeds_analysis_into_prompts() {
        let lines = vec!["赤い傘をさして雨の中".to_string(), "天使の翼で飛び立つ".to_string()];
        let ctx = MusicContext {
            summary: "156 BPM (4/4) / A minor / 進行: 王道進行".into(),
            line_hints: vec!["Verse E=0.35 Dm7".into(), "Chorus E=0.92 Am7 転調!".into()],
        };
        let sys = system_prompt(&lines, Some(&ctx));
        assert!(sys.contains("音楽解析結果: 156 BPM (4/4) / A minor / 進行: 王道進行"));
        assert!(sys.contains("[1] (Chorus E=0.92 Am7 転調!) 天使の翼で飛び立つ"));
        let usr = user_prompt(&[1], &lines, Some(&ctx));
        assert!(usr.contains("[1] (Chorus E=0.92 Am7 転調!) 天使の翼で飛び立つ"));
    }

    #[test]
    fn parses_remote_endpoints_and_builds_openai_urls() {
        let (b, apis) = parse_endpoint("https://friend.example.com/v1/chat/completions", true);
        assert_eq!(b, "https://friend.example.com/v1");
        assert_eq!(apis, vec![Api::OpenAi]);
        assert_eq!(openai_url(&b, "chat/completions"), "https://friend.example.com/v1/chat/completions");

        let (b2, apis2) = parse_endpoint("https://generativelanguage.googleapis.com/v1beta/openai/", true);
        assert_eq!(apis2[0], Api::OpenAi);
        assert_eq!(openai_url(&b2, "chat/completions"), "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions");

        let (b3, apis3) = parse_endpoint("https://dashscope.aliyuncs.com/compatible-mode/v1", true);
        assert_eq!(apis3[0], Api::OpenAi);
        assert_eq!(openai_url(&b3, "models"), "https://dashscope.aliyuncs.com/compatible-mode/v1/models");

        let (b4, apis4) = parse_endpoint("http://192.168.1.50:11434/api/chat", false);
        assert_eq!(b4, "http://192.168.1.50:11434");
        assert_eq!(apis4, vec![Api::Ollama]);

        let (b5, apis5) = parse_endpoint("https://api.anthropic.com", true);
        assert_eq!(apis5, vec![Api::Anthropic]);
        assert_eq!(anthropic_url(&b5, "messages"), "https://api.anthropic.com/v1/messages");
    }

    #[test]
    fn strips_qwen3_think_tags_before_json_parse() {
        let qwen3 = "<think>考え中... {\"draft\": true} にしようかな</think>\n{\"lines\":[{\"i\":0,\"emotion\":\"hope\",\"intensity\":0.8,\"person\":\"me\",\"actions\":[\"fly\"],\"imagery\":[\"翼\"],\"wire\":[{\"shape\":\"star\",\"x\":0,\"y\":0.2,\"size\":0.6,\"count\":1,\"motion\":\"pulse\"}]}]}";
        let r = parse_response(qwen3, &[0]);
        let l = r[0].as_ref().expect("Qwen3 <think> 付き応答を正しく読めるはず");
        assert_eq!(l.emotion, Some(Emotion::Hope));
        assert_eq!(l.wire[0].shape, Prim::Star);
        assert_eq!(mask_secret("sk-1234567890abcd"), "sk-••••abcd");
    }
}
