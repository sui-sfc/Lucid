//! 音声ファイルのデコード。symphonia (純 Rust) を使うので、Windows でも外部 DLL が要らない。

use anyhow::{Context, Result, anyhow};
use std::fs::File;
use std::path::Path;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTag, StandardVisualKey};

/// 曲のタグ情報。歌詞の検索 (LRCLIB) と画面表示に使う。
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct TrackMeta {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// トラック番号・ディスク番号 (アルバムの収録順に使う)
    pub track: Option<u32>,
    pub disc: Option<u32>,
}

/// デコード済みの音声。サンプルはインターリーブ形式の f32。
pub struct DecodedAudio {
    pub sample_rate: u32,
    pub channels: usize,
    pub samples: Vec<f32>,
    pub meta: TrackMeta,
}

impl DecodedAudio {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }

    pub fn duration(&self) -> f64 {
        self.frames() as f64 / self.sample_rate as f64
    }

    /// 全チャンネルを平均したモノラル信号。
    pub fn mono(&self) -> Vec<f32> {
        let ch = self.channels.max(1);
        self.samples
            .chunks_exact(ch)
            .map(|f| f.iter().sum::<f32>() / ch as f32)
            .collect()
    }
}

fn read_meta(format: &mut Box<dyn symphonia::core::formats::FormatReader>, path: &Path) -> TrackMeta {
    let mut meta = TrackMeta::default();
    {
        let mut md = format.metadata();
        if let Some(rev) = md.skip_to_latest() {
            for tag in &rev.media.tags {
                match &tag.std {
                    Some(StandardTag::TrackTitle(s)) => meta.title = Some(s.to_string()),
                    Some(StandardTag::Artist(s)) => meta.artist = Some(s.to_string()),
                    Some(StandardTag::Album(s)) => meta.album = Some(s.to_string()),
                    Some(StandardTag::TrackNumber(n)) => meta.track = u32::try_from(*n).ok(),
                    Some(StandardTag::DiscNumber(n)) => meta.disc = u32::try_from(*n).ok(),
                    _ => {}
                }
            }
        }
    }
    // タグが無ければ「アーティスト - 曲名.mp3」形式のファイル名から推測する
    if meta.title.is_none() {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        match stem.split_once(" - ") {
            Some((a, t)) => {
                meta.artist.get_or_insert_with(|| a.trim().to_string());
                meta.title = Some(t.trim().to_string());
            }
            None => meta.title = Some(stem.to_string()),
        }
    }
    meta
}

/// 音声ファイルを全デコードせずに、タグ情報と推定再生時間 (秒) だけ高速に読み取る。
/// ライブラリの一覧スキャン用。
pub fn probe_meta(path: &Path) -> Result<(TrackMeta, Option<f64>)> {
    let file = File::open(path).with_context(|| format!("ファイルを開けません: {}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .context("対応していない音声形式です")?;

    let meta = read_meta(&mut format, path);
    let duration = format
        .default_track(TrackType::Audio)
        .and_then(|track| {
            let n_frames = track.num_frames?;
            let rate = track.codec_params.as_ref()?.audio()?.sample_rate?;
            (rate > 0).then_some(n_frames as f64 / rate as f64)
        });
    Ok((meta, duration))
}

/// 埋め込みのジャケット画像 (エンコードされたまま) を取り出す。表紙 (FrontCover) を優先する。
pub fn probe_cover(path: &Path) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .ok()?;
    let mut md = format.metadata();
    let rev = md.skip_to_latest()?;
    let visuals = &rev.media.visuals;
    visuals
        .iter()
        .find(|v| v.usage == Some(StandardVisualKey::FrontCover))
        .or_else(|| visuals.first())
        .map(|v| v.data.to_vec())
}

/// Symphonia の既定のデコーダーに、Opus (純 Rust の `symphonia-opus`) を足した一覧。
/// Symphonia 本体が Opus に対応したらそちらを優先するよう、低い優先度で登録する。
fn codecs() -> &'static symphonia::core::codecs::registry::CodecRegistry {
    use symphonia::core::codecs::registry::CodecRegistry;
    use symphonia::core::common::Tier;
    static REG: std::sync::OnceLock<CodecRegistry> = std::sync::OnceLock::new();
    REG.get_or_init(|| {
        let mut r = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut r);
        r.register_audio_decoder_at_tier::<symphonia_opus::OpusDecoder>(Tier::Fallback);
        r
    })
}

pub fn decode_file(path: &Path) -> Result<DecodedAudio> {
    let file = File::open(path).with_context(|| format!("ファイルを開けません: {}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .context("対応していない音声形式です")?;

    let meta = read_meta(&mut format, path);

    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| anyhow!("音声トラックが見つかりません"))?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| anyhow!("音声トラックの情報が読めません"))?;
    let mut decoder = codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .context("デコーダーを作れません")?;

    let mut samples: Vec<f32> = Vec::new();
    let mut tmp: Vec<f32> = Vec::new();
    let mut sample_rate = 0;
    let mut channels = 0;

    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(Error::IoError(_)) => break, // 末尾の切れたファイルは読めたところまで使う
            Err(e) => return Err(e.into()),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                if sample_rate == 0 {
                    sample_rate = buf.spec().rate();
                    channels = buf.spec().channels().count();
                }
                tmp.resize(buf.samples_interleaved(), 0.0);
                buf.copy_to_slice_interleaved(&mut tmp);
                samples.extend_from_slice(&tmp);
            }
            Err(Error::DecodeError(_)) => continue, // 壊れたパケットは飛ばす
            Err(_) => break,
        }
    }

    if sample_rate == 0 || channels == 0 || samples.is_empty() {
        return Err(anyhow!("音声データが空です"));
    }
    Ok(DecodedAudio { sample_rate, channels, samples, meta })
}
