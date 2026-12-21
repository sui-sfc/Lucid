//! LLM に送るプロンプトと JSON スキーマ。

use super::*;

pub(super) const EMOTIONS: [(&str, Emotion); 8] = [
    ("joy", Emotion::Joy),
    ("sadness", Emotion::Sadness),
    ("anger", Emotion::Anger),
    ("fear", Emotion::Fear),
    ("love", Emotion::Love),
    ("calm", Emotion::Calm),
    ("hope", Emotion::Hope),
    ("neutral", Emotion::Neutral),
];
pub(super) const ACTIONS: [(&str, Action); 13] = [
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
pub(super) const PERSONS: [&str; 4] = ["none", "me", "you", "us"];

pub(super) fn format_line_with_hint(i: usize, line: &str, music_ctx: Option<&MusicContext>) -> String {
    match music_ctx.and_then(|c| c.line_hints.get(i)).filter(|h| !h.is_empty()) {
        Some(hint) => format!("[{i}] ({hint}) {line}"),
        None => format!("[{i}] {line}"),
    }
}

pub(super) fn system_prompt(lines: &[String], music_ctx: Option<&MusicContext>) -> String {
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

pub(super) fn user_prompt(chunk: &[usize], lines: &[String], music_ctx: Option<&MusicContext>) -> String {
    let list: Vec<String> = chunk.iter().map(|&i| format_line_with_hint(i, &lines[i], music_ctx)).collect();
    format!("次の {} 行を解析して {{\"lines\":[{{\"i\":行番号, ...}}, ...]}} の形で返してください。\n{}", chunk.len(), list.join("\n"))
}

/// LLM が選べるシーンの名前 (Scene ID と "none")。
pub(super) fn scene_names() -> Vec<&'static str> {
    SceneId::ALL.iter().filter(|s| s.auto_selectable()).map(|s| s.key()).chain(["none"]).collect()
}

/// LLM に渡す出力の JSON スキーマ。Ollama はこれで出力を縛れる (他のサーバーでは目安)。
pub(super) fn schema() -> Value {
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
