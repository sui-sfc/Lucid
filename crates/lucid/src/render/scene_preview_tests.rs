//! Scene Layer と SCAN CITY のプレビュー画像の書き出し (`--ignored`)。

use super::*;
use crate::visual::{FxLevel, Theme, VisualMode};
use crate::wire::{Frame, WireLayer};
use lucid_core::decode::{DecodedAudio, TrackMeta};
use lucid_core::lyrics::{self, LyricsSource, lrc};
use lucid_core::semantics::SceneId;
use lucid_core::{analysis, director};

/// Scene Layer の全シーンを、ワイヤー・Atmosphere と合成した実描画で書き出す (ヘッドレス Vulkan)。
/// `LUCID_PREVIEW_DIR=/path cargo test -p lucid render_scene_previews -- --ignored --nocapture`
#[test]
#[ignore]
fn render_scene_previews() {
    let out_dir = std::env::var("LUCID_PREVIEW_DIR").unwrap_or_else(|_| "/tmp/lucid_scene_previews".into());
    std::fs::create_dir_all(&out_dir).unwrap();
    let (w, h) = (1280u32, 720u32);
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        ..Default::default()
    }))
    .expect("Vulkan / GPU アダプタが見つかりません");
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
    let mut core = CoreRenderer::new(device, queue, format, w, h);
    let out_tex = core.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("scene_preview_out"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let out_view = out_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let bytes_per_row = (w * 4).div_ceil(256) * 256;
    let readback = core.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (bytes_per_row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    // 穏やかな短調のバラード風の合成音 + 情景のある歌詞
    let sr = 22050u32;
    let dur_s = 24.0f32;
    let beat = 60.0 / 92.0;
    let mut samples = Vec::with_capacity((sr as f32 * dur_s) as usize);
    for i in 0..(sr as f32 * dur_s) as usize {
        let t = i as f32 / sr as f32;
        let bar = (t / (beat * 4.0)) as usize % 4;
        let freqs: [f32; 3] = match bar {
            0 => [220.0, 261.63, 329.63],
            1 => [174.61, 220.0, 261.63],
            2 => [196.0, 246.94, 293.66],
            _ => [164.81, 207.65, 246.94],
        };
        let env = if t > 10.0 { 0.8 } else { 0.4 };
        let bt = t % beat;
        let kick = 0.5 * (-bt * 30.0).exp() * (std::f32::consts::TAU * 60.0 * bt).sin();
        let chord: f32 = freqs.iter().map(|&f| (std::f32::consts::TAU * f * t).sin()).sum::<f32>() * 0.15;
        samples.push((chord + kick) * env);
    }
    let audio = DecodedAudio { sample_rate: sr, channels: 1, samples, meta: TrackMeta { title: Some("RAIN".into()), artist: None, album: None, track: None, disc: None } };
    let features = analysis::analyze(&audio, |_| {});
    let lrc_text = "[00:01.00]雨の街で君を待っている\n[00:07.00]ネオンが滲む夜に\n[00:13.00]傘を閉じて走り出す\n[00:19.00]明日の空へ\n[00:23.00]";
    let lyr = lyrics::analyze(LyricsSource::Synced { lines: lrc::parse(lrc_text).unwrap(), origin: "demo.lrc".into() }, audio.duration());
    let score = director::direct(&audio.meta, features, Some(lyr));
    eprintln!("scene events: {:?}", score.direction.scenes.iter().map(|e| (e.start, e.scene, e.source)).collect::<Vec<_>>());

    // LUCID_PREVIEW_LAYERS=1 ならリング 6 種と前景 5 種を、そうでなければ 7 シーンを描く
    use crate::visual::Choice;
    use lucid_core::semantics::{ForegroundStyle, RingStyle};
    let mut variants: Vec<(String, SceneId, Choice<RingStyle>, Choice<ForegroundStyle>)> = Vec::new();
    if std::env::var("LUCID_PREVIEW_LAYERS").is_ok() {
        for r in RingStyle::ALL {
            variants.push((format!("ring_{}", r.key()), SceneId::NightSky, Choice::Fixed(r), Choice::Off));
        }
        for f in ForegroundStyle::ALL {
            variants.push((format!("fg_{}", f.key()), SceneId::NightSky, Choice::Off, Choice::Fixed(f)));
        }
    } else {
        for scene in SceneId::ALL {
            variants.push((scene.key().to_string(), scene, Choice::Auto, Choice::Fixed(ForegroundStyle::Wire)));
        }
    }
    let only = std::env::var("LUCID_SCENE_ONLY").ok();
    for (name, scene, ring, fg) in variants {
        if only.as_deref().is_some_and(|o| o != name) {
            continue;
        }
        let mut vs = VisualState::new();
        vs.set_mode(VisualMode::CyberWire);
        vs.set_theme(Theme::Original);
        vs.set_fx_level(FxLevel::Normal);
        vs.reset_for(&score);
        vs.scene_settings.fixed = Some(scene);
        vs.scene_settings.ring = ring;
        vs.scene_settings.foreground = fg;
        let mut wire = WireLayer::new();
        let mut spec = [0.0f32; 64];
        let target_t = 14.0;
        for step in 0..90 {
            let t = target_t - 1.5 + step as f64 * (1.5 / 89.0);
            for (k, s) in spec.iter_mut().enumerate() {
                let u = k as f32 / 64.0;
                *s = (0.15 + 0.5 * (1.0 - u * 0.7) * (0.5 + 0.5 * (t as f32 * 4.0 + k as f32 * 0.4).sin())).clamp(0.0, 1.0);
            }
            vs.update(Some(&score), t, 1.0 / 60.0, (w as f32, h as f32), true, &spec);
        }
        let g = vs.globals;
        let frame = Frame {
            song_t: target_t,
            vt: g.res_time[2],
            g: &g,
            aspect: w as f32 / h as f32,
            spectrum: &spec,
            wire_alpha: vs.wire_mode,
            show_hud_frame: false,
            motion_scale: 1.0,
            view_offset: [0.0, 0.0],
            view_scale: 1.0,
        };
        for _ in 0..20 {
            wire.update(Some(&score), &frame);
        }
        let tf = TextFrame {
            lyric: None,
            next_line: None,
            hud: None,
            center: None,
            hud_top: 0.0,
            hud_left: 0.0,
            beat_pulse: g.beat[1],
            beat_phase: g.beat[0],
            time: g.res_time[2],
            main_col: [g.col_main[0], g.col_main[1], g.col_main[2]],
            accent: [g.col_accent[0], g.col_accent[1], g.col_accent[2]],
            labels: Vec::new(),
        };
        let mut enc = core.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let mode = match vs.foreground {
            Some(ForegroundStyle::Wire) => crate::wire::SegMode::Wire,
            Some(ForegroundStyle::Constellation) => crate::wire::SegMode::Constellation,
            _ => crate::wire::SegMode::HudOnly,
        };
        let segs = wire.segs_for(mode, g.res_time[2]).to_vec();
        core.encode_frame(&mut enc, &out_view, &vs, &segs, &[], &tf);
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &out_tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &readback, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bytes_per_row), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        core.queue.submit(Some(enc.finish()));
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = core.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().unwrap();
        let mut ppm = Vec::with_capacity((w * h * 3 + 32) as usize);
        ppm.extend_from_slice(format!("P6\n{w} {h}\n255\n").as_bytes());
        for row in 0..h {
            let start = (row * bytes_per_row) as usize;
            for col in 0..w as usize {
                let px = start + col * 4;
                ppm.extend_from_slice(&data[px..px + 3]);
            }
        }
        drop(data);
        readback.unmap();
        let path = format!("{out_dir}/{name}.ppm");
        std::fs::write(&path, ppm).unwrap();
        eprintln!("Wrote {path} (scene uniform: {:?})", vs.scene.ids);
    }
}

