//! 音声再生 (cpal → Windows では WASAPI)。
//!
//! デコード済みの PCM をメモリに持ち、出力コールバックで直接書き出す。
//! 自前で再生位置を管理するので、描画との同期を正確に取れる。
//! 出力デバイスとファイルのサンプルレートが違う場合は線形補間でリサンプルする。

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

const NO_SEEK: u64 = u64::MAX;

/// 出力バッファのフレーム数 (0 = デバイスの既定)。設定から変える
static BUFFER_FRAMES: AtomicU32 = AtomicU32::new(0);

pub fn set_buffer_frames(frames: u32) {
    BUFFER_FRAMES.store(frames, Ordering::Relaxed);
}

struct Shared {
    samples: Arc<Vec<f32>>,
    channels: usize,
    /// 再生位置 (入力側のフレーム番号、f64 のビット列)
    pos: AtomicU64,
    /// 最後にコールバックが位置を書いた時刻 (base からのナノ秒)
    stamp_ns: AtomicU64,
    seek: AtomicU64,
    playing: AtomicBool,
    volume: AtomicU32,
    base: Instant,
    /// デバイスが無いときの代わりの時計が動いているか
    clock: AtomicBool,
}

pub struct Player {
    /// None のときは音声デバイスが無く、時計だけで再生位置を進めている
    _stream: Option<cpal::Stream>,
    shared: Arc<Shared>,
    pub sample_rate: u32,
    frames: usize,
}

/// 出力デバイスの一覧 (保存用の ID, 表示名)。
pub fn output_devices() -> Vec<(String, String)> {
    let host = cpal::default_host();
    let Ok(devs) = host.output_devices() else { return Vec::new() };
    devs.filter_map(|d| {
        let id = d.id().ok()?.to_string();
        let name = d.description().map(|x| x.name().to_string()).unwrap_or_else(|_| d.to_string());
        Some((id, name))
    })
    .collect()
}

impl Player {
    /// 音声デバイスを開く。開けなければ無音のまま映像だけ進める (デバイス未接続の PC でも動かすため)。
    /// `device` は `output_devices` の ID。None か見つからなければ既定のデバイス。
    pub fn new(samples: Arc<Vec<f32>>, channels: usize, sample_rate: u32, device: Option<&str>) -> Self {
        let frames = samples.len() / channels.max(1);
        let shared = Arc::new(Shared {
            samples,
            channels,
            pos: AtomicU64::new(0f64.to_bits()),
            stamp_ns: AtomicU64::new(0),
            seek: AtomicU64::new(NO_SEEK),
            playing: AtomicBool::new(false),
            volume: AtomicU32::new(1f32.to_bits()),
            base: Instant::now(),
            clock: AtomicBool::new(false),
        });
        let mut p = Self { _stream: None, shared, sample_rate, frames };
        p.open(device);
        p
    }

    fn open(&mut self, device: Option<&str>) {
        // 時計を止めてから古い出力を閉じる (両方で位置を進めないように)
        self.shared.clock.store(false, Ordering::SeqCst);
        self._stream = None;
        match open_stream(self.shared.clone(), self.sample_rate, device) {
            Ok(s) => self._stream = Some(s),
            Err(e) => {
                eprintln!("音声出力を開けません。無音で再生します: {e:#}");
                self.shared.clock.store(true, Ordering::SeqCst);
                spawn_clock(Arc::downgrade(&self.shared), self.sample_rate, self.frames);
            }
        }
    }

    /// 再生位置・音量はそのままで出力デバイスを切り替える。
    pub fn switch_device(&mut self, device: Option<&str>) {
        self.open(device);
    }

    pub fn has_audio(&self) -> bool {
        self._stream.is_some()
    }

    pub fn duration(&self) -> f64 {
        self.frames as f64 / self.sample_rate as f64
    }

    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    pub fn set_playing(&self, on: bool) {
        // 曲の最後で再生を押したら頭から
        if on && self.position() >= self.duration() - 0.05 {
            self.seek(0.0);
        }
        self.shared.playing.store(on, Ordering::Relaxed);
    }

    pub fn seek(&self, sec: f64) {
        let f = (sec.clamp(0.0, self.duration()) * self.sample_rate as f64).to_bits();
        self.shared.seek.store(f, Ordering::Relaxed);
        self.shared.pos.store(f, Ordering::Relaxed);
        self.shared.stamp_ns.store(self.shared.base.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.shared.volume.load(Ordering::Relaxed))
    }

    pub fn set_volume(&self, v: f32) {
        self.shared.volume.store(v.clamp(0.0, 1.5).to_bits(), Ordering::Relaxed);
    }

    /// 現在の再生位置 (秒)。コールバックは 10ms 程度の塊で進むので、
    /// その間は経過時間で補って描画がカクつかないようにする。
    pub fn position(&self) -> f64 {
        let s = &self.shared;
        let pos = f64::from_bits(s.pos.load(Ordering::Relaxed)) / self.sample_rate as f64;
        if !s.playing.load(Ordering::Relaxed) {
            return pos;
        }
        let since = s.base.elapsed().as_nanos() as u64 - s.stamp_ns.load(Ordering::Relaxed).min(s.base.elapsed().as_nanos() as u64);
        (pos + (since as f64 / 1e9).min(0.1)).min(self.duration())
    }
}

