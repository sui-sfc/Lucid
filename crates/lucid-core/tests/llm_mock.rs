//! 偽の LLM サーバー (examples/mock_llm.rs) を立てて、接続・問い合わせ・結果の合成までを通しで確かめる。

#[path = "../examples/mock_llm.rs"]
mod mock;

use lucid_core::lyrics::lexicon::{Action, Emotion, Person};
use lucid_core::lyrics::llm::{LlmClient, LlmConfig};
use lucid_core::lyrics::{self, LyricsSource, lrc};
use lucid_core::sketch::{Motion, Prim, Symmetry};
use serde_json::json;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn enrich_with_mock_server() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let calls = Arc::new(AtomicUsize::new(0));
    let c2 = calls.clone();
    std::thread::spawn(move || {
        let answer = mock::from_table(json!({
            "硝子の心": { "emotion": "sadness", "intensity": 0.9, "person": "me", "actions": ["break"], "imagery": ["硝子", "夜"],
                         "wire": [{ "shape": "heart", "x": 0, "y": 0.1, "size": 0.6, "count": 1, "motion": "scatter" },
                                  { "shape": "moon", "x": 0.7, "y": 0.6, "size": 0.25, "count": 1, "motion": "none" }] },
            "君と二人": { "emotion": "love", "intensity": 0.6, "person": "us", "actions": ["connect"], "imagery": [],
                         "wire": [{ "shape": "custom", "label": "wings", "symmetry": "mirror_x", "smooth": true,
                                    "paths": [[[0.1, 0.0], [0.5, 0.6], [0.9, 0.8], [0.5, -0.2]]],
                                    "x": 0, "y": 0.1, "size": 0.7, "count": 1, "motion": "sway" }] }
        }));
        for s in listener.incoming().flatten() {
            if c2.fetch_add(1, Ordering::SeqCst) > 100 {
                break;
            }
            mock::handle(s, &answer);
        }
    });

    let cfg = LlmConfig { endpoint: Some(format!("http://127.0.0.1:{port}")), batch: 2, ..Default::default() };
    let client = LlmClient::connect(&cfg).expect("偽サーバーにつながるはず");
    // 埋め込みモデルは飛ばして、会話用のモデルを選ぶ
    assert_eq!(client.model, "mock-llm:1b");

    let text = "[00:01.00]君と二人 歩く\n[00:05.00]硝子の心が壊れた夜\n[00:10.00]君と二人 歩く\n[00:14.00]ラララ\n[00:18.00]";
    let mut an = lyrics::analyze(LyricsSource::Synced { lines: lrc::parse(text).unwrap(), origin: "test".into() }, 20.0);
    assert_eq!(an.analyzer, "lexicon");
    let before = calls.load(Ordering::SeqCst);
    let mut seen = Vec::new();
    let used = client.enrich(&mut an, cfg.batch, |d, t| {
        seen.push((d, t));
        true
    });
    assert_eq!(used, 4);
    // 繰り返しの行は 1 回しか聞かないので、ユニークな 3 行を 2 行ずつ = 2 回の問い合わせ
    assert_eq!(calls.load(Ordering::SeqCst) - before, 2);
    assert_eq!(seen.last(), Some(&(3, 3)));
    assert_eq!(an.analyzer, "llm:mock-llm:1b");

    let l1 = &an.lines[1];
    assert_eq!(l1.emotion, Emotion::Sadness);
    assert_eq!(l1.person, Some(Person::Me));
    assert!(l1.actions.contains(&Action::Break));
    assert_eq!(l1.sketch.len(), 2);
    assert_eq!((l1.sketch[0].shape, l1.sketch[0].motion), (Prim::Heart, Motion::Scatter));
    // 「硝子」は辞書で強調済みでなくても、LLM の情景の語として強調される
    assert!(l1.highlights.iter().any(|h| &l1.text[h.start..h.end] == "硝子"), "{:?}", l1.highlights);

    // 自由図形 (wings / mirror_x / smooth) がそのまま絵コンテに載る
    assert_eq!(an.lines[0].person, Some(Person::Us));
    assert_eq!(an.lines[0].sketch[0].shape, Prim::Custom);
    assert_eq!(an.lines[0].sketch[0].display_name(), "wings");
    assert_eq!(an.lines[0].sketch[0].custom.as_ref().unwrap().symmetry, Symmetry::MirrorX);
    assert_eq!(an.lines[2].sketch, an.lines[0].sketch, "繰り返しの行は同じ絵コンテ");
    assert_eq!(an.lines[3].sketch[0].shape, Prim::Sphere, "表に無い行は偽サーバーの既定の答え");

    // 演出家は絵コンテをワイヤーの場面に写す
    let wire_has_sketch = |an: &lyrics::LyricsAnalysis| an.lines.iter().all(|l| !l.sketch.is_empty());
    assert!(wire_has_sketch(&an));
}

