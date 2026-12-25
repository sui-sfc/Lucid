# Lucid の作業案内 (Claude 向け)

歌詞と曲構造を先読みして描く Windows 向けオーディオビジュアライザー。Rust (wgpu + egui + WGSL)。
設計の理由は `docs/ARCHITECTURE.md`、要件は `docs/REQUIREMENTS.md`。

## 読み方のルール

- ファイル全体を読まない。下の地図で場所を決め、`grep -n` で関数を探して、その周りだけ読む。
- 1 ファイルはおおむね 900 行以下。大きくなったら機能ごとに子モジュールへ分ける
  (例: `gui.rs` + `gui/*.rs`。子は `use super::*;` で親の型を使い、`impl` を分けて持つ)。
- プレビュー画像を書き出すテストは `render/*preview_tests.rs` にある。描画を触らないなら読まない。
- 画面の文字は日本語で書いて `tr()` で包む。英語は `crates/lucid/src/i18n_en.rs`
  (`gui/` と `app/` の下の抜けはテスト `every_key_is_translated` で見つかる)。
- シェーダー (WGSL) は開発ビルド (`cargo run -p lucid`) なら保存するだけで画面に反映される (再起動不要。`render/shaders.rs`)。
- 確認: `cargo test --workspace` と `cargo clippy --workspace --all-targets -- -D warnings` (Linux では `libasound2-dev` が要る)。
  CI も clippy を通す (警告もエラー)。CI の clippy は版を固定してある (`.github/workflows/windows.yml`)。

## 地図

### crates/lucid-core (解析。GPU なし)
- `analysis/`: STFT・HPSS・オンセット・テンポ/ビート (`ml_beats.rs` = Beat This!)・コード・曲構造
- `lyrics/mod.rs` 歌詞の取得と解析 / `lexicon.rs` 辞書 / `lrc.rs` / `lrclib.rs`
- `lyrics/llm.rs` LLM 接続 / `llm/prompt.rs` プロンプト / `llm/parse.rs` 返答の読み取り
- `semantics.rs` 感情ベクトル・SceneEnv / `semantics/styles.rs` シーン・リング・前景の種類 / `semantics/scene_votes.rs` 情景の投票とシーンイベント
- `director.rs` 配色と演出キュー / `score.rs` Visual Score の型 / `sketch.rs` 絵コンテの型 / `spectrum.rs` リアルタイムスペクトル

### crates/lucid-city (SCAN CITY: 3D 線画の街)
- `lib.rs` 公開型 / `geometry.rs` 街の生成 / `flight.rs` 飛行ルートとカメラの動き / `city_pass.rs` 描画パス / `shaders/city.wgsl`
- `plan.rs` 一曲の演出計画 (`CityPlan::new`, `frame`) / `plan/camera.rs` カメラ / `plan/lyric.rs` 歌詞を刻む面の選択

### crates/lucid (アプリ本体)
- `main.rs`: `App` の状態、設定の保存、`main()`。`App` のメソッドは `app/` に分けてある
  - `app/actions.rs` 操作 (`UiAction`) の処理 / `app/events.rs` winit イベント / `app/frame.rs` 毎フレームの更新と描画
  - `app/window.rs` 画面切替・全画面・キー操作 / `app/playback.rs` 読み込みと再生 / `app/library_ops.rs` ライブラリ / `app/export_ops.rs` 動画書き出し
- `gui.rs`: 操作画面の入口 (`Gui`, `GuiInput`)、Home
  - `gui/settings.rs` 設定 / `gui/library_view.rs` ライブラリ / `gui/player_bar.rs` ミニプレイヤー / `gui/stage_panel.rs` Stage の操作
  - `gui/chrome.rs` タイトルバー / `gui/widgets.rs` 共通部品 / `gui/score_view.rs` Visual Score 画面 / `gui/export_view.rs` 書き出しダイアログ
- `ui.rs` 画面状態と `UiAction` の定義 / `config.rs` 設定ファイル / `i18n.rs` 言語
- `visual.rs`: 再生位置からシェーダーの値を作る (`VisualState::update`)
  - `visual/options.rs` モード・テーマ / `visual/scene_look.rs` 情景 / `visual/city_lyric.rs` SCAN CITY と刻む歌詞 / `visual/particles.rs` 粒子
- `wire.rs` ワイヤーアニメーション / `wire_shapes.rs` 形 / `wire_shapes/storyboard.rs` 絵コンテ / `wire_shapes/custom.rs` LLM の自由図形
- `render/mod.rs` GPU 描画 / `render/pipelines.rs` WGSL から作るパイプライン一式 / `render/shaders.rs` シェーダーの読み込みとホットリロード / `render/text.rs` 歌詞と HUD の文字 / `render/lyric_layout.rs` SCAN CITY の歌詞の点 / `render/targets.rs` ターゲットとパイプライン / `render/offscreen.rs` 書き出し用
- `export/` MP4 書き出し / `city/hud.rs` SCAN CITY の HUD / `shaders/*.wgsl`
- `library.rs`, `library_db.rs`, `loader.rs`, `batch.rs`, `player.rs`, `art.rs`, `secret.rs`
