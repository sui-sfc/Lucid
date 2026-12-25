//! 画面を持たない描画 (動画の書き出し用)。
//!
//! 実時間の描画と同じ [`CoreRenderer`] で 1 フレームずつ描き、GPU の上で NV12 (BT.709) に変換して読み戻す。
//! 読み戻しは 2 枚のバッファを交互に使い、GPU が次のフレームを描いている間に前のフレームを取り出す。

use super::text::TextFrame;
use super::{CoreRenderer, UiRect};
use crate::visual::VisualState;
use crate::wire::Seg;

/// RGBA8 の sRGB で描いて、NV12 に変換する。
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

pub struct Offscreen {
    core: CoreRenderer,
    width: u32,
    height: u32,
    target_view: wgpu::TextureView,
    nv12_pipeline: wgpu::ComputePipeline,
    nv12_bg: wgpu::BindGroup,
    nv12_buf: wgpu::Buffer,
    readback: [wgpu::Buffer; 2],
    /// 読み戻し待ちのフレーム (バッファの番号と、そのフレームを出した submit)
    pending: Option<(usize, wgpu::SubmissionIndex)>,
    next: usize,
}

impl Offscreen {
    /// `width` は 4 の倍数、`height` は 2 の倍数にする (NV12 の 1 スレッドが 4x2 画素を受け持つ)。
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, width: u32, height: u32, scene_scale: f32, art: Option<(&[u8], u32, u32)>) -> Self {
        assert!(width.is_multiple_of(4) && height.is_multiple_of(2), "動画の大きさは幅 4・高さ 2 の倍数");
        let mut core = CoreRenderer::new(device.clone(), queue, FORMAT, width, height);
        core.set_scene_scale(scene_scale);
        core.set_city_art(art);
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("export_target"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            // 変換では sRGB のまま (ガンマのかかった値) を読みたいので、Unorm としても見られるようにする
            view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
        });
        let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let raw_view = target.create_view(&wgpu::TextureViewDescriptor { format: Some(wgpu::TextureFormat::Rgba8Unorm), ..Default::default() });

        let size = nv12_len(width, height) as u64;
        let nv12_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("export_nv12"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = std::array::from_fn(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("export_readback"),
                size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        });
        let dims = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("export_dims"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        core.queue.write_buffer(&dims, 0, bytemuck::cast_slice(&[width, height, 0, 0]));
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nv12"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/nv12.wgsl").into()),
        });
        let nv12_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("nv12"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let nv12_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nv12"),
            layout: &nv12_pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&raw_view) },
                wgpu::BindGroupEntry { binding: 1, resource: nv12_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: dims.as_entire_binding() },
            ],
        });
        Self { core, width, height, target_view, nv12_pipeline, nv12_bg, nv12_buf, readback, pending: None, next: 0 }
    }

    /// 1 フレーム描いて GPU に送る。ひとつ前のフレームが読み戻せたら `out` に入れて true を返す。
    pub fn push(&mut self, vs: &VisualState, wire: &[Seg], ui: &[UiRect], text: &TextFrame, out: &mut Vec<u8>) -> bool {
        let idx = self.next;
        self.next = 1 - idx;
        let mut enc = self.core.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("export_frame") });
        self.core.encode_frame(&mut enc, &self.target_view, vs, wire, ui, text);
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("nv12"), timestamp_writes: None });
            pass.set_pipeline(&self.nv12_pipeline);
            pass.set_bind_group(0, &self.nv12_bg, &[]);
            pass.dispatch_workgroups((self.width / 4).div_ceil(8), (self.height / 2).div_ceil(8), 1);
        }
        enc.copy_buffer_to_buffer(&self.nv12_buf, 0, &self.readback[idx], 0, None);
        let sub = self.core.queue.submit(Some(enc.finish()));
        self.core.text.trim();
        let got = self.take(out);
        self.pending = Some((idx, sub));
        got
    }

    /// 残っている最後のフレームを読み戻す。
    pub fn flush(&mut self, out: &mut Vec<u8>) -> bool {
        self.take(out)
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let Some((idx, sub)) = self.pending.take() else { return false };
        let buf = &self.readback[idx];
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = self.core.device.poll(wgpu::PollType::Wait { submission_index: Some(sub), timeout: None });
        if !matches!(rx.recv(), Ok(Ok(()))) {
            return false;
        }
        {
            let data = slice.get_mapped_range().unwrap();
            out.clear();
            out.extend_from_slice(&data);
        }
        buf.unmap();
        true
    }
}

/// NV12 の 1 フレームのバイト数 (Y 面 + UV 面)。
pub fn nv12_len(width: u32, height: u32) -> usize {
    (width * height + width * height / 2) as usize
}
