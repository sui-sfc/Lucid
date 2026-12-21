# Credits / クレジット

Lucid は sui-sfc が開発しています。ここでは開発・動作に使っているもの、および作品中で使用した素材を記載します。
組み込んでいる全 Rust クレートのライセンス全文は [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) にあります。

## 主なライブラリ (Rust クレート)

| 用途 | クレート | ライセンス |
|---|---|---|
| GPU 描画 (WGSL シェーダー) | [wgpu](https://github.com/gfx-rs/wgpu) / naga | MIT OR Apache-2.0 |
| ウィンドウ・入力 | [winit](https://github.com/rust-windowing/winit) | Apache-2.0 |
| 操作画面 UI | [egui](https://github.com/emilk/egui) (egui-wgpu / egui-winit) | MIT OR Apache-2.0 |
| 歌詞・文字描画 | [glyphon](https://github.com/grovesNL/glyphon) / [cosmic-text](https://github.com/pop-os/cosmic-text) | MIT OR Apache-2.0 OR Zlib / MIT OR Apache-2.0 |
| 音声デコード | [Symphonia](https://github.com/pdeljanov/Symphonia) / symphonia-opus | MPL-2.0 |
| 音声出力 | [cpal](https://github.com/RustAudio/cpal) | Apache-2.0 |
| 拍・小節頭の推定 (AI) | [beat-this](https://github.com/danigb/beat-this-rs) (Beat This! の Rust 移植) / [rten](https://github.com/robertknight/rten) (ONNX 推論) | MIT / MIT OR Apache-2.0 |
| FFT | [realfft](https://github.com/HEnquist/realfft) / [rustfft](https://github.com/ejmahler/RustFFT) | MIT / MIT OR Apache-2.0 |
| ライブラリ DB | [rusqlite](https://github.com/rusqlite/rusqlite) (SQLite を同梱、SQLite 本体はパブリックドメイン) | MIT |
| 画像 (アルバムアート) | [image](https://github.com/image-rs/image) | MIT OR Apache-2.0 |
| HTTP (歌詞取得・LLM) | [ureq](https://github.com/algesten/ureq) | MIT OR Apache-2.0 |
| ファイル選択ダイアログ | [rfd](https://github.com/PolyMeilex/rfd) | MIT |
| 動画の書き出し (Windows) | [windows](https://github.com/microsoft/windows-rs) (Media Foundation の呼び出し) | MIT OR Apache-2.0 |
| 資格情報の保存 (Windows) | [keyring-core](https://github.com/open-source-cooperative/keyring-core) / windows-native-keyring-store | MIT OR Apache-2.0 |
| その他 | serde / serde_json / anyhow / bytemuck / pollster / encoding_rs / dirs / sys-locale ほか | 各ライセンス (全文は THIRD_PARTY_LICENSES.md) |

Symphonia は MPL-2.0 です。Lucid は Symphonia を改変せずに使っており、そのソースコードは上記リンクから入手できます。

動画の書き出しは Windows 標準の Media Foundation と、GPU ドライバーが入れるハードウェアエンコーダー (H.264 / HEVC / AAC) を使います。エンコーダー (ffmpeg など) は Lucid に同梱していません。

## 学習済みモデル

- [Beat This!](https://github.com/CPJKU/beat_this) (Foscarin, Schlüter, Widmer, ISMIR 2024) の small モデルを ONNX に変換したもの (`crates/lucid-core/models/`)。実行ファイルに埋め込んでいます。MIT License, Copyright (c) Institute of Computational Perception, JKU Linz。全文は THIRD_PARTY_LICENSES.md の beat-this の項 (ソースでは `crates/lucid-core/models/LICENSE-beat-this`)。学習に使われた音源の一部は著作権付きですが、配布されているのはモデルの重みだけで音源は含みません

## フォント

- 実行ファイルに同梱 (egui の既定フォント、[epaint_default_fonts](https://github.com/emilk/egui/tree/main/crates/epaint_default_fonts))
  - Ubuntu Light: Ubuntu Font Licence 1.0
  - Hack: MIT License (Copyright 2018 Source Foundry Authors)
  - Noto Emoji: SIL Open Font License 1.1
  - emoji-icon-font / egui-icons: MIT License (Copyright (c) 2014 John Slegers)
- 日本語表示には PC にインストール済みのフォント (BIZ UDPGothic・Yu Gothic・Meiryo・Noto Sans CJK JP など) を実行時に読み込みます。フォントファイルは同梱していません。

## 外部サービス・連携先

Lucid はこれらを同梱せず、ユーザーが設定したときだけ接続します。

- [LRCLIB](https://lrclib.net): 同期歌詞 (LRC) の取得
- ローカル LLM: [Ollama](https://ollama.com) / [LM Studio](https://lmstudio.ai) / [llama.cpp](https://github.com/ggml-org/llama.cpp) server
- OpenAI 互換 API (OpenAI・Gemini・OpenRouter など) / Anthropic API

## デモ動画の楽曲

- デモ動画 (YouTube) の使用楽曲: 魔王魂「シャイニングスター」
- 音楽：[魔王魂](https://maou.audio/)
- 楽曲はリポジトリ・実行ファイルには含まれていません。

## 開発ツール

- [Rust](https://www.rust-lang.org) / Cargo
- [Claude Code](https://claude.com/claude-code) (Anthropic): 設計・実装の支援
- [cargo-about](https://github.com/EmbarkStudios/cargo-about): THIRD_PARTY_LICENSES.md の生成
