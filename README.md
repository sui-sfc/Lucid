# Lucid

**歌詞と音楽の構造を先読みして描く、Windows 向けオーディオビジュアライザー**

再生前に曲全体を解析し、テンポ・キー・コード・曲構造 (サビの位置) と歌詞のムードから「演出の台本 (Visual Score)」を作ります。そのうえで、サビの手前で光を溜め、サビの頭で弾けさせるといった先読みの演出をします。歌詞が無い曲でも、音だけから演出を組み立てます。

### デモ動画

[![Lucid デモ動画 (YouTube)](https://img.youtube.com/vi/WdiJ_4d7Z2I/hqdefault.jpg)](https://youtu.be/WdiJ_4d7Z2I)

▶ [YouTube で見る](https://youtu.be/WdiJ_4d7Z2I) (使用楽曲: 魔王魂「シャイニングスター」)

**[⬇ Windows 版をダウンロード (最新リリース)](https://github.com/sui-sfc/Lucid/releases/latest/download/lucid-windows-x64.zip)** ・ [リリース一覧](https://github.com/sui-sfc/Lucid/releases)

- 設計と技術選定の解説: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- 要件定義書 (今後の開発方針): [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md)

### 操作画面 (Home / Library / Visual Score / Settings) と Visual Stage

操作画面 (Home・Library・Settings・ミニプレイヤー) は使いやすさを優先し、映像だけを見る **Visual Stage** は UI を最小限にしています (要件定義書の不変条件 4)。Home では映像を背景に再生中の曲と最近再生した曲を表示します。Library は SQLite に保存され、複数フォルダ・解析状態 (未解析 / 解析中 / 解析済み / 歌詞なし / 解析失敗)・検索・並べ替え・絞り込み・リスト / グリッド / アルバム表示 (アルバムをクリックすると収録曲がトラック番号順に出ます)・再生キューに対応します。アルバムアートは埋め込み画像かフォルダの `cover.jpg` などから表示し、未解析の曲は裏で順に解析しておくので、再生を待たずに始められます (設定でオフにできます)。出力デバイスも Settings で選べます。UI の見た目は **Standard** (既定) と **Cyberpunk** から選べます。

**Visual Score** 画面では、曲のエネルギー・曲構造 (イントロ / A メロ / サビ / C メロ など。推定の確からしさ付き)・コード・歌詞・感情・配色・演出をタイムラインで見られ、クリックでその位置へ移動できます。確からしさが低い区間は、役割に頼った大きな演出をせず音の特徴だけで演出します。

Visual Stage は操作画面と同じナビゲーションとミニプレイヤーを使い、マウスを止めると消えます。右上のメニューから映像・歌詞・表示モードを切り替えられます。表示モードは **Standard** / **Immersive** (端にカーソルを寄せたときだけ UI を出す) / **Fullscreen** / **Desktop** (枠のない小さな常時最前面ウィンドウ。映像をドラッグで移動) の 4 つです。歌詞は下部と中央を選べます。

Settings では、FPS の上限・垂直同期・ブルームの強さ・使う GPU・音声バッファ・解析キャッシュの上限、起動時のウィンドウと前回の曲の続き、歌詞フォルダと言語の優先、AI のプロバイダと LLM に送るデータ (歌詞は必須、曲の解析結果は選択可。曲名・ファイル・音声は送らない) を設定できます。ライブラリは「歌詞ファイルがある曲だけを取り込む」設定で曲数を絞れます。

| Home (Standard) | Library リスト表示 (Standard) |
|---|---|
| ![home](docs/images/home.jpg) | ![library list](docs/images/library_list.jpg) |
| Library グリッド表示 (Cyberpunk テーマ) | Settings |
| ![library grid cyberpunk](docs/images/library_grid_cyberpunk.jpg) | ![settings](docs/images/settings.jpg) |
| Visual Score | Visual Stage (操作 UI と右上メニューを表示中) |
| ![visual score](docs/images/score.jpg) | ![stage](docs/images/stage_dock.jpg) |
| 曲解析連動カットイン歌詞 (左スライド帯 × 電脳コア) | ドロップ中央インパクト (ワイド帯 × 交差する刃) |
| ![cutin left](docs/images/cutin_left.jpg) | ![cutin impact](docs/images/cutin_impact.jpg) |

### サイバーパンク表現 (CYBER WIRE / CYBER GRID / テーマ切替)

2 段 HDR ピラミッドブルーム・3D ネオン透視グリッド・メガシティ FFT スカイライン・色収差/グリッチ・ホログラムワイヤー・先読みセクションタイムライン HUD を組み合わせたサイバーパンク空間で描画します。`V` でモード、`T` でカラーテーマ、`G` でエフェクト強度をいつでも切り替えられます。

| CYBER WIRE × CYBERPUNK (電脳コア) | CYBER WIRE × NEON TOKYO × OVERDRIVE (刃) |
|---|---|
| ![cyber wire](docs/images/cyber_wire.jpg) | ![cyber blade](docs/images/cyber_blade.jpg) |
| CYBER GRID × CYBERPUNK (時計歯車) | CYBER WIRE × NETRUNNER (鏡プリズム×2) |
| ![cyber grid](docs/images/cyber_grid.jpg) | ![cyber matrix](docs/images/cyber_matrix.jpg) |

### ワイヤーモード (歌詞のモチーフ・動きの対応例)

歌詞の 1 行ごとに、言葉から選んだ形を 3D の線で描きます。線は歌に合わせて一筆書きのように伸び、感情や動きの語で変形します。

| 「静かな街で 涙がこぼれる」→ 街並み・悲しみ | 「君と二人 手を繋いで走る」→ 2 つの形が並んで繋がる |
|---|---|
| ![city](docs/images/wire_city.jpg) | ![us](docs/images/wire_us.jpg) |
| 「輝け 空に 響け この声」(サビ) → 光る球が膨らむ | 「Dance in the fire, we are free!」→ 2 つの炎が踊る |
| ![sun](docs/images/wire_sun.jpg) | ![fire](docs/images/wire_fire.jpg) |
| 「硝子の 心が 壊れた 夜」→「壊れた」の瞬間にハートが砕ける | 「花びらが舞う 春の風」→ 花が開いて揺れる |
| ![break](docs/images/wire_break.jpg) | ![flower](docs/images/wire_flower.jpg) |

### ローカル LLM の絵コンテ・自由図形生成 (任意)

手元で LLM サーバー (Ollama など) が動いていれば、LLM が**音楽解析結果 (BPM・キー・コード進行・区間・エネルギー・転調) と歌詞**を読み、24 種の既製部品だけでなく**用意されていないモチーフも自由な 3D ワイヤーフレーム (`shape: "custom"`) として描き下ろします**。LLM が返したシンプルな 2D/3D 制御点に Catmull-Rom スプライン補間と 5 種の立体化モディファイア (`mirror_x` 左右対称・`lathe` 回転体・`radial` 6 回放射・`extrude` 3D 押し出し・`none`) を自動適用するため、7B クラスのローカルモデルでも翼・傘・砂時計・魔法陣・鳥居・鍵などの造形が破綻なく立体描画されます。

| 自由図形 `extrude` + `smooth`: 「赤い傘をさして雨の中を歩く」→ 傘 + 雨 | 自由図形 `radial` + `smooth`: 「光る魔法陣が未来を照らす」→ 魔法陣 + きらめき |
|---|---|
| ![llm custom umbrella](docs/images/llm_custom_umbrella.jpg) | ![llm custom magic circle](docs/images/llm_custom_magic_circle.jpg) |
| 「静かな街で 涙がこぼれる」→ 雫×3 (落ちる) + ビル×7 | 「君と二人 手を繋いで走る」→ ハート×2 (回り合う) + 地面の格子 |
| ![llm city](docs/images/llm_city.jpg) | ![llm us](docs/images/llm_us.jpg) |
| 「輝け 空に 響け この声」→ 光線 (脈打つ) + 輪 (回る) + きらめき (昇る) | 「花びらが舞う 春の風」→ 花×6 (漂う) + 木 (揺れる) + 波 |
| ![llm sun](docs/images/llm_sun.jpg) | ![llm flower](docs/images/llm_flower.jpg) |

※ これらの画像は、本物の LLM ではなくテスト用の手書き絵コンテ / 偽の LLM サーバー (`examples/mock_llm.rs`) の出力を実レンダラで描画したものです。開発環境から LLM のモデルをダウンロードできなかったため、実モデルが返す造形精度は未計測です。

### オーロラモード (V キーで切替)

| ヴァース (歌詞「雨」→ 雨の粒子) | サビ前の溜め (BuildUp) |
|---|---|
| ![verse](docs/images/verse.jpg) | ![buildup](docs/images/buildup.jpg) |
| **サビ頭のドロップ (衝撃波)** | **2 回目のサビ (歌詞「花びら」→ 花びらの粒子)** |
| ![drop](docs/images/drop.jpg) | ![chorus](docs/images/chorus.jpg) |

※ 合成したデモ曲 (124 BPM / C メジャー) と自作の LRC を、ソフトウェアレンダラで描画したもの

## ダウンロード

**[最新リリースの zip をダウンロード](https://github.com/sui-sfc/Lucid/releases/latest/download/lucid-windows-x64.zip)** して展開し、`lucid.exe` を起動します (ログイン不要)。過去の版や変更点は [Releases ページ](https://github.com/sui-sfc/Lucid/releases) にあります。

開発中の最新版 (リリース前) を試すとき:
1. GitHub のリポジトリの **Actions** タブを開く
2. 「Windows build」の最新の成功した実行 (緑のチェック) を開く
3. ページ下部の **Artifacts** にある `lucid-windows-x64` をダウンロードして展開する (GitHub へのログインが必要)

リリースは `v0.1.0` のようなタグを打つと自動で作られ、zip が添付されます。タグを打つ前に、ルートの `Cargo.toml` の `version` をタグと同じ番号にしておいてください (exe のプロパティに出るバージョンになります)。
署名していない exe なので、初回は Windows SmartScreen の警告が出ることがあります (「詳細情報」→「実行」)。

## 使い方

1. `lucid.exe` を起動する (Home 画面が開きます。起動時の画面は設定で変えられます)
2. Library の `+ フォルダ` ボタンまたはフォルダのドラッグ＆ドロップで音楽フォルダを追加する (複数可。すべての音声ファイルを一覧化し、`歌詞ありのみ` で歌詞ファイル付きの曲に絞り込めます)
3. 一覧の曲をダブルクリックすると解析 (数秒) のあと再生が始まります。右クリックで「次に再生」「キューに追加」ができます。ミニプレイヤーの `ステージ` ボタンまたは `Tab` キーで映像だけの Visual Stage へ移ります
4. 音量は自動で記憶され、次の曲や次回起動時にもそのまま引き継がれます。表示・再生・ライブラリ・LLM などの設定は Settings (`Ctrl+,`) で変えられます

単体の音声ファイル (MP3 / FLAC / WAV / OGG / Opus / M4A / AIFF など) をドラッグ＆ドロップ、または `Ctrl+O` / `+ ファイル` から直接開くこともできます。歌詞が無い場合は LRCLIB (無料・登録不要の歌詞データベース) を曲名で検索します。

| キー | 動作 |
|---|---|
| Ctrl+1 / Ctrl+2 / Ctrl+3 / Ctrl+4 | Home / Library / Visual Stage / Visual Score |
| Ctrl+, | Settings |
| Tab | 操作画面と Visual Stage の切替 |
| Ctrl+F | ライブラリ検索ボックスへフォーカス |
| Space | 再生 / 一時停止 |
| ← / → | 5 秒戻る / 進む |
| ↑ / ↓ | 音量 (自動記憶して次の曲・次回起動へ引き継ぎ) |
| M | ミュート切替 |
| [ / ] | 前の曲 / 次の曲 |
| F / F11 | 全画面 |
| Esc | 全画面解除 / Visual Stage を抜ける |
| Ctrl+O / Ctrl+Shift+O | 音声ファイルを開く / フォルダを追加 |
| V | 表示モード切替 (`CYBER WIRE` / `CYBER GRID` / `AURORA`) |
| T | カラーテーマ切替 (`CYBERPUNK` / `NEON TOKYO` / `NETRUNNER` / `ORIGINAL`) |
| G | ポストエフェクト強度切替 (`NORMAL` / `OVERDRIVE` / `MINIMAL`) |
| L | 歌詞の表示切替 |
| H | テレメトリ HUD・先読みタイムラインの表示切替 |
| R | 解析をやり直す |

V / T / G / H / L / R / F は Visual Stage でだけ効きます (操作画面では文字入力と衝突しないように無効)。

コマンドライン: `lucid.exe [音声ファイルまたはフォルダ] [--offline] [--reanalyze] [--start 秒] [--no-llm] [--llm-endpoint URL] [--llm-model 名前] [--llm-api-key KEY] [--mode wire|grid|aurora] [--theme cyberpunk|tokyo|matrix|original] [--fx normal|overdrive|minimal]`
- `--offline`: 歌詞のネット検索をしない (設定した LLM / API は使う)
- `--reanalyze`: 解析キャッシュを使わない
- `--start 秒`: 指定した位置から再生する
- `--no-llm`: AI / LLM 解析を使わない
- `--llm-endpoint URL` / `--llm-model 名前` / `--llm-api-key KEY`: 使う API の URL・モデル名・認証キーを指定する (設定ファイルより優先)
- `--mode` / `--theme` / `--fx`: 起動時の表示モード・カラーテーマ・ポストエフェクト強度を指定する (`V` / `T` / `G` キーや GUI での変更は設定ファイルへ自動保存)

### AI / LLM で歌詞解析＆自由図形生成する (任意: 外部 API / ローカル両対応)

無くても動きます (辞書ベースの解析になります)。外部の OpenAI 互換 API (自前ホストの Qwen / vLLM / Ollama リモート / OpenAI / Gemini / OpenRouter / DashScope / Groq 等)・Anthropic API・ローカル Ollama のいずれにも対応しています。

#### 外部 API (友人の Qwen サーバー・クラウド API 等) を指定して使う場合
1. Settings (`Ctrl+,`) の `AI` を開く
2. `URL`・`モデル`・`API キー` を入力する (`Ctrl+V` で貼り付け可。URL とモデルは `config.json` に、**API キーは Windows の資格情報マネージャーに**保存され、設定ファイルには平文で残りません。v0.1 で `config.json` に保存したキーは起動時に自動で移します)
   - OpenAI 互換サーバー (`https://.../v1` や `https://.../v1/chat/completions`)、リモート Ollama (`http://ホスト:11434`)、Gemini (`https://generativelanguage.googleapis.com/v1beta/openai`)、Anthropic (`https://api.anthropic.com`) のいずれも自動判別します
   - Qwen3 / QwQ などの `<think>...</think>` 思考タグ付き応答も自動で除去して JSON を読み取ります
   - API キーは環境変数 (`LUCID_LLM_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `ANTHROPIC_API_KEY`, `OPENROUTER_API_KEY`, `DASHSCOPE_API_KEY` 等) からも自動読み込みできます
3. `接続テスト` ボタンで疎通確認し、`OK: OpenAI互換 // qwen...` と出れば準備完了です

#### ローカル LLM (Ollama 等) を使う場合
1. [Ollama](https://ollama.com) をインストールし、モデルを取得する (`ollama pull qwen2.5:7b` など)
2. `URL` と `MODEL` を空 (`AUTO`) のまま Lucid で曲を開くと、Ollama (`localhost:11434`) / LM Studio (`localhost:1234`) / llama.cpp (`localhost:8080`) を自動で見つけて使います

- **再生はすぐ始まります**: まず辞書の解析で再生を始め、裏で AI が音楽解析結果と歌詞から自由図形を含む絵コンテを生成し終えたら差し替えます。結果はキャッシュされるので 2 回目からは待ちません
- **設定ファイル**: `%APPDATA%\Lucid\config.json` (初回起動時に作られます。Settings 画面からも編集可能)
  ```json
  {
    "llm": { "enabled": true, "endpoint": null, "model": null, "api_key": null, "timeout_secs": 180, "batch": 8 },
    "visual": { "mode": "cyberwire", "theme": "cyberpunk", "fx": "normal", "motion": "balanced", "lyric_kinetic": true, "show_hud": true, "show_lyrics": true },
    "audio": { "volume": 0.85, "repeat": "all", "shuffle": false, "auto_next": true },
    "library": { "folder": null, "lyrics_only": true, "recursive": true },
    "analysis": { "offline": false }
  }
  ```
  `model` が空なら、サーバーにあるモデルから Qwen → Gemma → Llama → Mistral → Phi の順に選びます (埋め込み専用モデルは除外)
- 前に辞書で解析した曲は、LLM 有効化後に自動で再解析されます。モデルや API を切り替えたときは Visual Stage の R キーまたは Settings › AI の `再生中の曲を解析し直す` で解析し直してください

## ビルド

Rust (stable、1.85 以降) が必要です。

```powershell
# Windows 上で
cargo build --release
# 出力: target\release\lucid.exe
```

Linux / WSL から Windows 用にクロスビルドする場合:

```bash
rustup target add x86_64-pc-windows-gnu
sudo apt install gcc-mingw-w64-x86-64
cargo build --release --target x86_64-pc-windows-gnu
```

解析だけを試す CLI (GPU 不要):

```bash
cargo run --release -p lucid-core --bin lucid-analyze -- song.mp3 --json score.json
```

テスト:

```bash
cargo test --release --workspace
```

## 構成

```
crates/
  lucid-core/   解析エンジン (デコード・特徴量・歌詞・演出・Visual Score)
  lucid/        Windows アプリ (再生・サイバーパンクデッキ UI・HDR 描画・歌詞表示)
docs/
  ARCHITECTURE.md  設計と技術選定の解説
  REQUIREMENTS.md  要件定義書 (今後の開発方針と受け入れ基準)
```

## ロードマップ

- [x] ローカル音声ファイルの再生と事前解析、音量の自動記憶＆次曲/次回起動引き継ぎ
- [x] フォルダ指定による音楽ライブラリ一覧 (既定で歌詞ファイルありのみ読み込み・インクリメンタル検索・連続再生/シャッフル/リピート)
- [x] テンポ (高速アニソン倍速補正) / ビート / 拍子 (3/4・4/4) / キー / 拡張コード (7th・sus4・dim) / コード進行 (王道・丸サ・小室等) / 転調 / 曲構造 / HPSS 音源分離の推定
- [x] LRC 歌詞 (拡張 LRC の単語タイミング対応) と LRCLIB からの取得
- [x] 歌詞のムード・モチーフ解析 (アニソン・ボカロ・サイバーパンク頻出語を含む約 1,000 語のオフライン辞書)
- [x] 歌詞の行ごとの感情・動き・人称・繰り返しの解析と、それに沿ったワイヤーアニメーション
- [x] ローカル LLM (Ollama / LM Studio / llama.cpp server) による音楽解析＋歌詞連動の絵コンテ＆自由図形 3D ワイヤー生成 (`custom` + 対称/回転体/放射/押し出し/スプライン補間)
- [x] 先読み演出 (溜め・ドロップ・転調) と先読みセクションタイムライン HUD
- [x] 2 段 HDR ピラミッドブルーム・色収差・グリッチのポストエフェクト、サイバーパンク空間モード、4 種のカラーテーマ
- [x] v0.2: 操作画面の刷新 (egui の Home / Library / Settings・ミニプレイヤー)・SQLite ライブラリ (解析状態 5 種)・再生キュー・Standard / Cyberpunk テーマ・API キーの資格情報マネージャー保存・アルバムアート・裏での一括解析・出力デバイスの選択・リアルタイム Peak / Spectral Flux / Stereo Width
- [x] Visual Score 画面 (閲覧・プレビュー)、サビ / C メロの推定と確からしさ、Stage の表示モード 4 種、描画と性能の設定、解析のキャンセル、GPU デバイスロストからの復帰
- [ ] v0.3: Scene Layer (雨の都市・深海・星空) と Wire の合成、感情ベクトルと情景の解析
- [x] 表示言語の切り替え (自動 / 日本語 / English)
- 外部プレイヤー連携は当面行いません
- 詳細は [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md) の 14 章

## ライセンス

[MIT License](LICENSE) © 2026 sui-sfc

作者 (sui-sfc) の著作権表示とライセンス文を残せば、商用・非商用を問わず自由に使用・改変・再配布できます。

使用しているライブラリ・フォント・サービス・素材は [CREDITS.md](CREDITS.md)、依存クレートのライセンス全文は [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) にあります。
