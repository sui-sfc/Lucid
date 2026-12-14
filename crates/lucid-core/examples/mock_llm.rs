//! 動作確認用の「偽の LLM サーバー」。Ollama の API (`/api/tags`, `/api/chat`) の形だけを真似て、
//! あらかじめ用意した答えを返す。本物のモデルを用意できない環境 (CI など) でのテストと画面確認に使う。
//!
//! 使い方: cargo run -p lucid-core --example mock_llm -- <ポート> <答え.json>
//! 答え.json は {"歌詞の一部": {LLM が返す 1 行分の JSON}, ...} の形。どれにも当たらない行には中立の答えを返す。

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};

/// 1 接続を処理する。`answer(行番号, 歌詞)` が 1 行分の答えを作る。
pub fn handle(stream: TcpStream, answer: &dyn Fn(usize, &str) -> Value) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    if reader.read_line(&mut first).is_err() {
        return;
    }
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; len];
    let _ = reader.read_exact(&mut body);
    let path = first.split_whitespace().nth(1).unwrap_or("");
    let res = match path {
        "/api/tags" => json!({ "models": [{ "name": "nomic-embed-text" }, { "name": "mock-llm:1b" }] }),
        "/api/chat" => {
            let req: Value = serde_json::from_slice(&body).unwrap_or_default();
            let user = req["messages"][1]["content"].as_str().unwrap_or("");
            // ユーザーメッセージの "[番号] 歌詞" の行を拾って答える
            let lines: Vec<Value> = user
                .lines()
                .filter_map(|l| {
                    let rest = l.strip_prefix('[')?;
                    let (n, text) = rest.split_once("] ")?;
                    let i: usize = n.parse().ok()?;
                    let mut a = answer(i, text);
                    a["i"] = json!(i);
                    Some(a)
                })
                .collect();
            json!({ "model": req["model"], "message": { "role": "assistant", "content": json!({ "lines": lines }).to_string() }, "done": true })
        }
        _ => {
            let _ = write!(&stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
    };
    let s = res.to_string();
    let _ = write!(&stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{s}", s.len());
}

/// 答え.json を使う答え方。
pub fn from_table(table: Value) -> impl Fn(usize, &str) -> Value {
    move |_, text: &str| {
        table
            .as_object()
            .and_then(|m| m.iter().find(|(k, _)| text.contains(k.as_str())).map(|(_, v)| v.clone()))
            .unwrap_or_else(|| json!({ "emotion": "neutral", "intensity": 0.4, "person": "none", "actions": [], "imagery": [], "wire": [{ "shape": "sphere", "x": 0, "y": 0, "size": 0.4, "count": 1, "motion": "rotate" }] }))
    }
}

#[allow(dead_code)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let port = args.first().map(String::as_str).unwrap_or("11434");
    let table: Value = args.get(1).and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let answer = from_table(table);
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).expect("ポートを開けません");
    eprintln!("mock LLM: http://127.0.0.1:{port}");
    for s in listener.incoming().flatten() {
        handle(s, &answer);
    }
}
