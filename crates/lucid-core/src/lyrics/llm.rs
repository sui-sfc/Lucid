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
use crate::sketch::{Motion, Prim, WirePrim};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

/// LLM の設定。アプリでは `%APPDATA%\Lucid\config.json` の `"llm"` に書く。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LlmConfig {
    /// false なら LLM を使わない
    pub enabled: bool,
    /// サーバーの URL (例 "http://localhost:11434")。空なら既定のポートを順に探す
    pub endpoint: Option<String>,
    /// モデル名 (例 "qwen2.5:7b")。空ならサーバーにあるモデルから選ぶ
    pub model: Option<String>,
    /// 1 回の問い合わせの制限時間 (秒)
    pub timeout_secs: u64,
    /// 1 回の問い合わせで解析する行数
    pub batch: usize,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self { enabled: true, endpoint: None, model: None, timeout_secs: 180, batch: 8 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Api {
    /// Ollama のネイティブ API (JSON スキーマで出力を縛れる)
    Ollama,
    /// OpenAI 互換 API (LM Studio・llama.cpp server など)
    OpenAi,
}

/// 接続できた LLM サーバー。
pub struct LlmClient {
    pub api: Api,
    pub base: String,
    pub model: String,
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
    pub wire: Vec<WirePrim>,
}

const DEFAULT_ENDPOINTS: [(&str, Api); 3] =
    [("http://localhost:11434", Api::Ollama), ("http://localhost:1234", Api::OpenAi), ("http://localhost:8080", Api::OpenAi)];

fn agent(connect: Duration, global: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(connect))
        .timeout_global(Some(global))
        // ローカルのサーバーなので、環境変数のプロキシ設定は使わない
        .proxy(None)
        .http_status_as_error(true)
        .build()
        .into()
}

