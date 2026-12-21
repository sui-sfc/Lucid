//! LLM 連携のテスト (接続なし)。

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
