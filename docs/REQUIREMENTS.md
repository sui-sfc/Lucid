# Lucid 要件定義書

- Version: 1.1
- Date: 2026-12-16
- Target Platform: Windows 10 / 11
- Application Type: Desktop Music Player / AI Music Visualizer

### 改訂履歴

| 版 | 日付 | 内容 |
|---|---|---|
| 1.0 | 2026-12-16 | 初版 |
| 1.1 | 2026-12-16 | 既存実装 (v0.1.0) とのレビューを反映。設計の不変条件を追加。外部プレイヤー連携を初期スコープ外へ。UI 技術を「egui + 自前 GPU オーバーレイ」に分割。MVP を 2 段階に分割。受け入れ基準を数値化。WMA と HDR を将来対応へ |

---

## 0. 設計の不変条件

以下は機能追加や作り直しの際にも崩さない前提とする。

1. **Visual Score 中心**: 再生前に曲全体の構造・意味を理解し、それに従って演出する。リアルタイム FFT は細かな揺れに使う補助であり、演出の主軸にはしない。
2. **LLM はディレクターのみ**: LLM は型付きパラメータ (シーン選択・感情・配色・カメラ・遷移など) を返すだけで、シェーダーや描画コードを生成しない。描画はすべて Rust / WGSL で実装済みのテンプレートが行う。
3. **Wire Renderer と Scene Renderer の合成**: 既存の Wire Renderer (抽象表現) を残し、新設する Scene Renderer (具体的な情景) と GPU 上で合成する。
4. **画面の役割分離**: Library / Settings / Visual Score は「使いやすさ」を優先した操作画面とする。Visual Stage は映像を主役とし、UI を極力なくす。両者は明確に分ける。

---

## 1. プロダクト概要

### 1.1 目的

Lucid は、音楽を単に再生・可視化するだけでなく、楽曲の構造、音響的特徴、歌詞、感情、情景を解析し、それらをリアルタイムの映像表現に変換するデスクトップアプリケーションである。

楽曲全体を事前解析することで、今鳴っている音だけではなく、これから訪れるサビ、ブレイク、盛り上がり、歌詞の転換点を予測し、映像を先行して変化させる。

### 1.2 コンセプト

**See what you feel.** 音楽から感じる情景を、映像として具現化する。

1. **Audio Intelligence**: BPM、ビート、音圧、周波数、コード、楽曲構造などの解析
2. **Semantic Intelligence**: 歌詞、感情、文脈、情景、モチーフの解析
3. **Visual Intelligence**: 音楽と歌詞の情報を統合し、抽象表現とシネマティックな情景を生成する

### 1.3 基本方針

- Windows ネイティブアプリケーションとして開発する。
- Rust を中心としたネイティブアーキテクチャを採用する。
- GPU レンダリングには wgpu / WGSL を使用する。
- 既存 Lucid の音響解析・Visual Score・Wire Renderer を再利用する。
- AI を利用しない場合でも成立するオフライン動作を基本とする。
- AI 生成は再生を阻害せず、非同期で映像に反映する。
- 映像の品質と音楽体験を優先し、過剰な情報表示を避ける。

---

## 2. 対象ユーザーと利用シーン

### 2.1 想定ユーザー

- PC で手元の音楽ファイルを聴くユーザー
- 音楽の世界観や歌詞を重視するユーザー
- 映像表現・ジェネラティブアートに興味があるユーザー
- デスクトップで音楽を再生しながら映像を楽しみたいユーザー

(Spotify 等の外部プレイヤー利用者は将来の対象とする。16 章参照)

### 2.2 利用シーン

| シーン | 利用方法 |
|---|---|
| 通常の音楽鑑賞 | Lucid 内で音楽を再生し、映像を楽しむ |
| 作業中 | 小型ウィンドウで映像を楽しむ |
| 鑑賞モード | 全画面で映像に集中する |
| 楽曲探索 | ライブラリから楽曲を選択し、解析結果を確認する |

---

## 3. 機能要件: 音楽再生

### 3.1 ローカル音楽再生

初期対応形式: MP3 / FLAC / WAV / OGG (Vorbis, Opus) / AAC・M4A / AIFF

