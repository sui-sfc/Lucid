# Lucid

**歌詞と音楽の構造を先読みして描く、Windows 向けオーディオビジュアライザー**

再生前に曲全体を解析し、テンポ・キー・コード・曲構造 (サビの位置) と歌詞のムードから「演出の台本 (Visual Score)」を作ります。そのうえで、サビの手前で光を溜め、サビの頭で弾けさせるといった先読みの演出をします。歌詞が無い曲でも、音だけから演出を組み立てます。

- 設計と技術選定の解説: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)

### ワイヤーモード (標準)

歌詞の 1 行ごとに、言葉から選んだ形を 3D の線で描きます。線は歌に合わせて一筆書きのように伸び、感情や動きの語で変形します。

| 「静かな街で 涙がこぼれる」→ 街並み・悲しみ | 「君と二人 手を繋いで走る」→ 2 つの形が並んで繋がる |
|---|---|
| ![city](docs/images/wire_city.jpg) | ![us](docs/images/wire_us.jpg) |
| 「輝け 空に 響け この声」(サビ) → 光る球が膨らむ | 「Dance in the fire, we are free!」→ 2 つの炎が踊る |
| ![sun](docs/images/wire_sun.jpg) | ![fire](docs/images/wire_fire.jpg) |
| 「硝子の 心が 壊れた 夜」→「壊れた」の瞬間にハートが砕ける | 「花びらが舞う 春の風」→ 花が開いて揺れる |
| ![break](docs/images/wire_break.jpg) | ![flower](docs/images/wire_flower.jpg) |

### オーロラモード (V キーで切替)

| ヴァース (歌詞「雨」→ 雨の粒子) | サビ前の溜め (BuildUp) |
|---|---|
| ![verse](docs/images/verse.jpg) | ![buildup](docs/images/buildup.jpg) |
| **サビ頭のドロップ (衝撃波)** | **2 回目のサビ (歌詞「花びら」→ 花びらの粒子)** |
| ![drop](docs/images/drop.jpg) | ![chorus](docs/images/chorus.jpg) |

※ 合成したデモ曲 (124 BPM / C メジャー) と自作の LRC を、ソフトウェアレンダラで描画したもの

## ダウンロード

1. GitHub のリポジトリの **Actions** タブを開く
2. 「Windows build」の最新の成功した実行 (緑のチェック) を開く
3. ページ下部の **Artifacts** にある `lucid-windows-x64` をダウンロードして展開する (GitHub へのログインが必要)

`v0.1.0` のようなタグを打つと **Releases** ページにも zip が添付されます。
署名していない exe なので、初回は Windows SmartScreen の警告が出ることがあります (「詳細情報」→「実行」)。

## 使い方

1. `lucid.exe` を起動する
2. 音声ファイル (MP3 / FLAC / WAV / OGG / M4A など) をウィンドウにドラッグ＆ドロップするか、`O` キーで開く
3. 解析 (数秒) が終わると再生が始まる

歌詞を使うには、音声と**同じ名前の `.lrc`** を同じフォルダに置いてください (例: `song.mp3` と `song.lrc`)。見つからない場合は LRCLIB (無料・登録不要の歌詞データベース) を曲名で検索します。

| キー | 動作 |
|---|---|
| Space | 再生 / 一時停止 |
| ← / → | 5 秒戻る / 進む |
| ↑ / ↓ | 音量 |
| F / F11 | 全画面 |
| Esc | 全画面を解除 (通常時は終了) |
| O | ファイルを開く |
| V | ワイヤー / オーロラの表示切替 |
| L | 歌詞の表示切替 |
| H | 情報表示の切替 |
| R | 解析をやり直す |

コマンドライン: `lucid.exe [ファイル] [--offline] [--reanalyze] [--start 秒]`
- `--offline`: 歌詞のネット検索をしない
- `--reanalyze`: 解析キャッシュを使わない
- `--start 秒`: 指定した位置から再生する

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
cargo test --release -p lucid-core
```

## 構成

```
crates/
  lucid-core/   解析エンジン (デコード・特徴量・歌詞・演出・Visual Score)
  lucid/        Windows アプリ (再生・描画・歌詞表示)
docs/
  ARCHITECTURE.md  設計と技術選定の解説
```

## ロードマップ

- [x] ローカル音声ファイルの再生と事前解析
- [x] テンポ / ビート / キー / コード / 曲構造の推定
- [x] LRC 歌詞 (拡張 LRC の単語タイミング対応) と LRCLIB からの取得
- [x] 歌詞のムード・モチーフ解析 (オフライン辞書)
- [x] 歌詞の行ごとの感情・動き・人称・繰り返しの解析と、それに沿ったワイヤーアニメーション
- [x] 先読み演出 (溜め・ドロップ)
- [ ] Spotify 対応 (WASAPI ループバック + Windows メディアセッション)。方針は ARCHITECTURE.md の 8 章
- [ ] ブルームなどのポストエフェクト、テーマの追加
