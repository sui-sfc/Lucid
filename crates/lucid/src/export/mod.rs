//! 曲を動画 (MP4) に書き出す。
//!
//! 実時間ではなく、決まった fps で 1 フレームずつ描く (重い場面でもコマが落ちない)。
//! 映像は Visual Stage と同じ描画 (Visual Score に沿った演出) を画面なしで描き、GPU で NV12 にして
//! エンコーダーへ渡す。音声は元の曲をそのまま AAC にして入れる。
//! エンコードは Windows 標準の Media Foundation (GPU のハードウェアエンコーダーがあれば自動で使う)。

#[cfg(windows)]
mod mf;

use crate::art::ArtImage;
use crate::city;
use crate::config::ExportConfig;
use crate::render::offscreen::{Offscreen, nv12_len};
use crate::render::text::{TextFrame, lyric_at, lyric_cutin_rects};
use crate::visual::{FxLevel, SceneSettings, Theme, VisualMode, VisualState};
use crate::wire::{self, WireLayer};
use anyhow::{Result, anyhow};
use lucid_core::VisualScore;
use lucid_core::spectrum::RealtimeSpectrum;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;

/// 書き出す映像の見た目 (書き出しを始めたときの設定の写し)。
#[derive(Clone)]
pub struct Look {
    pub mode: VisualMode,
    pub theme: Theme,
    pub fx: FxLevel,
    pub scene_settings: SceneSettings,
    pub wire_user: f32,
    pub bloom: f32,
    pub scene_scale: f32,
    pub motion_scale: f32,
    pub scan_lyrics: bool,
    pub scan_route: bool,
    pub scan_hud: bool,
    pub show_next_lyric: bool,
    pub lyrics_center: bool,
    pub lyric_kinetic: bool,
}

pub struct Request {
    pub samples: Arc<Vec<f32>>,
    pub channels: usize,
    pub sample_rate: u32,
    pub score: VisualScore,
    pub title: String,
    pub art: Option<ArtImage>,
    pub look: Look,
    pub settings: ExportConfig,
    pub out: PathBuf,
}

/// 書き出しを受け取る側 (Windows では Media Foundation)。
pub trait Sink {
    /// NV12 の 1 フレーム
    fn video(&mut self, nv12: &[u8]) -> Result<()>;
    fn finish(self: Box<Self>) -> Result<()>;
}

/// 音声 (16 bit、インターリーブ)。AAC が受け付ける 44.1k / 48k、1〜2 ch にそろえてある
/// (読むのは Windows の Media Foundation のエンコーダーだけ)
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Pcm16 {
    pub samples: Vec<i16>,
    pub rate: u32,
    pub channels: u32,
}

/// 動いている書き出し。
pub struct Job {
    pub title: String,
    pub out: PathBuf,
    pub total: u64,
    done: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    started: Instant,
    rx: Receiver<Result<(), String>>,
}

pub enum JobState {
    Running,
    Done,
    Cancelled,
    Failed(String),
}

impl Job {
    pub fn progress(&self) -> f32 {
        self.done.load(Ordering::Relaxed) as f32 / self.total.max(1) as f32
    }