impl LlmClient {
    /// 設定に従って LLM サーバーを探す。見つからなければ None (理由は Err で返す)。
    pub fn connect(cfg: &LlmConfig) -> Result<LlmClient, String> {
        if !cfg.enabled {
            return Err("LLM は設定で無効になっています".into());
        }
        let probe = agent(Duration::from_millis(400), Duration::from_secs(3));
        let candidates: Vec<(String, Option<Api>)> = match &cfg.endpoint {
            Some(e) if !e.trim().is_empty() => vec![(e.trim().trim_end_matches('/').trim_end_matches("/v1").to_string(), None)],
            _ => DEFAULT_ENDPOINTS.iter().map(|(u, a)| (u.to_string(), Some(*a))).collect(),
        };
        let mut why = Vec::new();
        for (base, hint) in candidates {
            // API の種類が分からないときは両方試す
            let apis: Vec<Api> = hint.map(|a| vec![a]).unwrap_or_else(|| vec![Api::Ollama, Api::OpenAi]);
            for api in apis {
                match list_models(&probe, &base, api) {
                    Ok(models) => {
                        let model = match &cfg.model {
                            Some(m) if !m.trim().is_empty() => m.trim().to_string(),
                            _ => match pick_model(&models) {
                                Some(m) => m,
                                None => {
                                    why.push(format!("{base}: モデルがありません"));
                                    continue;
                                }
                            },
                        };
                        let timeout = Duration::from_secs(cfg.timeout_secs.max(5));
                        return Ok(LlmClient { api, base, model, agent: agent(Duration::from_secs(2), timeout) });
                    }
                    Err(e) => why.push(format!("{base}: {e}")),
                }
            }
        }
        Err(format!("LLM サーバーが見つかりません ({})", why.join(" / ")))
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
                let v: Value = post(&self.agent, &format!("{}/api/chat", self.base), &body)?;
                v["message"]["content"].as_str().map(str::to_string).ok_or_else(|| "応答に本文がありません".into())
            }
            Api::OpenAi => {
                let url = format!("{}/v1/chat/completions", self.base);
                let mut body = json!({
                    "model": self.model,
                    "messages": messages,
                    "temperature": 0.2,
                    "stream": false,
                    "response_format": { "type": "json_schema", "json_schema": { "name": "lyrics", "schema": schema } },
                });
                // JSON スキーマ指定に対応していないサーバーもあるので、断られたら外して送り直す
                let v: Value = match post(&self.agent, &url, &body) {
                    Ok(v) => v,
                    Err(e) if e.contains("400") || e.contains("422") => {
                        body.as_object_mut().unwrap().remove("response_format");
                        post(&self.agent, &url, &body)?
                    }
                    Err(e) => return Err(e),
                };
                v["choices"][0]["message"]["content"].as_str().map(str::to_string).ok_or_else(|| "応答に本文がありません".into())
            }
        }
    }

    /// 行のテキストをまとめて解析する。`progress(済, 全体)` が false を返したら途中でやめる。
    /// 戻り値は `lines` と同じ並びで、解析できなかった行は None。
    pub fn analyze_lines(&self, lines: &[String], batch: usize, mut progress: impl FnMut(usize, usize) -> bool) -> Vec<Option<LlmLine>> {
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
        let system = system_prompt(lines);
        let schema = schema();
        let mut got: Vec<Option<LlmLine>> = vec![None; uniq.len()];
        let batch = batch.clamp(1, 24);
        let total = uniq.len();
        let mut failures = 0;
        for (bi, chunk) in uniq.chunks(batch).enumerate() {
            if !progress(bi * batch, total) {
                break;
            }
            let user = user_prompt(chunk, lines);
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

impl LlmClient {
    /// 解析済みの歌詞に LLM の結果を重ねる。戻り値は LLM の結果を使えた行の数。
    pub fn enrich(&self, an: &mut LyricsAnalysis, batch: usize, progress: impl FnMut(usize, usize) -> bool) -> usize {
        if an.lines.is_empty() {
            return 0;
        }
        let texts: Vec<String> = an.lines.iter().map(|l| l.text.clone()).collect();
        let results = self.analyze_lines(&texts, batch, progress);
        merge(an, &results, &self.id())
    }
}

fn post(agent: &ureq::Agent, url: &str, body: &Value) -> Result<Value, String> {
    let mut res = agent.post(url).send_json(body).map_err(|e| e.to_string())?;
    res.body_mut().with_config().limit(16 * 1024 * 1024).read_json::<Value>().map_err(|e| e.to_string())
}

fn list_models(agent: &ureq::Agent, base: &str, api: Api) -> Result<Vec<String>, String> {
    let (path, list, key) = match api {
        Api::Ollama => ("/api/tags", "models", "name"),
        Api::OpenAi => ("/v1/models", "data", "id"),
    };
    let mut res = agent.get(format!("{base}{path}")).call().map_err(|e| e.to_string())?;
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

fn system_prompt(lines: &[String]) -> String {
    let numbered: Vec<String> = lines.iter().enumerate().map(|(i, l)| format!("[{i}] {l}")).collect();
    let names = |v: &[&str]| v.join("|");
    let prims: Vec<&str> = Prim::ALL.iter().map(|p| p.name()).collect();
    let motions: Vec<&str> = Motion::ALL.iter().map(|m| m.name()).collect();
    let emotions: Vec<&str> = EMOTIONS.iter().map(|e| e.0).collect();
    let actions: Vec<&str> = ACTIONS.iter().map(|e| e.0).collect();
    format!(
        r#"あなたは歌詞を読み、ミュージックビデオ用のシンプルな線画 (ワイヤーフレーム) の絵コンテを作るアシスタントです。
比喩・否定・文脈も考えて、各行の気持ちと情景を読み取ってください。出力は JSON だけにします。

各行について次を決めます:
- emotion: {emotions} のどれか
- intensity: 0〜1 (その行の激しさ・高まり)
- person: {persons} (行の主語や相手。「僕」= me、「君」= you、「僕ら」や二人 = us)
- actions: {actions} から 0〜3 個 (歌詞に表れている動きだけ)
- imagery: 行に出てくる情景の語を、歌詞の文字列からそのまま抜き出す (0〜3 個)
- wire: その行を表す線画を、部品 1〜4 個で組み立てる
  - shape: {prims}
  - x, y: 画面上の位置 (-1〜1。y は上が正。歌詞の文字が画面下に出るので y は -0.5 以上にする)
  - size: 0.1〜1
  - count: 1〜12 (雨粒・星・花びらのように同じ部品を散らすとき)
  - motion: {motions}
  主役の部品を先に、背景の部品を後に並べる。情景が無い行は気持ちを形にする (例: 孤独 = 小さな sphere を 1 つ、怒り = rays)。

例: 「夜空に星が降る 君の手を握る」 →
{{"i":0,"emotion":"love","intensity":0.6,"person":"us","actions":["fall","connect"],"imagery":["夜空","星"],"wire":[{{"shape":"sparkles","x":0,"y":0.5,"size":0.9,"count":10,"motion":"fall"}},{{"shape":"heart","x":0,"y":0,"size":0.45,"count":1,"motion":"pulse"}},{{"shape":"mountain","x":0,"y":-0.4,"size":1,"count":1,"motion":"none"}}]}}

歌詞全体:
{lyrics}"#,
        emotions = names(&emotions),
        persons = PERSONS.join("|"),
        actions = names(&actions),
        prims = names(&prims),
        motions = names(&motions),
        lyrics = numbered.join("\n"),
    )
}

fn user_prompt(chunk: &[usize], lines: &[String]) -> String {
    let list: Vec<String> = chunk.iter().map(|&i| format!("[{i}] {}", lines[i])).collect();
    format!("次の {} 行を解析して {{\"lines\":[{{\"i\":行番号, ...}}, ...]}} の形で返してください。\n{}", chunk.len(), list.join("\n"))
}

/// LLM に渡す出力の JSON スキーマ。Ollama はこれで出力を縛れる (他のサーバーでは目安)。
fn schema() -> Value {
    let e: Vec<&str> = EMOTIONS.iter().map(|e| e.0).collect();
    let a: Vec<&str> = ACTIONS.iter().map(|e| e.0).collect();
    let p: Vec<&str> = Prim::ALL.iter().map(|p| p.name()).collect();
    let m: Vec<&str> = Motion::ALL.iter().map(|m| m.name()).collect();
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
                                    "motion": { "type": "string", "enum": m }
                                },
                                "required": ["shape", "x", "y", "size", "count", "motion"]
                            }
                        }
                    },
                    "required": ["i", "emotion", "intensity", "person", "actions", "imagery", "wire"]
                }
            }
        },
        "required": ["lines"]
    })
}

