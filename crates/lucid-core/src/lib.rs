//! Lucid の解析エンジン。
//!
//! 処理は「解析 → 譜面 (Visual Score) → 描画」の 3 段構成で、このクレートは前半 2 段を担当する。
//! GPU やウィンドウには依存しないので、CLI (`lucid-analyze`) やテストからも使える。
//!
//! - [`decode`]   : 音声ファイルを f32 PCM に展開する (symphonia)
//! - [`analysis`] : テンポ・ビート・キー・コード・曲構造などの特徴量を抽出する
//! - [`lyrics`]   : LRC の解析、歌詞の感情・モチーフ解析、LRCLIB からの取得
//! - [`director`] : 特徴量から配色や演出キュー (溜め・ドロップ) を決める「演出家」
//! - [`score`]    : 上記をまとめた Visual Score (JSON でキャッシュできる)
//! - [`sketch`]   : ワイヤーの絵コンテ (LLM が選ぶ部品の組み合わせ)
//! - [`spectrum`] : 再生中に使うリアルタイムのスペクトル計算

pub mod analysis;
pub mod color;
pub mod decode;
pub mod director;
pub mod lyrics;
pub mod score;
pub mod semantics;
pub mod sketch;
pub mod spectrum;

pub use score::VisualScore;

use std::path::Path;

/// 解析パイプラインの進捗。UI のローディング表示に使う。
#[derive(Debug, Clone)]
pub enum Progress {
    Decoding,
    Analyzing(&'static str),
    Lyrics(&'static str),
    /// LLM による歌詞解析の進み具合 (済んだ行, 全体の行)
    Llm(usize, usize),
    Done,
}

/// 解析時のオプション。
#[derive(Debug, Clone, Default)]
pub struct BuildOptions {
    /// true のとき LRCLIB などネットワークへの問い合わせを行わない
    pub offline: bool,
    /// ローカル LLM の設定。None なら辞書ベースの解析だけ
    #[cfg(feature = "llm")]
    pub llm: Option<lyrics::llm::LlmConfig>,
}

/// 音声ファイルから PCM と Visual Score を作る。パイプライン全体の入口。
pub fn build(
    path: &Path,
    opts: &BuildOptions,
    mut progress: impl FnMut(Progress),
) -> anyhow::Result<(decode::DecodedAudio, VisualScore)> {
    progress(Progress::Decoding);
    let audio = decode::decode_file(path)?;

    let features = analysis::analyze(&audio, |stage| progress(Progress::Analyzing(stage)));

    progress(Progress::Lyrics("歌詞を探しています"));
    let lyrics_src = lyrics::find_lyrics(path, &audio.meta, audio.duration(), opts.offline);
    progress(Progress::Lyrics("歌詞を解析しています"));
    #[allow(unused_mut)]
    let mut lyrics = lyrics_src.map(|src| lyrics::analyze(src, audio.duration()));
    #[cfg(feature = "llm")]
    if let (Some(an), Some(cfg)) = (lyrics.as_mut(), &opts.llm)
        && !an.lines.is_empty() {
            match lyrics::llm::LlmClient::connect(cfg) {
                Ok(client) => {
                    client.enrich_with_music(an, Some(&features), cfg.batch, |done, total| {
                        progress(Progress::Llm(done, total));
                        true
                    });
                }
                Err(e) => eprintln!("  … {e} (辞書で解析します)"),
            }
        }

    let score = director::direct(&audio.meta, features, lyrics);
    progress(Progress::Done);
    Ok((audio, score))
}
