//! 描画ターゲット (HDR・ブルーム) とパイプライン・バッファを作る小さな関数。

use super::*;

pub(super) fn run_fs_pass(
    enc: &mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
    pipe: &wgpu::RenderPipeline,
    bg: &wgpu::BindGroup,
) {
    let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipe);
    pass.set_bind_group(0, bg, &[]);
    pass.draw(0..3, 0..1);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn create_targets(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    sampler: &wgpu::Sampler,
    bloom_bgl: &wgpu::BindGroupLayout,
    post_bgl: &wgpu::BindGroupLayout,
    buf_bright: &wgpu::Buffer,
    buf_h1: &wgpu::Buffer,
    buf_v1: &wgpu::Buffer,
    buf_down_q: &wgpu::Buffer,
    buf_qh: &wgpu::Buffer,
    buf_qv: &wgpu::Buffer,
    scene_buf: &wgpu::Buffer,
    composite_bgl: &wgpu::BindGroupLayout,
    scene_scale: f32,
    w: u32,
    h: u32,
) -> PostTargets {
    let mk_tex = |label: &str, tw: u32, th: u32| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: tw.max(1), height: th.max(1), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default())
    };
    let bw = (w / 2).max(1);
    let bh = (h / 2).max(1);
    let qw = (w / 4).max(1);
    let qh = (h / 4).max(1);
    let scene_view = mk_tex("hdr_scene", w, h);
    let scene_low_view = mk_tex("scene_low", (w as f32 * scene_scale).round() as u32, (h as f32 * scene_scale).round() as u32);
    let composite_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("composite_bg"),
        layout: composite_bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&scene_low_view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            wgpu::BindGroupEntry { binding: 2, resource: scene_buf.as_entire_binding() },
        ],
    });
    let bloom_a_view = mk_tex("bloom_a", bw, bh);
    let bloom_b_view = mk_tex("bloom_b", bw, bh);
    let bloom_qa_view = mk_tex("bloom_qa", qw, qh);
    let bloom_qb_view = mk_tex("bloom_qb", qw, qh);

    let (sw, sh) = (1.0 / w.max(1) as f32, 1.0 / h.max(1) as f32);
    let (tbw, tbh) = (1.0 / bw as f32, 1.0 / bh as f32);
    let (tqw, tqh) = (1.0 / qw as f32, 1.0 / qh as f32);
    queue.write_buffer(buf_bright, 0, bytemuck::bytes_of(&BloomParams { dir_thresh: [sw, sh, 0.72, 0.45] }));
    queue.write_buffer(buf_h1, 0, bytemuck::bytes_of(&BloomParams { dir_thresh: [tbw * 1.15, 0.0, 0.0, 0.0] }));
    queue.write_buffer(buf_v1, 0, bytemuck::bytes_of(&BloomParams { dir_thresh: [0.0, tbh * 1.15, 0.0, 0.0] }));
    // 1/4 解像度へのダウンサンプルは閾値 0 (すでに高輝度抽出済み)
    queue.write_buffer(buf_down_q, 0, bytemuck::bytes_of(&BloomParams { dir_thresh: [tbw, tbh, 0.0, 0.01] }));
    queue.write_buffer(buf_qh, 0, bytemuck::bytes_of(&BloomParams { dir_thresh: [tqw * 1.75, 0.0, 0.0, 0.0] }));
    queue.write_buffer(buf_qv, 0, bytemuck::bytes_of(&BloomParams { dir_thresh: [0.0, tqh * 1.75, 0.0, 0.0] }));

    let mk_bloom_bg = |label: &str, src: &wgpu::TextureView, buf: &wgpu::Buffer| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: bloom_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(src) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: buf.as_entire_binding() },
            ],
        })
    };
    let bright_bg = mk_bloom_bg("bright_bg", &scene_view, buf_bright);
    let blur_h1_bg = mk_bloom_bg("blur_h1_bg", &bloom_a_view, buf_h1);
    let blur_v1_bg = mk_bloom_bg("blur_v1_bg", &bloom_b_view, buf_v1);
    let down_q_bg = mk_bloom_bg("down_q_bg", &bloom_a_view, buf_down_q);
    let blur_qh_bg = mk_bloom_bg("blur_qh_bg", &bloom_qa_view, buf_qh);
    let blur_qv_bg = mk_bloom_bg("blur_qv_bg", &bloom_qb_view, buf_qv);

    let post_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("post_bg"),
        layout: post_bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&scene_view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&bloom_a_view) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&bloom_qa_view) },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(sampler) },
            wgpu::BindGroupEntry { binding: 4, resource: scene_buf.as_entire_binding() },
        ],
    });

    PostTargets {
        scene_view,
        scene_low_view,
        composite_bg,
        bloom_a_view,
        bloom_b_view,
        bloom_qa_view,
        bloom_qb_view,
        bright_bg,
        blur_h1_bg,
        blur_v1_bg,
        down_q_bg,
        blur_qh_bg,
        blur_qv_bg,
        post_bg,
    }
}

pub(super) fn instance_buffer(device: &wgpu::Device, bytes: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("instances"),
        size: bytes as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    fs_entry: &str,
    format: wgpu::TextureFormat,
    buffers: &[Option<wgpu::VertexBufferLayout>],
    blend: Option<wgpu::BlendState>,
    label: &str,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState { module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fs_entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