/// LLM の応答を読む。コードブロックや前置きが付いていても、最初の `{` から最後の `}` までを JSON として読む。
/// 返り値は `chunk` と同じ並び。
pub fn parse_response(text: &str, chunk: &[usize]) -> Vec<Option<LlmLine>> {
    let mut out = vec![None; chunk.len()];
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
    let wire: Vec<WirePrim> = v["wire"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    let shape = Prim::parse(p["shape"].as_str()?)?;
                    Some(
                        WirePrim {
                            shape,
                            x: num(&p["x"]).unwrap_or(0.0),
                            y: num(&p["y"]).unwrap_or(0.0),
                            size: num(&p["size"]).unwrap_or(0.5),
                            count: num(&p["count"]).map(|c| c.round().clamp(1.0, 12.0) as u8).unwrap_or(1),
                            motion: p["motion"].as_str().and_then(Motion::parse).unwrap_or_default(),
                        }
                        .clamped(),
                    )
                })
                .take(5)
                .collect()
        })
        .unwrap_or_default();
    let line = LlmLine { emotion, intensity, person, actions, imagery, wire };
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
        let w = l.wire[0];
        assert_eq!((w.shape, w.x, w.size, w.count, w.motion), (Prim::Ring, 1.0, 1.0, 12, Motion::Rotate));
        assert!(r[1].is_none(), "中身の無い行は None");

        assert!(parse_response("ごめんなさい、分かりません", &[0]).iter().all(Option::is_none));
    }

    #[test]
    fn picks_a_chat_model() {
        let ms = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(pick_model(&ms(&["nomic-embed-text", "llama3.2:3b", "qwen2.5:7b"])).as_deref(), Some("qwen2.5:7b"));
        assert_eq!(pick_model(&ms(&["nomic-embed-text"])), None);
        assert_eq!(pick_model(&ms(&["my-model"])).as_deref(), Some("my-model"));
    }
}