- WMA は Symphonia が対応していないため初期対応外とする。対応する場合は Windows Media Foundation のデコーダーをフォールバックとして使う。

必要機能: 再生 / 一時停止 / 停止 / 前の曲 / 次の曲 / シーク / 音量調整 / ミュート / シャッフル / リピート / 再生キュー / 再生位置の表示

- 再生キューは「次に再生」「キューの末尾に追加」「キューの並べ替え・削除」を持つ。

### 3.2 Audio Source Abstraction

音声取得元によって解析・描画処理が変わらないよう、共通の `AudioSource` インターフェースを設ける。

- 初期実装: `LocalAudioSource` (デコード済み PCM を持ち、事前解析と先読みが可能)
- 将来拡張: `SystemLoopbackAudioSource`、`ApplicationAudioSource`、`MicrophoneAudioSource`

インターフェースは「事前解析できるソース (曲全体の PCM を持つ)」と「リアルタイムのみのソース」を区別できる形にする。後者では先読み演出を行わず、リアルタイム解析に基づく演出に縮退する (16 章参照)。

---

## 4. 機能要件: 音響解析

### 4.1 リアルタイム解析

| 項目 | 内容 | 現状 (v0.1.0) |
|---|---|---|
| FFT | 周波数スペクトル (64 バンド、30 Hz〜16 kHz 対数) | 実装済み |
| Bass / Mid / Treble | 帯域エネルギー | 実装済み (バンドから算出) |
| RMS / Peak | 音量・ピーク | Peak は未実装 |
| Spectral Flux | スペクトル変化量 | 未実装 |
| Stereo Width | 左右の広がり | 未実装 |

ビートとオンセットは事前解析 (4.2) の結果を再生位置で引くことを基本とする。リアルタイムの値は「細かい揺れ」にのみ使う (不変条件 1)。

### 4.2 楽曲全体の事前解析

再生開始前、または再生開始直後に楽曲全体を解析する。

解析項目: BPM / Beat Grid / Time Signature / Key / Chord Progression / Chord Changes / Modulation / Onset Density / Energy Curve / Musical Structure / Break・Drop / Instrumental Section

解析結果は楽曲単位でキャッシュする (10 章)。

### 4.3 楽曲構造の推定

区間ラベル: Intro / Verse / PreChorus (Build) / Chorus / Bridge / Break / Outro

- 現状は区間の音量順位から「山場 (Climax)」を推定しており、Chorus と Bridge を区別していない。v0.3 で、自己相似行列から繰り返し区間を検出し、繰り返される山場を Chorus、一度しか現れない区間を Bridge と推定する。
- 各区間に推定の確からしさ (Confidence, 0〜1) を持たせる。
- Confidence が低い場合は過剰な演出を行わず、音響特徴に基づく演出にフォールバックする。

演出の対応例:

| 区間 | 演出 |
|---|---|
| Intro | 静かで控えめな映像 |
| Verse | 徐々に要素が増加 |
| PreChorus | 緊張感・期待感の上昇 |
| Chorus | 視覚的な解放・大規模な演出 |
| Instrumental | 抽象的な映像への移行 |
| Break | 一時的な静寂・情報量の減少 |
| Outro | 映像の収束 |

---

## 5. 機能要件: 歌詞・意味解析

### 5.1 歌詞取得

- 同名の LRC / Enhanced LRC / TXT ファイル (実装済み)
- LRCLIB (実装済み、オフライン設定で無効化可能)
- ユーザーによる手動入力 (未実装)

### 5.2 歌詞解析

解析対象: Emotion / Scene / Location / Time of Day / Weather / Action / Color / Nature / Relationship / Motif

例: 「雨の中で君を待っている」

- Emotion: Loneliness / Longing
- Scene: rainy_city
- Weather: Rain
- Time: Night
- Motif: Waiting / Memory
- Color: Blue / Desaturated Cyan

現状の辞書は情景タグ 18 種・感情 8 種・動き 13 種を持つ。Location / Time of Day / Weather は独立したスロットとして v0.3 で追加する。

### 5.3 感情解析

感情は単一ラベルではなく、複数の連続値 (0〜1) として扱う。