#[test]
fn no_server_is_a_clean_error() {
    // 使われていないポートを探して、そこにつなごうとする
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let cfg = LlmConfig { endpoint: Some(format!("http://127.0.0.1:{port}")), ..Default::default() };
    let t = std::time::Instant::now();
    assert!(LlmClient::connect(&cfg).is_err());
    assert!(t.elapsed().as_secs_f32() < 3.0, "見つからないときはすぐ諦める");
    assert!(LlmClient::connect(&LlmConfig { enabled: false, ..Default::default() }).is_err());
}

#[test]
fn openai_compat_bearer_auth_and_qwen3_think_tags() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;

    fn serve_once(stream: TcpStream, require_token: &str, disable_models: bool) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut first = String::new();
        if reader.read_line(&mut first).is_err() {
            return;
        }
        let mut len = 0usize;
        let mut auth = String::new();
        loop {
            let mut h = String::new();
            if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                break;
            }
            let lower = h.to_ascii_lowercase();
            if let Some(v) = lower.strip_prefix("content-length:") {
                len = v.trim().parse().unwrap_or(0);
            } else if lower.starts_with("authorization:") {
                auth = h.split_once(':').map(|(_, v)| v.trim().to_string()).unwrap_or_default();
            }
        }
        let mut body = vec![0u8; len];
        let _ = reader.read_exact(&mut body);
        if auth != format!("Bearer {require_token}") {
            let _ = write!(&stream, "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
        let path = first.split_whitespace().nth(1).unwrap_or("");
        let (status, payload) = match path {
            "/v1/models" if !disable_models => ("200 OK", json!({ "data": [{ "id": "qwen3-32b" }] }).to_string()),
            "/v1/models" => ("404 Not Found", "{}".to_string()),
            "/v1/chat/completions" => {
                let content = "<think>draft {\"ignored\": 1}</think>\n{\"lines\":[{\"i\":0,\"emotion\":\"joy\",\"intensity\":0.85,\"person\":\"us\",\"actions\":[\"shine\"],\"imagery\":[\"星\"],\"wire\":[{\"shape\":\"star\",\"x\":0,\"y\":0.2,\"size\":0.6,\"count\":1,\"motion\":\"pulse\"}]}]}";
                ("200 OK", json!({ "choices": [{ "message": { "content": content } }] }).to_string())
            }
            _ => ("404 Not Found", "{}".to_string()),
        };
        let _ = write!(
            &stream,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        );
    }

    // 1) Bearer 認証あり OpenAI 互換 API (キーなしは 401、キーありで接続＆Qwen3 <think> 付き応答を解析)
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for (idx, s) in listener.incoming().flatten().enumerate() {
            if idx > 8 {
                break;
            }
            serve_once(s, "friend-qwen-secret", false);
        }
    });

    let bad_cfg = LlmConfig {
        endpoint: Some(format!("http://127.0.0.1:{port}/v1")),
        api_key: Some("wrong-key".into()),
        ..Default::default()
    };
    let err = LlmClient::connect(&bad_cfg).err().expect("誤った API キーはエラー");
    assert!(err.contains("401"), "401 認証エラーを返すはず: {err}");

    let good_cfg = LlmConfig {
        endpoint: Some(format!("http://127.0.0.1:{port}/v1")),
        api_key: Some("friend-qwen-secret".into()),
        ..Default::default()
    };
    let client = LlmClient::connect(&good_cfg).expect("正しい Bearer キーで接続できるはず");
    assert_eq!(client.model, "qwen3-32b");
    let mut an = lyrics::analyze(
        LyricsSource::Synced { lines: lrc::parse("[00:01.00]星が光る夜\n[00:05.00]").unwrap(), origin: "t".into() },
        8.0,
    );
    let used = client.enrich(&mut an, 4, |_, _| true);
    assert_eq!(used, 1);
    assert_eq!(an.lines[0].emotion, Emotion::Joy);
    assert_eq!(an.lines[0].sketch[0].shape, Prim::Star);

    // 2) `/v1/models` が 404 でも、モデル名が明示されていれば直接チャットエンドポイントで動く
    let listener2 = TcpListener::bind("127.0.0.1:0").unwrap();
    let port2 = listener2.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for (idx, s) in listener2.incoming().flatten().enumerate() {
            if idx > 6 {
                break;
            }
            serve_once(s, "direct-key", true);
        }
    });
    let direct_cfg = LlmConfig {
        endpoint: Some(format!("http://127.0.0.1:{port2}/v1/chat/completions")),
        model: Some("qwen3-32b".into()),
        api_key: Some("direct-key".into()),
        ..Default::default()
    };
    let client2 = LlmClient::connect(&direct_cfg).expect("/models が 404 でもモデル指定なら直接接続できるはず");
    assert_eq!(client2.model, "qwen3-32b");
}

#[test]
fn api_key_is_never_sent_over_plain_http_to_remote_hosts() {
    let cfg = LlmConfig { endpoint: Some("http://example.com:8000/v1".into()), api_key: Some("sk-secret".into()), ..Default::default() };
    let err = LlmClient::connect(&cfg).err().expect("http の外部ホストにキーは送らない");
    assert!(err.contains("https://"), "{err}");
    assert!(!err.contains("sk-secret"), "エラー文にキーを含めない: {err}");
}