impl crate::audio_source::AudioSource for Player {
    fn has_audio(&self) -> bool {
        Player::has_audio(self)
    }
    fn duration(&self) -> f64 {
        Player::duration(self)
    }
    fn position(&self) -> f64 {
        Player::position(self)
    }
    fn is_playing(&self) -> bool {
        Player::is_playing(self)
    }
    fn set_playing(&self, on: bool) {
        Player::set_playing(self, on)
    }
    fn seek(&self, sec: f64) {
        Player::seek(self, sec)
    }
    fn volume(&self) -> f32 {
        Player::volume(self)
    }
    fn set_volume(&self, v: f32) {
        Player::set_volume(self, v)
    }
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    fn pcm(&self) -> Option<(&[f32], usize)> {
        Some((self.shared.samples.as_slice(), self.shared.channels))
    }
    fn set_output_device(&mut self, device: Option<&str>) {
        self.switch_device(device)
    }
}

fn open_stream(shared: Arc<Shared>, sample_rate: u32, device: Option<&str>) -> Result<cpal::Stream> {
    let host = cpal::default_host();
    let chosen = device.and_then(|id| id.parse::<cpal::DeviceId>().ok()).and_then(|id| host.device_by_id(&id));
    if device.is_some() && chosen.is_none() {
        eprintln!("選んだ出力デバイスが見つからないので既定のデバイスを使います");
    }
    let device = chosen.or_else(|| host.default_output_device()).ok_or_else(|| anyhow!("音声出力デバイスが見つかりません"))?;
    let supported = device.default_output_config().context("出力設定を取得できません")?;
    let format = supported.sample_format();
    let range = *supported.buffer_size();
    let mut config: cpal::StreamConfig = supported.into();
    let want = BUFFER_FRAMES.load(Ordering::Relaxed);
    if want > 0 {
        // デバイスが受け付ける範囲に丸める (範囲が分からなければそのまま頼む)
        let frames = match range {
            cpal::SupportedBufferSize::Range { min, max } => want.clamp(min, max),
            cpal::SupportedBufferSize::Unknown => want,
        };
        config.buffer_size = cpal::BufferSize::Fixed(frames);
    }
    use cpal::SampleFormat as F;
    let stream = match format {
        F::F32 => build::<f32>(&device, config, shared, sample_rate),
        F::I16 => build::<i16>(&device, config, shared, sample_rate),
        F::I32 => build::<i32>(&device, config, shared, sample_rate),
        F::U16 => build::<u16>(&device, config, shared, sample_rate),
        F::F64 => build::<f64>(&device, config, shared, sample_rate),
        f => Err(anyhow!("未対応のサンプル形式です: {f}")),
    }?;
    stream.play().context("再生を開始できません")?;
    Ok(stream)
}

/// 音声デバイスが無いときの代わりの時計。Player が破棄されると止まる。
fn spawn_clock(shared: std::sync::Weak<Shared>, rate: u32, frames: usize) {
    std::thread::spawn(move || {
        let mut last = Instant::now();
        while let Some(s) = shared.upgrade() {
            if !s.clock.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            let now = Instant::now();
            let seek = s.seek.swap(NO_SEEK, Ordering::Relaxed);
            let mut pos = if seek != NO_SEEK { f64::from_bits(seek) } else { f64::from_bits(s.pos.load(Ordering::Relaxed)) };
            if s.playing.load(Ordering::Relaxed) {
                pos += (now - last).as_secs_f64() * rate as f64;
                if pos + 1.0 >= frames as f64 {
                    pos = frames.saturating_sub(1) as f64;
                    s.playing.store(false, Ordering::Relaxed);
                }
            }
            last = now;
            s.pos.store(pos.to_bits(), Ordering::Relaxed);
            s.stamp_ns.store(s.base.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
    });
}

fn build<T>(device: &cpal::Device, config: cpal::StreamConfig, shared: Arc<Shared>, src_rate: u32) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let out_ch = config.channels as usize;
    let ratio = src_rate as f64 / config.sample_rate as f64;
    let in_ch = shared.channels;
    let frames = shared.samples.len() / in_ch.max(1);
    let stream = device.build_output_stream(
        config,
        move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
            let s = &*shared;
            let seek = s.seek.swap(NO_SEEK, Ordering::Relaxed);
            let mut pos = if seek != NO_SEEK { f64::from_bits(seek) } else { f64::from_bits(s.pos.load(Ordering::Relaxed)) };
            let playing = s.playing.load(Ordering::Relaxed);
            let vol = f32::from_bits(s.volume.load(Ordering::Relaxed));
            for frame in out.chunks_mut(out_ch) {
                if !playing || pos + 1.0 >= frames as f64 {
                    frame.iter_mut().for_each(|v| *v = T::from_sample(0.0));
                    continue;
                }
                let i = pos as usize;
                let f = (pos - i as f64) as f32;
                for (c, v) in frame.iter_mut().enumerate() {
                    // 入力がモノラルなら全チャンネルに、ステレオ以上ならそのまま (余るチャンネルは無音)
                    let sc = if in_ch == 1 { 0 } else if c < in_ch { c } else { usize::MAX };
                    let x = if sc == usize::MAX {
                        0.0
                    } else {
                        let a = s.samples[i * in_ch + sc];
                        let b = s.samples[(i + 1) * in_ch + sc];
                        a + (b - a) * f
                    };
                    *v = T::from_sample(x * vol);
                }
                pos += ratio;
            }
            if playing && pos + 1.0 >= frames as f64 {
                s.playing.store(false, Ordering::Relaxed);
            }
            s.pos.store(pos.to_bits(), Ordering::Relaxed);
            s.stamp_ns.store(s.base.elapsed().as_nanos() as u64, Ordering::Relaxed);
        },
        |err| eprintln!("音声出力エラー: {err}"),
        None,
    )?;
    Ok(stream)
}