    /// 残りのおおよその秒数
    pub fn eta(&self) -> Option<f64> {
        let done = self.done.load(Ordering::Relaxed);
        let el = self.started.elapsed().as_secs_f64();
        (done > 30 && el > 2.0).then(|| el / done as f64 * (self.total.saturating_sub(done)) as f64)
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn poll(&self) -> JobState {
        match self.rx.try_recv() {
            Err(TryRecvError::Empty) => JobState::Running,
            Ok(Ok(())) if self.cancel.load(Ordering::Relaxed) => JobState::Cancelled,
            Ok(Ok(())) => JobState::Done,
            Ok(Err(e)) => JobState::Failed(e),
            Err(TryRecvError::Disconnected) => JobState::Failed("書き出しが途中で止まりました".into()),
        }
    }
}

/// 書き出しを裏のスレッドで始める。GPU は画面の描画と同じデバイスを使う。
pub fn start(device: wgpu::Device, queue: wgpu::Queue, req: Request) -> Job {
    let duration = req.samples.len() as f64 / req.channels.max(1) as f64 / req.sample_rate.max(1) as f64;
    let (t0, t1) = req.settings.clip_range(duration);
    let total = ((t1 - t0).max(0.0) * req.settings.fps() as f64).ceil().max(1.0) as u64;
    let done = Arc::new(AtomicU64::new(0));
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel();
    let job = Job { title: req.title.clone(), out: req.out.clone(), total, done: done.clone(), cancel: cancel.clone(), started: Instant::now(), rx };
    std::thread::Builder::new()
        .name("lucid-export".into())
        .spawn(move || {
            let out = req.out.clone();
            let r = run(device, queue, req, total, &done, &cancel);
            if r.is_err() || cancel.load(Ordering::Relaxed) {
                let _ = std::fs::remove_file(&out);
            }
            let _ = tx.send(r.map_err(|e| format!("{e:#}")));
        })
        .expect("書き出しのスレッドを作れません");
    job
}

fn run(device: wgpu::Device, queue: wgpu::Queue, req: Request, total: u64, done: &AtomicU64, cancel: &AtomicBool) -> Result<()> {
    let s = &req.settings;
    let (w, h) = s.size();
    let fps = s.fps();
    let ch = req.channels.max(1);
    let total_frames = req.samples.len() / ch;
    let duration = total_frames as f64 / req.sample_rate.max(1) as f64;
    let (t0, t1) = s.clip_range(duration);
    let f0 = ((t0 * req.sample_rate as f64).round() as usize).min(total_frames);
    let f1 = ((t1 * req.sample_rate as f64).round() as usize).clamp(f0, total_frames);
    let pcm = to_pcm16(&req.samples[f0 * ch..f1 * ch], req.channels, req.sample_rate);

    // エンコーダーは COM を使うので専用のスレッドに置く。フレームのバッファは使い回す
    let (frame_tx, frame_rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(2);
    let (free_tx, free_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<()>>();
    let sink_args = (req.out.clone(), w, h, fps, s.hevc(), s.bitrate() * 1_000_000);
    let encoder = std::thread::Builder::new().name("lucid-encode".into()).spawn(move || -> Result<()> {
        let sink = open_sink(&sink_args.0, sink_args.1, sink_args.2, sink_args.3, sink_args.4, sink_args.5, pcm);
        let mut sink = match sink {
            Ok(s) => {
                let _ = ready_tx.send(Ok(()));
                s
            }
            Err(e) => {
                let _ = ready_tx.send(Err(anyhow!("{e:#}")));
                return Err(e);
            }
        };
        for f in frame_rx {
            sink.video(&f)?;
            let _ = free_tx.send(f);
        }
        sink.finish()
    })?;
    ready_rx.recv().map_err(|_| anyhow!("エンコーダーを開けません"))??;

    let art = req.art.as_ref().map(|a| (a.rgba.as_slice(), a.size[0] as u32, a.size[1] as u32));
    let mut off = Offscreen::new(device, queue, w, h, req.look.scene_scale, art);
    let mut frames = Frames::new(&req, (w as f32, h as f32));
    // 送れない = エンコーダーのスレッドが失敗して止まった (理由は join で受け取る)
    let send = |buf: Vec<u8>| -> bool {
        let ok = frame_tx.send(buf).is_ok();
        if ok {
            done.fetch_add(1, Ordering::Relaxed);
        }
        ok
    };
    let mut buf = Vec::with_capacity(nv12_len(w, h));
    let mut sent_all = true;
    for i in 0..total {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let (vs, segs, rects, text) = frames.step(t0 + i as f64 / fps as f64, 1.0 / fps as f32);
        if off.push(vs, segs, &rects, &text, &mut buf) {
            let next = free_rx.try_recv().unwrap_or_default();
            if !send(std::mem::replace(&mut buf, next)) {
                sent_all = false;
                break;
            }
        }
    }
    if sent_all && !cancel.load(Ordering::Relaxed) && off.flush(&mut buf) {
        sent_all = send(buf);
    }
    drop(frame_tx);
    match encoder.join() {
        Ok(Ok(())) if !sent_all => Err(anyhow!("エンコードに失敗しました")),
        Ok(r) => r,
        Err(_) => Err(anyhow!("エンコーダーが止まりました")),
    }
}

#[cfg(windows)]
fn open_sink(out: &std::path::Path, w: u32, h: u32, fps: u32, hevc: bool, bitrate: u32, pcm: Pcm16) -> Result<Box<dyn Sink>> {
    Ok(Box::new(mf::MfSink::new(out, w, h, fps, hevc, bitrate, pcm)?))
}

#[cfg(not(windows))]
fn open_sink(_out: &std::path::Path, _w: u32, _h: u32, _fps: u32, _hevc: bool, _bitrate: u32, _pcm: Pcm16) -> Result<Box<dyn Sink>> {
    Err(anyhow!("動画の書き出しは Windows だけで使えます"))
}

/// 書き出しのフレームを Visual Stage と同じ手順で作る (Stage の操作 UI と解析 HUD は入れない)。
pub struct Frames<'a> {
    req: &'a Request,
    size: (f32, f32),
    vs: VisualState,
    wire: WireLayer,
    spectrum: RealtimeSpectrum,
}

impl<'a> Frames<'a> {
    pub fn new(req: &'a Request, size: (f32, f32)) -> Self {
        let look = &req.look;
        let mut vs = VisualState::new();
        vs.set_mode(look.mode);
        vs.set_theme(look.theme);
        vs.set_fx_level(look.fx);
        vs.scene_settings = look.scene_settings;
        vs.wire_user = look.wire_user;
        vs.bloom_scale = look.bloom;
        vs.scan_lyrics = look.scan_lyrics;
        vs.scan_route = look.scan_route;
        vs.reset_for(&req.score);
        vs.city_art = req.art.is_some();
        Self { req, size, vs, wire: WireLayer::new(), spectrum: RealtimeSpectrum::new(req.sample_rate as f32) }
    }

    pub fn step(&mut self, t: f64, dt: f32) -> (&VisualState, &[wire::Seg], Vec<crate::render::UiRect>, TextFrame) {
        let req = self.req;
        let (look, s) = (&req.look, &req.settings);
        let size = self.size;
        let frame_pos = (t * req.sample_rate as f64) as usize;
        let spectrum = *self.spectrum.update(&req.samples, req.channels, frame_pos, dt);
        self.vs.update(Some(&req.score), t, dt, size, true, &spectrum);

        let g = self.vs.globals;
        let mut text = TextFrame {
            beat_pulse: g.beat[1],
            beat_phase: g.beat[0],
            time: g.res_time[2],
            main_col: [g.col_main[0], g.col_main[1], g.col_main[2]],
            accent: [g.col_accent[0], g.col_accent[1], g.col_accent[2]],
            ..Default::default()
        };
        let mut rects = Vec::new();
        if s.lyrics {
            let (mut lyric, next) = lyric_at(&req.score, t, look.lyric_kinetic);
            if let Some(l) = &mut lyric {
                l.center = look.lyrics_center;
                rects = lyric_cutin_rects(l, size.0, size.1, text.main_col, text.accent, text.beat_pulse, text.beat_phase, text.time);
            }
            text.lyric = lyric;
            text.next_line = if look.show_next_lyric { next } else { None };
        }
        if s.hud
            && look.scan_hud
            && let Some(cf) = &self.vs.city
        {
            let weight = self.vs.city_weight();
            if weight > 0.05 {
                let inp = city::HudInput {
                    score: &req.score,
                    t,
                    title: &req.title,
                    level: g.energy[0],
                    left: 26.0,
                    top_left_free: true,
                    alpha: ((weight - 0.05) / 0.5).clamp(0.0, 1.0),
                };
                let (labels, mut r) = city::hud(cf, &inp, size);
                text.labels = labels;
                rects.append(&mut r);
            }
        }

        let frame = wire::Frame {
            song_t: t,
            vt: g.res_time[2],
            g: &g,
            aspect: size.0 / size.1.max(1.0),
            spectrum: &spectrum,
            wire_alpha: self.vs.wire_mode,
            show_hud_frame: s.hud,
            motion_scale: look.motion_scale,
            view_offset: [0.0, 0.0],
            view_scale: 1.0,
        };
        self.wire.update(Some(&req.score), &frame);
        let mode = match self.vs.foreground {
            Some(lucid_core::semantics::ForegroundStyle::Wire) => wire::SegMode::Wire,
            Some(lucid_core::semantics::ForegroundStyle::Constellation) => wire::SegMode::Constellation,
            _ => wire::SegMode::HudOnly,
        };
        let segs = self.wire.segs_for(mode, g.res_time[2]);
        (&self.vs, segs, rects, text)
    }
}

/// 曲の PCM (f32 インターリーブ) を AAC に渡せる形 (16 bit、44.1k/48k、1〜2 ch) にする。
pub fn to_pcm16(samples: &[f32], channels: usize, rate: u32) -> Pcm16 {
    let ch = channels.max(1);
    let out_ch = ch.min(2);
    let frames = samples.len() / ch;
    let out_rate = if rate == 44_100 || rate == 48_000 { rate } else if rate.is_multiple_of(44_100) { 44_100 } else { 48_000 };
    if frames == 0 {
        return Pcm16 { samples: Vec::new(), rate: out_rate, channels: out_ch as u32 };
    }
    let q = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16;
    let mut out = Vec::new();
    if out_rate == rate {
        out.reserve(frames * out_ch);
        for f in 0..frames {
            for c in 0..out_ch {
                out.push(q(samples[f * ch + c]));
            }
        }
    } else {
        // 変換元の 1 サンプルの幅で平均してから線形補間する (下げるときの折り返しを抑える)
        let step = rate as f64 / out_rate as f64;
        let n = (frames as f64 / step).floor() as usize;
        let span = step.max(1.0).round() as usize;
        out.reserve(n * out_ch);
        let at = |i: usize, c: usize| samples[i.min(frames - 1) * ch + c];
        for k in 0..n {
            let pos = k as f64 * step;
            let i = pos as usize;
            let frac = (pos - i as f64) as f32;
            for c in 0..out_ch {
                let a: f32 = (0..span).map(|j| at(i + j, c)).sum::<f32>() / span as f32;
                let b: f32 = (0..span).map(|j| at(i + 1 + j, c)).sum::<f32>() / span as f32;
                out.push(q(a + (b - a) * frac));
            }
        }
    }
    Pcm16 { samples: out, rate: out_rate, channels: out_ch as u32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm16_keeps_supported_rates_and_downmixes_to_stereo() {
        let p = to_pcm16(&[0.5, -0.5, 0.0, 1.0, 1.0, 1.0], 3, 48_000);
        assert_eq!((p.rate, p.channels), (48_000, 2));
        assert_eq!(p.samples, vec![16384, -16384, 32767, 32767]);
    }

    #[test]
    fn pcm16_resamples_96k_to_48k() {
        let src: Vec<f32> = (0..9600).map(|i| (i as f32 * 0.001).sin() * 0.5).collect();
        let p = to_pcm16(&src, 1, 96_000);
        assert_eq!((p.rate, p.channels), (48_000, 1));
        assert_eq!(p.samples.len(), 4800);
        let p = to_pcm16(&src, 1, 88_200);
        assert_eq!(p.rate, 44_100);
    }

    #[test]
    fn export_sizes_are_16_9_and_nv12_friendly() {
        for (h, _) in crate::config::EXPORT_HEIGHTS {
            let c = ExportConfig { height: h, ..Default::default() };
            let (w, hh) = c.size();
            assert_eq!(w * 9, hh * 16);
            assert!(w % 4 == 0 && hh % 2 == 0);
            for (aspect, _) in crate::config::EXPORT_ASPECTS {
                let ca = ExportConfig { height: h, aspect: aspect.into(), ..Default::default() };
                let (aw, ah) = ca.size();
                assert!(aw % 4 == 0 && ah % 2 == 0, "{aspect}: {aw}x{ah}");
            }
        }
    }

    /// 書き出しの描画を GPU (lavapipe 可) で実際に動かし、NV12 を RGB に戻して PPM で書き出す。
    /// 合成曲 (12 秒) を 1280x720・30fps で最後まで描き、何枚かを保存する。エンコーダーは通さない。
    /// `LUCID_PREVIEW_DIR=/path cargo test --release -p lucid render_export_frames -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn render_export_frames() {
        use lucid_core::decode::{DecodedAudio, TrackMeta};
        use lucid_core::lyrics::{self, LyricsSource, lrc};
        use lucid_core::{analysis, director};
        let out_dir = std::env::var("LUCID_PREVIEW_DIR").unwrap_or_else(|_| "/tmp/lucid_export".into());
        std::fs::create_dir_all(&out_dir).unwrap();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).expect("GPU アダプタが見つかりません");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();

        let sr = 22050u32;
        let samples: Vec<f32> = (0..sr as usize * 12)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let bt = t % 0.5;
                0.6 * (-bt * 25.0).exp() * (std::f32::consts::TAU * 55.0 * bt).sin() + 0.15 * (std::f32::consts::TAU * 220.0 * t).sin()
            })
            .collect();
        let audio = DecodedAudio { sample_rate: sr, channels: 1, samples, meta: TrackMeta { title: Some("Export Test".into()), artist: None, album: None, track: None, disc: None } };
        let lyr = lyrics::analyze(LyricsSource::Synced { lines: lrc::parse("[00:01.00]EXPORT THE NIGHT\n[00:06.00]FRAME BY FRAME\n[00:11.00]").unwrap(), origin: "t.lrc".into() }, audio.duration());
        let score = director::direct(&audio.meta, analysis::analyze(&audio, |_| {}), Some(lyr));
        let mode = std::env::var("LUCID_EXPORT_MODE").ok().and_then(|m| VisualMode::parse(&m)).unwrap_or(VisualMode::ScanCity);
        let req = Request {
            samples: Arc::new(audio.samples.clone()),
            channels: 1,
            sample_rate: sr,
            score,
            title: "Export Test".into(),
            art: None,
            look: Look {
                mode,
                theme: Theme::Original,
                fx: FxLevel::Normal,
                scene_settings: crate::config::Config::default().visual.scene_settings(),
                wire_user: 1.0,
                bloom: 1.0,
                scene_scale: 0.67,
                motion_scale: 1.0,
                scan_lyrics: true,
                scan_route: true,
                scan_hud: true,
                show_next_lyric: true,
                lyrics_center: false,
                lyric_kinetic: true,
            },
            settings: ExportConfig { height: 1080, fps: 30, ..Default::default() },
            out: PathBuf::from("unused.mp4"),
        };
        let (w, h) = (1280u32, 720u32);
        let mut off = Offscreen::new(device, queue, w, h, req.look.scene_scale, None);
        let mut frames = Frames::new(&req, (w as f32, h as f32));
        let fps = 30u32;
        let total = 12 * fps;
        let started = Instant::now();
        let mut buf = Vec::new();
        let mut got = 0u32;
        let save = [45u32, 150, 300];
        let write = |n: u32, nv12: &[u8]| {
            assert_eq!(nv12.len(), nv12_len(w, h));
            if save.contains(&n) {
                let path = format!("{out_dir}/export_{n:04}.ppm");
                std::fs::write(&path, nv12_to_ppm(nv12, w as usize, h as usize)).unwrap();
                eprintln!("Wrote {path}");
            }
        };
        for i in 0..total {
            let (vs, segs, rects, text) = frames.step(i as f64 / fps as f64, 1.0 / fps as f32);
            if off.push(vs, segs, &rects, &text, &mut buf) {
                write(got, &buf);
                got += 1;
            }
        }
        assert!(off.flush(&mut buf));
        write(got, &buf);
        got += 1;
        assert_eq!(got, total);
        eprintln!("{total} frames in {:.1}s", started.elapsed().as_secs_f64());
    }

    /// NV12 (BT.709 リミテッド) を RGB の PPM に戻す (確認用)。
    fn nv12_to_ppm(nv12: &[u8], w: usize, h: usize) -> Vec<u8> {
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        let uv = &nv12[w * h..];
        for y in 0..h {
            for x in 0..w {
                let yy = (nv12[y * w + x] as f32 - 16.0) / 219.0;
                let i = (y / 2) * w + (x / 2) * 2;
                let cb = (uv[i] as f32 - 128.0) / 224.0;
                let cr = (uv[i + 1] as f32 - 128.0) / 224.0;
                let r = yy + 1.5748 * cr;
                let b = yy + 1.8556 * cb;
                let g = (yy - 0.2126 * r - 0.0722 * b) / 0.7152;
                out.extend([r, g, b].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
            }
        }
        out
    }

    #[test]
    fn nv12_roundtrip_of_gray_is_neutral() {
        // 灰色 (Y=126, U=V=128) は RGB でも灰色に戻る
        let (w, h) = (4, 2);
        let mut nv12 = vec![126u8; w * h];
        nv12.extend([128u8; 4]);
        let ppm = nv12_to_ppm(&nv12, w, h);
        let px = &ppm[ppm.len() - 3..];
        assert!(px[0] == px[1] && px[1] == px[2]);
    }
}