| 軸 | 例 |
|---|---|
| Joy | 0.15 |
| Sadness | 0.75 |
| Tension | 0.30 |
| Nostalgia | 0.85 |
| Hope | 0.45 |
| Anger | 0.05 |
| Love | 0.40 |
| Calm | 0.20 |

- 既存の valence (快さ) / arousal (激しさ) は残し、上記の軸と併用する。
- 行間で感情ベクトルが大きく変化した箇所を「感情の転換点」として検出し、シーンの切り替え候補にする。

### 5.4 文脈理解

以下は **LLM 有効時のみ** の対象とする。辞書ベースの解析では比喩・反語・文脈を正しく扱えないため、辞書モードでは要件としない。

- 比喩表現 / 反語 / 過去の回想 / 感情の変化 / 同じ言葉の反復による意味の変化

否定表現 (「悲しくない」「can't fly」) と反復の検出は辞書モードでも行う (実装済み)。

---

## 6. 機能要件: ビジュアル生成

### 6.1 3 レイヤー構成

**Layer 1: Abstract Layer** (既存 Wire Renderer と背景モードを再利用)

Particle System / Waveform / Wireframe Geometry / Procedural Geometry / Noise Field / Organic Motion。Fluid Simulation と Volumetric Light は v0.4 以降。

**Layer 2: Scene Layer** (新設)

| Scene ID | シーン | 主な表現 | 初期実装 |
|---|---|---|---|
| rainy_city | 雨の都市 | 夜景、雨、反射、ネオン | v0.3 |
| deep_ocean | 深海 | 水中光、浮遊粒子、光の筋 | v0.3 |
| night_sky | 星空 | 星、銀河、雲、天体 | v0.3 |
| forest | 森林 | 木々、霧、木漏れ日 | 将来 |
| mountain | 山岳 | 山並み、雲海、朝焼け | 将来 |
| sunset | 夕景 | 太陽、雲、空の色彩変化 | 将来 |
| abstract_void | 抽象空間 | 幾何学、光、流体 | 既存の背景モードで代替 |

- 写実ではなく **様式化した表現** (ワイヤー・パーティクル・フォグ・発光を中心) とする。Wire Renderer と画風を揃え、合成の違和感を避けるため。
- 負荷対策として、Scene Layer は内部解像度を下げて描画し、アップスケールして合成できるようにする。

**Layer 3: Atmosphere Layer**

Bloom / Color Grading / Chromatic Aberration / Film Grain / Vignette / Glitch / Light Rays / Volumetric Fog。Motion Blur と Depth of Field は将来対応。

3 レイヤーを GPU 上で合成する (不変条件 3)。

### 6.2 シーン生成方式

LLM には任意のシェーダーや GPU コードを生成させない (不変条件 2)。LLM と辞書ベースの演出家 (director) は、どちらも次のような型付きパラメータを出力する。

```json
{
  "scene": "rainy_city",
  "mood": { "loneliness": 0.8, "nostalgia": 0.7, "tension": 0.2 },
  "environment": { "rain_intensity": 0.75, "fog_density": 0.4, "city_light": 0.6 },
  "color_palette": ["#102A43", "#3E6B89", "#8AB6C7"],
  "camera": { "movement": "slow_forward", "intensity": 0.25 }
}
```

- レンダラーは定義済みのシーンテンプレートとパラメータで描画する。
- 範囲外の値・未知のシーン ID は読み込み時に丸める / 既定値にする。LLM の出力でクラッシュしない。

### 6.3 音楽との連動

| 音響特徴 | 映像への反映 |
|---|---|
| Bass | カメラ振動、低周波の光 |
| Mid | オブジェクトの動き |
| Treble | 粒子、光、細かなエフェクト |
| Beat | 発光・スケール変化 |
| Onset | 瞬間的な演出 |
| Energy | 映像全体の活動量 |
| Chord Change | 色彩・形状変化 |
| Modulation | シーンの転換 |
| Silence | 映像の静寂・減衰 |

単純にビートに合わせて点滅するのではなく、音楽の展開に沿った自然な演出を行う。

### 6.4 先読み演出

Visual Score を利用し、曲の展開に先行して演出する。

- サビの直前にカメラが徐々に前進する
- サビ開始に合わせて光が広がる
- ブレイク直前に粒子が消失する
- 転調に合わせて色彩が変化する
- 歌詞の転換点で情景が切り替わる

(BuildUp / Drop / Breakdown / Modulation の 4 種の Cue は実装済み)

---

## 7. Visual Score

### 7.1 目的

楽曲の時間軸に沿って映像演出を定義するデータ構造。音響解析と歌詞解析の結果を統合し、再生時は Visual Score に従って演出する。解析 (lucid-core) と描画 (lucid) の境界でもある。

### 7.2 データ構造

既存の Visual Score (`SCORE_VERSION = 5`: 楽曲特徴・区間・配色 Cue・演出 Cue・歌詞 Cue・WireScene) に、次の「シーンイベント」列を追加して `SCORE_VERSION = 6` とする。

| フィールド | 内容 |
|---|---|
| start / end | 開始・終了時刻 (秒) |
| scene | Scene ID |
| emotion | 感情ベクトル (5.3) |
| motifs | モチーフ |
| palette | カラーパレット |
| camera | カメラの動きと強さ |
| environment | シーン固有のパラメータ |
| abstract | Abstract Layer のパラメータ |
| transition | 遷移の種類と長さ |
| confidence | 確からしさ (0〜1) |
| source | 生成元 (Rule / Llm / User) |

- 旧バージョンのキャッシュは読み込み時に再解析する。
- ユーザーが編集したイベント (`source = User`) は再解析で上書きしない。

### 7.3 遷移制御

シーン切り替えは連続的な補間を基本とする: Cross Fade / Parameter Interpolation / Camera Transition / Color Transition / Particle Dissolve。Morphing は将来対応。

---

## 8. UI / UX

### 8.1 デザイン方針

- 標準デザインは **Premium / Cinematic / Minimal / Immersive** とし、ダークテーマを標準とする。
- 現行 v0.1.0 のサイバーパンク・ホログラム UI (NEURAL DECK) は廃止せず、**「Cyberpunk」テーマ**として選べる形で残す。
- 映像を主役とし、操作系は必要なときだけ視認できる構成とする。
- アニメーションは滑らかで、過剰に動かさない。

### 8.2 UI の実装方式 (不変条件 4 の具体化)

| 画面 | 実装 | 理由 |
|---|---|---|
| Home / Library / Visual Score / Settings | **egui** (egui-wgpu で既存の wgpu 描画に重ねる) | 表・検索・テキスト入力・日本語 IME・スクロールが揃っており、操作画面の使いやすさを低コストで確保できる |
| Visual Stage | **既存の自前 GPU オーバーレイ** (WGSL + glyphon) | UI を最小限にし、映像と一体のフェード・発光を制御するため |

- egui は wgpu 30 / winit 0.30 に対応した版 (0.38 系) を使う。
- egui の既定の見た目は使わず、フォント・余白・角丸・配色をテーマとして定義する。

### 8.3 全体レイアウト

- 左: ナビゲーション (アイコン中心、ホバーまたは展開でラベル表示)
- 中央: メインコンテンツ
- 下: ミニプレイヤー
- 右: 必要に応じて表示するインスペクター

| ナビ項目 | 内容 |
|---|---|
| Home | 現在の再生状態 |
| Library | ローカル音楽ライブラリ |
| Visual Stage | 全画面ビジュアライザー |
| Visual Score | 楽曲の演出構成 |
| Settings | アプリケーション設定 |

### 8.4 Home

表示: 現在のビジュアル (中央に大きく) / アルバムアート / 曲名 / アーティスト / 再生操作 / 再生位置 / 現在のシーン / 直近の再生履歴 / ライブラリへの導線。背景色は現在のシーンの配色を反映する。

### 8.5 Library

- 表示形式: Grid View / List View
- 表示情報: アルバムアート / 曲名 / アーティスト / アルバム / 再生時間 / ファイル形式 / 解析状態
- 操作: ファイル追加 / フォルダ追加 / ドラッグ＆ドロップ / 検索 / ソート / フィルタ / ライブラリ登録解除 / キューへ追加 / Visual Score を開く
- 解析状態: Not Analyzed / Analyzing (進捗表示) / Analysis Completed / Lyrics Missing / Analysis Failed
- 既定では歌詞の有無にかかわらず全曲を表示する (現行の「歌詞付きのみ」はフィルタの 1 つにする)。

### 8.6 Visual Stage

- 背景: GPU レンダリングされた映像
- 左下: 楽曲情報 / 下中央: 再生コントロール / 右上: 映像モード・設定 / 右下: 解析情報 (任意)
- 一定時間操作がない場合 UI をフェードアウトし、マウス移動で再表示する (実装済み)。

表示モード: Standard / Immersive (UI 最小化) / Fullscreen / Desktop (小型の常時最前面ウィンドウ)

映像設定: Scene Theme / Abstract Intensity / Scene Intensity / Motion Intensity / Bloom Intensity / Color Saturation / Camera Movement / Lyrics Overlay / HUD Visibility

歌詞表示: 標準は現在行のみ。位置は下部を基本とし中央にも対応。背景に埋もれないようコントラストとシャドウを付ける。

### 8.7 Visual Score

- 構成: 上部に楽曲情報、中央にタイムライン、下部にイベント詳細、右側にパラメータインスペクター
- タイムラインのレーン: Audio Energy / Musical Structure / Lyrics / Emotion / Scene / Visual Events
- v0.3: 閲覧とプレビュー再生のみ
- v0.4: イベントの選択・追加・削除・時刻変更・シーン変更・感情パラメータ変更・パレット変更・トランジション変更
- 複雑なノードエディターは対象外。

### 8.8 Settings

| 区分 | 項目 |
|---|---|
| General | Language / Theme (Standard・Cyberpunk) / Startup Behavior / Window Behavior / Default View |
| Audio | Output Device / Buffer Size |
| Visual | Rendering Quality / Scene Resolution Scale / FPS Limit / VSync / Bloom / Motion Intensity / Default Scene |
| AI | Provider / Endpoint / API Key / Model / Analysis Mode / 送信データの確認 |
| Lyrics | Automatic Lyrics Search (LRCLIB) / Local Lyrics Directory / Language Preference |
| Performance | GPU Selection / Background Analysis / Cache Size |

HDR 出力は将来対応とする。

### 8.9 Mini Player

アルバムアート / 曲名 / アーティスト / 再生・停止 / 前後の曲 / シークバー / 音量。Home・Library・Visual Score で常時表示する。Visual Stage では Stage 側の再生コントロールを使う。

### 8.10 インタラクション

- ボタンに Hover / Pressed / Disabled 状態を設ける。
- 画面遷移は短いフェードまたはスライドで行う。
- 解析中は状態が分かるようにする。
- エラーはユーザーが理解できる文章で表示する。
- 破壊的操作 (ライブラリ登録解除・ユーザー編集した Score の破棄) には確認を設ける。

キーボードショートカット:

| キー | 動作 |
|---|---|
| Space | 再生 / 一時停止 |
| Ctrl + O | ファイルを開く |
| Ctrl + Shift + O | フォルダを追加 |
| Ctrl + F | 検索 |
| Ctrl + 1〜4 | Home / Library / Visual Stage / Visual Score |
| F11 | 全画面 |
| Esc | 全画面解除 / パネルを閉じる |
| ← / → | シーク |
| ↑ / ↓ | 音量 |
| M | ミュート |

Visual Stage 内では既存の V (モード) / T (テーマ) / G (エフェクト強度) も残す。

---

## 9. AI 機能

### 9.1 役割

AI は映像を直接描画せず、音楽から得た情報を演出パラメータに変換する **ディレクター** として使う (不変条件 2)。

### 9.2 入力

楽曲の特徴量 / 楽曲構造 / BPM / コード進行 / 歌詞 / 辞書ベースの感情・情景 / 既存の Visual Score / ユーザー設定

### 9.3 出力

6.2 の型付きパラメータと 7.2 のシーンイベント (Scene / Emotion / Motif / Palette / Camera / Transition / Abstract Parameters)。出力は JSON スキーマで検証し、不正な値は既定値に置き換える。

### 9.4 Provider

OpenAI 互換 API / Anthropic API / Ollama / LM Studio / llama.cpp server (いずれも実装済み)。共通インターフェースで抽象化する。

### 9.5 AI 非使用時

音響解析 / 辞書ベースの歌詞・感情・情景解析 / ルールベースの Visual Score 生成 / 既定シーン / リアルタイム映像生成は、AI なしで動作する。AI はアプリケーションの必須依存にしない。

---

## 10. データ管理

### 10.1 保存対象

楽曲メタデータ / ファイルパス / アルバムアートキャッシュ / 音響解析結果 / 歌詞 / 歌詞解析結果 / Visual Score / ユーザー設定 / 再生履歴 / AI 生成結果

### 10.2 保存方式

| データ | 方式 |
|---|---|
| ライブラリ (楽曲・パス・タグ・解析状態・再生履歴) | SQLite (rusqlite, `bundled`) |
| Visual Score・解析結果 | 楽曲ごとの JSON ファイル (現行方式を継続)。DB には参照とハッシュのみ持つ |
| ユーザー設定 | JSON (`%APPDATA%\Lucid\config.json`) |
| API キー | Windows 資格情報マネージャー (keyring クレート)。設定ファイルには保存しない |

楽曲ファイル自体は複製せず、参照パスを保存する。

### 10.3 キャッシュの無効化

ファイルの更新日時・サイズ、または解析バージョン (`SCORE_VERSION`) の変更を検出したら再解析する。ユーザー編集分 (7.2) は保持する。

---

## 11. システムアーキテクチャ

### 11.1 技術スタック

| 領域 | 技術 |
|---|---|
| Language | Rust 2024 |
| Window | winit 0.30 |
| GPU Rendering | wgpu 30 |
| Shader | WGSL |
| 操作画面 UI | egui + egui-wgpu |
| Visual Stage UI・歌詞 | 自前 GPU オーバーレイ + glyphon (cosmic-text) |
| Audio Output | cpal (WASAPI) |
| Audio Decode | Symphonia |
| FFT | realfft |
| Database | SQLite (rusqlite) |
| Secret Storage | keyring (Windows 資格情報マネージャー) |
| HTTP | ureq |
| Lyrics | LRC / LRCLIB |
| AI | OpenAI 互換 / Anthropic / Ollama / LM Studio / llama.cpp server |

### 11.2 モジュール構成

既存の 2 クレート構成を維持し、初期段階では大規模なクレート分割を行わない。

```
crates/
├── lucid-core/          GPU・ウィンドウに依存しない解析エンジン
│   ├── analysis/        音響解析 (既存)
│   ├── lyrics/          歌詞取得・辞書・LLM (既存)
│   ├── semantics/       感情ベクトル・情景スロット (新設)
│   ├── director.rs      ルールベースの演出家 (既存を拡張)
│   └── score.rs         Visual Score (既存を拡張)
└── lucid/               Windows アプリ
    ├── audio_source/    AudioSource と LocalAudioSource (player.rs を移す)
    ├── library/         ライブラリと SQLite
    ├── ui/              egui の操作画面 (Home / Library / Visual Score / Settings)
    ├── stage/           Visual Stage の自前オーバーレイ (現 ui.rs の Stage 部分)
    ├── visual/
    │   ├── wire/        既存 Wire Renderer
    │   ├── scene/       Scene Renderer (新設)
    │   └── compositor/  3 レイヤーの合成
    ├── render/          wgpu パイプライン
    └── shaders/
```

### 11.3 処理パイプライン

```
Audio File
    │
    ▼
AudioSource ──────────────┐
    │                     │ (再生中の PCM)
    ▼                     ▼
事前解析              リアルタイム解析
    │                     │
    ├── 音楽特徴量         │
    └── 歌詞解析           │
          │               │
          ▼               │
   Semantic Analysis      │
          │               │
          ▼               │
  Director (Rule / LLM)   │
          │               │
          ▼               │
     Visual Score ────────┤
                          ▼
                   Visual State (再生位置で評価)
                          │
          ┌───────────────┼───────────────┐
          ▼               ▼               ▼
    Abstract (Wire)     Scene        Atmosphere
          └───────────────┼───────────────┘
                          ▼
                      Composite → Display
```

---

## 12. 非機能要件

### 12.1 パフォーマンス

| 項目 | 目標 |
|---|---|
| 描画 | 基準 GPU (Intel Iris Xe / AMD Radeon 780M 相当) で 1920×1080・60 FPS。Rendering Quality を下げれば満たせること |
| 高性能 GPU | 120 FPS 対応を目指す |
| 音と映像のずれ | 30 ms 以内 |
| UI 応答 | 通常操作で 100 ms 以内 |
| 事前解析 | 5 分の曲で 10 秒以内 (基準 CPU: 4 コア以上) |
| 起動 | 5 秒以内 |
| AI 処理 | 非同期。再生と描画を止めない |

### 12.2 安定性

- AI 処理の失敗で再生を停止しない。
- GPU デバイスロスト時に描画を再初期化して復帰する。
- 解析処理はキャンセル可能とする。
- 不正な歌詞・音声ファイルでもアプリケーション全体をクラッシュさせない。

### 12.3 オフライン

AI サービスや歌詞サービスが使えなくても、再生・音響解析・映像生成を継続する。

### 12.4 配布

- Windows 向け単一実行ファイル (zip 配布) を基本とする。
- 設定・キャッシュ・ログはユーザーデータ領域に保存する。
- インストーラーと自動更新は将来対応。

---

## 13. セキュリティ・プライバシー

- 音楽ファイルを外部サーバーへアップロードしない。
- AI API を使う場合、送信するデータ (歌詞・曲名・解析結果) を Settings で明示し、送信項目を選べるようにする。
- API キーは Windows 資格情報マネージャーに保存し、設定ファイルに平文で保存しない。v0.1.0 で平文保存されたキーは、初回起動時に資格情報マネージャーへ移して設定ファイルから削除する。
- 外部 API は HTTPS を基本とする (ローカル LLM のループバックアドレスを除く)。
- ローカル LLM 利用時は外部通信なしで処理できるようにする。

---

## 14. 開発フェーズ

### v0.2: 基盤と操作画面

1. API キーの資格情報マネージャー移行 (13 章)
2. `AudioSource` の抽象化と `LocalAudioSource` への移行
3. egui の導入と Home / Library / Settings / Mini Player
4. SQLite によるライブラリ管理 (解析状態 5 種、Grid / List、検索・ソート・フィルタ)
5. 再生キュー
6. デザイン刷新 (Standard テーマ) と Cyberpunk テーマの分離
7. リアルタイム特徴量の追加 (Peak / Spectral Flux / Stereo Width)

### v0.3: Scene Layer と意味解析

1. Visual Score v6 (シーンイベント)
2. Scene Renderer と Rainy City / Deep Ocean / Night Sky
3. Wire + Scene + Atmosphere の合成
4. 感情ベクトルと情景スロット (辞書の拡張)、LLM 出力スキーマの更新
5. Chorus / Bridge の推定と Confidence
6. Visual Score 画面 (閲覧・プレビュー)

### v0.4: 編集と品質

1. Visual Score の簡易編集
2. シーン追加 (Forest / Mountain / Sunset)
3. Fluid Simulation / Volumetric Light
4. パフォーマンス改善

### 将来

16 章の項目。

---

## 15. 受け入れ基準

### v0.2

再生
- [ ] 3.1 の対応形式のファイルを再生・停止・シークできる
- [ ] 再生キューを操作できる
- [ ] 再生位置と映像のずれが 30 ms 以内

UI
- [ ] Home / Library / Visual Stage / Settings を利用できる
- [ ] Mini Player から基本操作ができる
- [ ] Library で 1,000 曲を読み込み、検索結果が 100 ms 以内に出る
- [ ] Library に解析状態 5 種が表示される
- [ ] 全画面表示ができ、UI を隠して映像だけを表示できる
- [ ] Standard / Cyberpunk テーマを切り替えられる

安定性・セキュリティ
- [ ] 設定が再起動後も保持される
- [ ] API キーが設定ファイルに平文で残らない
- [ ] 壊れた音声ファイル・歌詞ファイルでクラッシュしない

### v0.3

音響解析
- [ ] BPM とビートを推定できる (既存の合成テストを維持)
- [ ] 区間ラベルを付けた 20 曲の評価セットで、サビ開始の推定が ±2 小節以内に 70% 以上
- [ ] 解析結果をキャッシュし、2 回目は 1 秒以内に再生できる

歌詞・意味解析
- [ ] LRC を読み込み、再生位置と同期して表示できる
- [ ] 歌詞から感情ベクトルと情景 (Scene ID) を推定できる (LLM なし)
- [ ] LLM 有効時、シーンイベントが 6.2 のスキーマで Visual Score に入る

ビジュアル
- [ ] Abstract Layer と Scene Layer が合成されて動作する
- [ ] 3 種のシーンを利用できる
- [ ] 歌詞の情景・感情の変化でシーンまたはパラメータが切り替わる
- [ ] Visual Score に基づく先読み演出 (サビ前の溜め・サビ頭の解放・ブレイク前の減衰) ができる
- [ ] 基準 GPU で 1080p・60 FPS を満たす設定がある

安定性
- [ ] AI が利用できなくても再生・描画が継続する
- [ ] 解析失敗時にアプリケーションがクラッシュしない

---

## 16. 初期リリース対象外

- **外部プレイヤー連携** (WASAPI Loopback によるシステム音声の取得、GSMTC による曲情報・再生位置の取得、アプリ単位の音声取得)
  - 注意: 外部プレイヤーの音は出力された後にしか取得できないため、曲全体の事前解析ができず、**先読み演出は原理的にできない**。対応する場合はリアルタイム解析に基づく演出に縮退する。例外として、曲情報からキャッシュ済みの Visual Score や LRCLIB の同期歌詞を引ける場合は、再生位置に同期した歌詞ベースの先読みができる。
  - システム音声は cpal で出力デバイスを入力として開けば取得できる。アプリ単位の取得は Windows 10 build 20348 以降の API が必要で、一般向け Windows 10 では使えない。
- WMA 対応
- HDR 出力
- ユーザーによる任意の 3D モデルインポート
- 任意のシェーダーコード生成
- 複雑なノードベースエディター
- 動画ファイルへの書き出し
- クラウドライブラリ同期
- 複数ユーザー対応
- SNS 共有機能
- 高度な 3D カメラ編集
- DAW とのリアルタイム連携
- インストーラー・自動更新

---

## 17. 完成イメージ

Lucid を起動して音楽を再生すると、楽曲の雰囲気に応じた映像が自然に現れる。

静かな楽曲では、深海の中を漂うような光や粒子が現れる。孤独や郷愁を感じさせる歌詞では、雨に濡れた夜の都市が映し出される。

楽曲が盛り上がるにつれて、カメラが前進し、光が増え、抽象的なワイヤーの幾何学が情景に溶け込んでいく。サビでは映像が一気に開放され、曲の持つ感情を視覚的に表現する。そして曲が終わると、映像も静かに収束する。

Lucid は、音楽に反応するだけのアプリではない。音楽の世界を映像として描くアプリケーションである。

---

## 参考資料

- cpal の WASAPI ループバック (出力デバイスを入力として開く): https://docs.rs/crate/cpal/0.18.1/source/src/host/wasapi/mod.rs
- Microsoft, Loopback Recording: https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording
- Microsoft, Application loopback audio capture sample (Windows 10 build 20348 以降): https://learn.microsoft.com/en-us/samples/microsoft/windows-classic-samples/applicationloopbackaudio-sample/
- Microsoft, GSMTC Timeline Properties: https://learn.microsoft.com/en-us/uwp/api/windows.media.control.globalsystemmediatransportcontrolssessiontimelineproperties
- Symphonia の対応コーデック: https://www.mintlify.com/pdeljanov/Symphonia/resources/supported-codecs
- Microsoft, Windows Media Audio Decoder (Media Foundation): https://learn.microsoft.com/en-us/windows/win32/medfound/windowsmediaaudiodecoder
- egui-wgpu (crates.io): https://crates.io/crates/egui-wgpu
- keyring: https://docs.rs/crate/keyring/latest