/// スキャン都市を、曲の何か所かで実描画して書き出す (カメラのカット・走査・HUD の確認用)。
/// `LUCID_PREVIEW_DIR=/path cargo test -p lucid render_scan_city_previews -- --ignored --nocapture`
#[test]
#[ignore]
fn render_scan_city_previews() {
    let out_dir = std::env::var("LUCID_PREVIEW_DIR").unwrap_or_else(|_| "/tmp/lucid_scan_previews".into());
    std::fs::create_dir_all(&out_dir).unwrap();
    let (w, h) = (1280u32, 720u32);
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        ..Default::default()
    }))
    .expect("Vulkan / GPU アダプタが見つかりません");
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
    let mut core = CoreRenderer::new(device, queue, format, w, h);
    // 投影の確認用に、斜めの縞のアルバムアート
    let art: Vec<u8> = (0..64 * 64)
        .flat_map(|i| {
            let (x, y) = (i % 64, i / 64);
            if ((x + y) / 8) % 2 == 0 { [240u8, 90, 160, 255] } else { [40u8, 200, 230, 255] }
        })
        .collect();
    core.set_city_art(Some((&art, 64, 64)));
    let out_tex = core.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("scan_preview_out"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let out_view = out_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let bytes_per_row = (w * 4).div_ceil(256) * 256;
    let readback = core.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (bytes_per_row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    // 128 BPM の打ち込み風: 前半は静か、後半でキックとベースが入る
    let sr = 22050u32;
    let dur_s = 75.0f32;
    let beat = 60.0 / 128.0;
    let mut samples = Vec::with_capacity((sr as f32 * dur_s) as usize);
    for i in 0..(sr as f32 * dur_s) as usize {
        let t = i as f32 / sr as f32;
        let bar = (t / (beat * 4.0)) as usize % 4;
        let root: f32 = [110.0, 87.31, 98.0, 82.41][bar];
        // 48〜58 秒は静かな間奏 (停電)、58 秒からまた盛り上がる
        let brk = (48.0..58.0).contains(&t);
        let loud = if brk {
            0.12
        } else if t > 24.0 {
            1.0
        } else if t > 12.0 {
            0.55
        } else {
            0.25
        };
        let bt = t % beat;
        let kick = if t > 12.0 && !brk { 0.7 * (-bt * 28.0).exp() * (std::f32::consts::TAU * 55.0 * bt).sin() } else { 0.0 };
        let hat = if t > 24.0 && !brk { 0.08 * (-((t + beat * 0.5) % beat) * 60.0).exp() * ((i as f32 * 12.9898).sin() * 43758.5).fract() } else { 0.0 };
        let pad: f32 = [1.0f32, 1.19, 1.5].iter().map(|k| (std::f32::consts::TAU * root * 2.0 * k * t).sin()).sum::<f32>() * 0.12;
        let bass = if t > 24.0 && !brk { 0.25 * (std::f32::consts::TAU * root * t).sin().signum() * 0.5 } else { 0.0 };
        samples.push((pad * loud + kick + hat + bass) * 0.8);
    }
    let audio = DecodedAudio {
        sample_rate: sr,
        channels: 1,
        samples,
        meta: TrackMeta { title: Some("Night Survey".into()), artist: None, album: None, track: None, disc: None },
    };
    let features = analysis::analyze(&audio, |_| {});
    let lrc_default = "[00:02.00]RUN UNTIL DAWN\n[00:09.00]OVER THE CITY OF LIGHT\n[00:16.00]I CAN HEAR YOUR VOICE\n[00:23.00]INTO THE NEON SEA\n[00:30.00]HIGHER AND HIGHER\n[00:37.00]LIGHT UP THIS NIGHT\n[00:44.00]";
    // LUCID_PREVIEW_LRC に LRC のファイルを渡すと、その歌詞で描く (日本語の歌詞の見え方の確認など)
    let lrc_file = std::env::var("LUCID_PREVIEW_LRC").ok().and_then(|p| std::fs::read_to_string(p).ok());
    let lrc_text = lrc_file.as_deref().unwrap_or(lrc_default);
    let lyr = lyrics::analyze(LyricsSource::Synced { lines: lrc::parse(lrc_text).unwrap(), origin: "demo.lrc".into() }, audio.duration());
    let score = director::direct(&audio.meta, features, Some(lyr));
    eprintln!("sections: {:?}", score.music.sections.iter().map(|s| (s.start, s.kind)).collect::<Vec<_>>());
    {
        let geo = crate::city::CityGeometry::generate(7, &crate::city::CityProfile::from_score(&score));
        eprintln!("profile: {:?}", geo.profile);
        let plan = crate::city::CityPlan::new(&score, &geo, true);
        let cuts: Vec<String> = plan.cut_times().iter().zip(plan.shot_kinds()).map(|(t, k)| format!("{t:.2}:{k:?}")).collect();
        eprintln!("cuts: {}", cuts.join(" "));
        // 飛行ルート: カットなしの一本。カメラは飛び移らず、ビルの中に入らない
        assert_eq!(plan.cut_times().len(), 1, "飛行ルートにカットがある");
        let mut prev: Option<[f32; 3]> = None;
        let mut max_step = 0.0f32;
        for k in 0..(75 * 60) {
            let t = k as f64 / 60.0;
            let audio = crate::city::CityAudioInput { level: 0.5, ..Default::default() };
            let f = plan.frame(&geo, t, (1280.0, 720.0), 0.5, 0.5, &audio, false);
            let e = f.cam_pos;
            assert!(e[1] > geo.roof_at(e[0], e[2]) + 0.3, "t={t:.2} カメラがビルの中 {e:?}");
            if let Some(p) = prev {
                max_step = max_step.max(((e[0] - p[0]).powi(2) + (e[1] - p[1]).powi(2) + (e[2] - p[2]).powi(2)).sqrt());
            }
            prev = Some(e);
        }
        eprintln!("route max step per frame: {max_step:.2}");
        assert!(max_step < 2.0, "カメラが飛び移った ({max_step})");
        let plan = crate::city::CityPlan::new(&score, &geo, false);
        // カットは小節頭 (最初のカットは曲の頭) にそろう
        let downbeats: Vec<f64> = score.music.beats.iter().filter(|b| b.downbeat).map(|b| b.t).collect();
        for t in plan.cut_times().iter().skip(1) {
            assert!(
                downbeats.iter().any(|d| (d - t).abs() < 1e-6) || score.music.sections.iter().any(|s| (s.start - t).abs() < 1e-6),
                "cut {t} is not on a downbeat"
            );
        }
    }

    // 歌詞が街に刻まれて見えている割合 (歌詞のある行の間)
    {
        let mut vs = VisualState::new();
        vs.set_mode(VisualMode::ScanCity);
        vs.reset_for(&score);
        let spec = [0.35f32; 64];
        let (mut on, mut total) = (0, 0);
        for k in 0..(44 * 30) {
            let t = k as f64 / 30.0;
            vs.update(Some(&score), t, 1.0 / 30.0, (w as f32, h as f32), true, &spec);
            if t >= 2.0 {
                total += 1;
                if vs.city.as_ref().is_some_and(|c| c.uniform.lyric[1] > 0.5) {
                    on += 1;
                }
            }
        }
        eprintln!("lyrics shown {on}/{total} frames ({:.0}%)", on as f64 * 100.0 / total.max(1) as f64);
    }
    let times: Vec<f64> = std::env::var("LUCID_SCAN_TIMES")
        .ok()
        .map(|v| v.split(',').filter_map(|x| x.trim().parse().ok()).collect())
        .unwrap_or_else(|| vec![1.0, 2.5, 6.0, 13.0, 19.0, 25.5, 30.0, 37.0, 44.0]);
    for (n, &target_t) in times.iter().enumerate() {
        let mut vs = VisualState::new();
        vs.set_mode(VisualMode::ScanCity);
        vs.set_theme(Theme::Original);
        vs.set_fx_level(FxLevel::Normal);
        vs.reset_for(&score);
        vs.city_art = true;
        let spec = [0.35f32; 64];
        for step in 0..240 {
            let t = (target_t - 4.0 + step as f64 / 60.0).max(0.0);
            vs.update(Some(&score), t, 1.0 / 60.0, (w as f32, h as f32), true, &spec);
        }
        let g = vs.globals;
        let cf = vs.city.as_ref().expect("スキャン都市が描かれていない");
        let inp =
            crate::city::HudInput { score: &score, t: target_t, title: "Night Survey", level: g.energy[0], left: 26.0, top_left_free: true, alpha: 1.0 };
        let (labels, rects) = crate::city::hud(cf, &inp, (w as f32, h as f32));
        eprintln!("lyric={:?} u={:?}", vs.city_lyric.as_ref().map(|l| (&l.text, l.wall, l.shown_at)), cf.uniform.lyric);
        if let (Some(l), Some(p), Some(g)) = (vs.city_lyric.as_ref(), vs.city_plan_ref(), vs.city_geo_ref()) {
            eprintln!("  visible now: {}", p.lyric_visible(g, &l.wall, target_t, (w as f32, h as f32), vs.camera_movement()));
        }
        eprintln!("t={target_t:5.1} shot={:?} {:?}/{:?} scan#{} progress={:.2} cam={:?}", cf.shot, cf.render, cf.shape, cf.scan_index, cf.scan_progress, cf.cam_pos);
        let tf = TextFrame {
            lyric: None,
            next_line: None,
            hud: None,
            center: None,
            hud_top: 0.0,
            hud_left: 0.0,
            beat_pulse: g.beat[1],
            beat_phase: g.beat[0],
            time: g.res_time[2],
            main_col: [g.col_main[0], g.col_main[1], g.col_main[2]],
            accent: [g.col_accent[0], g.col_accent[1], g.col_accent[2]],
            labels,
        };
        let mut enc = core.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        core.encode_frame(&mut enc, &out_view, &vs, &[], &rects, &tf);
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &out_tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bytes_per_row), rows_per_image: Some(h) },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        core.queue.submit(Some(enc.finish()));
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = core.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().unwrap();
        let mut ppm = Vec::with_capacity((w * h * 3 + 32) as usize);
        ppm.extend_from_slice(format!("P6\n{w} {h}\n255\n").as_bytes());
        for row in 0..h {
            let start = (row * bytes_per_row) as usize;
            for col in 0..w as usize {
                let px = start + col * 4;
                ppm.extend_from_slice(&data[px..px + 3]);
            }
        }
        drop(data);
        readback.unmap();
        let path = format!("{out_dir}/scan_{n:02}.ppm");
        std::fs::write(&path, ppm).unwrap();
        eprintln!("Wrote {path}");
    }
}
