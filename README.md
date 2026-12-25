# Lucid — SCAN CITY

**曲を先読みして、線画の夜の街を一曲かけて飛ぶ。Windows 向けオーディオビジュアライザー**

![SCAN CITY: サビで走査の光が満ちた街の上を飛び、歌詞「遠くまで」を縦書きで刻む](docs/images/scan_hero.jpg)

**[⬇ Windows 版をダウンロード (最新リリース)](https://github.com/sui-sfc/Lucid/releases/latest/download/lucid-windows-x64.zip)** ・ [リリース一覧](https://github.com/sui-sfc/Lucid/releases) ・ ▶ [デモ動画 (YouTube)](https://youtu.be/DRD5BuF_3Vg)

### デモ動画 (SCAN CITY・4K)

[![Lucid SCAN CITY デモ動画 (YouTube)](https://img.youtube.com/vi/DRD5BuF_3Vg/maxresdefault.jpg)](https://youtu.be/DRD5BuF_3Vg)

▶ [YouTube で見る](https://youtu.be/DRD5BuF_3Vg)

## SCAN CITY

曲ごとに 3D 線画の街をまるごと組み立て、その上をカメラが飛び、光の走査線が街をなぞっていくモードです。リアルタイムの音量に反応するだけではなく、再生前に曲全体を解析して作った**演出の台本 (Visual Score)** から、どこで歌詞を刻み、どこで街を光らせ、どこで暗転させるかを前もって決めています。だから曲の展開と映像の展開がそろいます。

- **一曲で一本の飛行ルート**: 曲の頭から終わりまで、カットを切らずに 1 本のショットで街を飛び抜けます。サビではビルの谷間を低空で疾走し、最後は上昇しながら街の明かりが落ちて終わります
- **歌詞を街に刻む**: 歌詞は時刻どおりに、光の点の文字で街に刻みます。見下ろすときは屋上と通りに投影し、ビルの谷間では 1 語ずつ前方の壁や路面に刻み継ぎます。日本語は谷間の奥のビルに縦看板のように縦書きで刻みます
- **ブレイクで停電**: 間奏や山場直前の静かな区間で街の明かりが一斉に落ち、次の区間の頭で遠くの端から 2 拍で一気に点きます
- **走査の光**: セクションの頭で光の前線が広がり、壁を登って屋上を渡ります。走査の形 (同心円 / 光の壁 / 昇る水平面) と描き方 (線画 / 透視 / 点群 / 等高線 / スペアナ) と配色をセクションごとに選び、山場は拍に合わせて光を打ち直します
- **生きている街**: 通りには人と車が流れ、線路には電車が走ります。サビではアルバムアートを街に投影します
- **街は曲から生まれる**: 同じ曲なら同じ街、シークしても同じ絵になります。テンポと曲調で飛ぶ速さも変わります

| 曲の頭: 組み上がる街に歌詞を投影 | ビルの谷間では日本語を縦書きで刻む |
|---|---|
| ![lyric overhead](docs/images/scan_lyric_overhead.jpg) | ![lyric vertical](docs/images/scan_lyric_vertical.jpg) |
| サビ: 谷間を低空で疾走 | 低空で街へ飛び込む |
| ![chorus canyon](docs/images/scan_chorus_canyon.jpg) | ![low flight](docs/images/scan_low_flight.jpg) |
| 走査の光が街を渡っていく | 最後は上昇しながら停電して終わる |
| ![sweep](docs/images/scan_sweep.jpg) | ![ending blackout](docs/images/scan_ending_blackout.jpg) |

※ SCAN CITY の画像は、テスト用の合成曲 (128 BPM) と自作の日本語歌詞で、v0.5.0 の実レンダラ (wgpu / WGSL) をそのまま書き出したものです。

Visual Stage で `V` キーを押すと SCAN CITY に切り替わります (`--mode scancity` で起動時から選ぶこともできます)。歌詞の刻印と飛行ルートは Settings でそれぞれオフにできます。

## 曲を先読みする仕組み

再生前に曲全体を解析し、テンポ・拍・キー・コード・曲構造 (イントロ / A メロ / サビ / C メロなど。推定の確からしさ付き) と歌詞のムードから Visual Score を作ります。サビの手前で光を溜めてサビの頭で弾けさせる、ブレイクで暗転させるといった演出は、この台本を先に読んでいるからできます。歌詞が無い曲でも、音だけから演出を組み立てます。LLM (任意) は演出の方針を決めるディレクター役で、映像そのものは Rust と WGSL のレンダラが描きます。

- 設計と技術選定の解説: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- 要件定義書 (今後の開発方針): [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md)

## ほかの映像モード

SCAN CITY のほかに、歌詞の言葉から選んだ形を 3D の線で描く **CYBER WIRE**、ネオンの透視グリッドとスカイラインの **CYBER GRID**、光の粒子の **AURORA** があります。`V` でモード、`T` でカラーテーマ、`G` でエフェクト強度を切り替えます。

| CYBER WIRE (歌詞「壊れた」の瞬間にハートが砕ける) | CYBER GRID |
|---|---|
| ![wire break](docs/images/wire_break.jpg) | ![cyber grid](docs/images/cyber_grid.jpg) |
| AURORA (サビ頭のドロップ) | LLM が描き下ろした自由図形 (「赤い傘をさして雨の中を歩く」→ 傘 + 雨) |
| ![aurora drop](docs/images/drop.jpg) | ![llm umbrella](docs/images/llm_custom_umbrella.jpg) |

手元やクラウドの LLM を設定すると、LLM が音楽解析結果と歌詞を読んで絵コンテを作り、用意されていないモチーフも 3D ワイヤーフレームとして描き下ろします (下の「AI / LLM で歌詞解析＆自由図形生成する」を参照)。

## プレイヤーとしての画面

ライブラリや設定は使いやすさを優先し、映像を見る **Visual Stage** は UI を極力消しています。Stage の UI はマウスを止めると消え、表示モードは 標準 / 没入 (端にカーソルを寄せたときだけ UI を出す) / 全画面 / 小窓 (枠のない小さな常時最前面ウィンドウ) から選べます。

| Home (映像を背景に、再生中の曲と最近の曲) | Visual Stage (操作 UI を表示中) |
|---|---|
| ![home](docs/images/home.jpg) | ![stage](docs/images/stage.jpg) |
| Library (Cyberpunk テーマ) | Visual Score (曲の構造・コード・歌詞・演出のタイムライン) |
| ![library](docs/images/library_grid_cyberpunk.jpg) | ![visual score](docs/images/score.jpg) |
| Settings (一般とディスプレイ) | |
| ![settings](docs/images/settings.jpg) | |

- **Library**: SQLite に保存。複数フォルダ・解析状態 (未解析 / 解析中 / 解析済み / 歌詞なし / 解析失敗)・検索・並べ替え・絞り込み・リスト / グリッド / アルバム表示・再生キュー。アルバムアートは埋め込み画像か `cover.jpg` などから表示し、未解析の曲は裏で順に解析しておきます。「歌詞ファイルがある曲だけを取り込む」設定もあります
- **Visual Score**: 曲のエネルギー・曲構造・コード・歌詞・感情・配色・演出をタイムラインで見られ、クリックでその位置へ移動できます
- **動画の書き出し (Windows)**: Library の右クリックか Visual Score の「動画を書き出す…」で、曲を MP4 (H.264 / HEVC + AAC) にします。1080p / 1440p / 4K、30 / 60 fps、ビットレート、歌詞と計器表示の有無を選べます。実時間ではなく 1 コマずつ描くので、画面録画と違ってコマ落ちしません。エンコードは Windows の Media Foundation と GPU のハードウェアエンコーダーを使います (ffmpeg 不要)
- **Settings**: 「ディスプレイ」では起動時のウィンドウ・全画面にするモニター・ウィンドウの枠・ステージの表示モード・文字の大きさ・FPS の上限・垂直同期・FPS 表示をまとめて設定できます。ほかにブルーム・使う GPU・音声バッファ・出力デバイス・解析キャッシュ、歌詞フォルダと言語、AI のプロバイダと LLM に送るデータ (歌詞は必須、曲の解析結果は選択可。曲名・ファイル・音声は送らない)、UI のテーマ (Standard / Cyberpunk) と表示言語 (日本語 / English)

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
| V | 表示モード切替 (`CYBER WIRE` / `CYBER GRID` / `AURORA` / `SCAN CITY`) |
| T | カラーテーマ切替 (`CYBERPUNK` / `NEON TOKYO` / `NETRUNNER` / `ORIGINAL`) |
| G | ポストエフェクト強度切替 (`NORMAL` / `OVERDRIVE` / `MINIMAL`) |
| L | 歌詞の表示切替 |
| H | テレメトリ HUD・先読みタイムラインの表示切替 |
| R | 解析をやり直す |

V / T / G / H / L / R / F は Visual Stage でだけ効きます (操作画面では文字入力と衝突しないように無効)。

コマンドライン: `lucid.exe [音声ファイルまたはフォルダ] [--offline] [--reanalyze] [--start 秒] [--no-llm] [--llm-endpoint URL] [--llm-model 名前] [--llm-api-key KEY] [--mode wire|grid|aurora|scancity] [--theme cyberpunk|tokyo|matrix|original] [--fx normal|overdrive|minimal]`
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

Rust (最新の stable) が必要です (let-chains などを使うので 1.88 より前では通りません)。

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

テストと静的チェック (CI と同じ):

```bash
cargo test --release --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

開発中の確認は開発ビルドが速いです (差分ビルドは数秒。`--release` は最適化のぶん 1 分以上かかります):

```bash
cargo run -p lucid -- song.mp3
```

開発ビルドでは **シェーダーのホットリロード** が効きます。`crates/lucid/src/shaders/*.wgsl` や `crates/lucid-city/src/shaders/city.wgsl` を保存すると、アプリを再起動せずにその場で見た目が変わります (曲の位置もそのまま)。文法の誤りなどがあれば前のシェーダーのまま描き続け、エラーの場所をコンソールに出します。リリースビルドは exe に埋め込んだシェーダーだけを使い、ファイルは読みません。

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
- [x] v0.3: Scene Layer (雨の都市・深海・星空) と Wire の合成、感情ベクトルと情景の解析
- [x] SCAN CITY: 曲から組み立てる線画の街・走査・歌詞の刻印 (日本語は縦書き)・ブレイクの停電・カットなしの一本の飛行ルート・人と車と電車
- [x] 表示言語の切り替え (自動 / 日本語 / English)
- [x] 動画の書き出し (4K / 60 fps の MP4、コマ落ちなし)
- 外部プレイヤー連携は当面行いません
- 詳細は [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md) の 14 章

## ライセンス

[MIT License](LICENSE) © 2026 sui-sfc

作者 (sui-sfc) の著作権表示とライセンス文を残せば、商用・非商用を問わず自由に使用・改変・再配布できます。

使用しているライブラリ・フォント・サービス・素材は [CREDITS.md](CREDITS.md)、依存クレートのライセンス全文は [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) にあります。

### 動画・配信での利用 / Using Lucid in videos and streams

Lucid で作った映像は、YouTube などの動画や配信で自由に使えます (収益化も可)。そのときは概要欄などに、このソフトへのリンクを載せていただけると嬉しいです (お願いであって義務ではありません)。

```
Visuals: Lucid https://github.com/sui-sfc/Lucid
```

映像に使う曲の権利 (配信・収益化の可否など) は、曲の権利者の規約を各自で確認してください。

You are free to use visuals made with Lucid in YouTube videos, streams and other content, including monetized ones. If you do, we'd appreciate a link to this project in the description (a request, not a requirement), for example the line above. Please check the music's own license yourself before publishing.
