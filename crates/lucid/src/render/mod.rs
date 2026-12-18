//! GPU 描画 (wgpu)。Windows では DirectX 12 (なければ Vulkan) で動く。
//!
//! 1 フレームは次の HDR マルチパスで描く:
//! 0. Scene Layer (低解像度 HDR): 具体的な情景 (雨の都市・深海・星空…) を描く
//! 1. シーンパス (Rgba16Float HDR): 抽象背景 → 情景の合成 → 粒子 (加算) → ワイヤー + サイバー HUD (加算)
//! 2. 2 段階ピラミッドブルーム:
//!    - Level 1 (1/2 解像度): 高輝度抽出 → 水平/垂直ぼかし (タイトなネオン芯)
//!    - Level 2 (1/4 解像度): Level 1 からダウンサンプル → 広域水平/垂直ぼかし (シネマティックな大気ハロー)
//! 3. ポストプロセス合成 (sRGB): 色収差・グリッチ・2 段階ブルーム・スキャンライン・ACES トーンマップ
//! 4. 歌詞とテレメトリ HUD (glyphon): トーンマップ後にくっきり重ねる

mod city_pass;
pub mod offscreen;
pub mod text;

use crate::visual::{Globals, Particle, SceneUniform, VisualState};
use crate::wire::Seg;
use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable};
use std::sync::Arc;
use text::{TextFrame, TextLayer};
use winit::window::Window;

const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Scene Layer の既定の内部解像度 (画面の 2/3)。設定で 0.25..1.0 に変えられる
pub const DEFAULT_SCENE_SCALE: f32 = 0.67;

/// GPU で描画するサイバーパンク面取り UI 矩形 1 個 (インスタンスデータ)。
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct UiRect {
    /// ピクセル座標: x, y, w, h
    pub rect: [f32; 4],
    /// ピクセル単位クリップ範囲: left, top, right, bottom
    pub clip: [f32; 4],
    /// 塗りつぶし色 (sRGB RGBA)
    pub fill: [f32; 4],
    /// ネオン枠線色 (sRGB RGBA)
    pub border: [f32; 4],
    /// [面取り px, 枠線幅 px, 走査線強度 (<0 で四隅照準枠モード), 外側グロー px]
    pub params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BloomParams {
    dir_thresh: [f32; 4],
}

struct PostTargets {
    scene_view: wgpu::TextureView,
    /// Scene Layer の低解像度ターゲット
    scene_low_view: wgpu::TextureView,
    composite_bg: wgpu::BindGroup,
    bloom_a_view: wgpu::TextureView,
    bloom_b_view: wgpu::TextureView,
    bloom_qa_view: wgpu::TextureView,
    bloom_qb_view: wgpu::TextureView,
    bright_bg: wgpu::BindGroup,
    blur_h1_bg: wgpu::BindGroup,
    blur_v1_bg: wgpu::BindGroup,
    down_q_bg: wgpu::BindGroup,
    blur_qh_bg: wgpu::BindGroup,
    blur_qv_bg: wgpu::BindGroup,
    post_bg: wgpu::BindGroup,
}

/// サーフェスに依存しない描画パイプライン本体 (ウィンドウ描画とオフスクリーン検証の両方で共有)。
struct CoreRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    width: u32,
    height: u32,
    globals_buf: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    bg_pipeline: wgpu::RenderPipeline,
    ring_pipeline: wgpu::RenderPipeline,
    fg_pipeline: wgpu::RenderPipeline,
    scene_buf: wgpu::Buffer,
    scene_u_bg: wgpu::BindGroup,
    scene_pipeline: wgpu::RenderPipeline,
    composite_bgl: wgpu::BindGroupLayout,
    composite_pipeline: wgpu::RenderPipeline,
    /// Scene Layer の内部解像度 (画面に対する倍率)
    scene_scale: f32,
    particle_pipeline: wgpu::RenderPipeline,
    inst_buf: wgpu::Buffer,
    inst_cap: usize,
    wire_pipeline: wgpu::RenderPipeline,
    wire_buf: wgpu::Buffer,
    wire_cap: usize,
    ui_pipeline: wgpu::RenderPipeline,
    ui_buf: wgpu::Buffer,
    ui_cap: usize,
    sampler: wgpu::Sampler,
    bloom_bgl: wgpu::BindGroupLayout,
    post_bgl: wgpu::BindGroupLayout,
    bright_pipeline: wgpu::RenderPipeline,
    blur_pipeline: wgpu::RenderPipeline,
    post_pipeline: wgpu::RenderPipeline,
    bloom_buf_bright: wgpu::Buffer,
    bloom_buf_h1: wgpu::Buffer,
    bloom_buf_v1: wgpu::Buffer,
    bloom_buf_down_q: wgpu::Buffer,
    bloom_buf_qh: wgpu::Buffer,
    bloom_buf_qv: wgpu::Buffer,
    targets: PostTargets,
    pub text: TextLayer,
    /// 操作画面 (egui) の描画
    gui: egui_wgpu::Renderer,
    /// スキャン都市の 3D 線画
    city: city_pass::CityPass,
}

impl CoreRenderer {
    fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat, width: u32, height: u32) -> Self {
        let globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals_buf.as_entire_binding() }],
        });
        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lucid_scene"),
            bind_group_layouts: &[Some(&globals_bgl)],
            immediate_size: 0,
        });


        // ── Scene Layer: 情景シェーダー (group 0 = Globals, group 1 = SceneUniform) ──
        let scene_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene_uniform"),
            size: std::mem::size_of::<SceneUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let scene_u_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("scene_u"), entries: &[uniform_entry(0)] });
        let scene_u_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene_u"),
            layout: &scene_u_bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: scene_buf.as_entire_binding() }],
        });
        let scene_layer_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene_layer"),
            bind_group_layouts: &[Some(&globals_bgl), Some(&scene_u_bgl)],
            immediate_size: 0,
        });
        let scene_module = device.create_shader_module(wgpu::include_wgsl!("../shaders/scene.wgsl"));
        let scene_pipeline = pipeline(&device, &scene_layer_layout, &scene_module, "fs_main", HDR_FORMAT, &[], None, "scene_layer");
        // 抽象背景もリングの指定 (SceneUniform) を読む
        let bg_module = device.create_shader_module(wgpu::include_wgsl!("../shaders/background.wgsl"));
        let bg_pipeline = pipeline(&device, &scene_layer_layout, &bg_module, "fs_main", HDR_FORMAT, &[], None, "background");
        // 円形リング (型 1〜5): rgb は加算、a で背後を暗くする (日食の円盤)
        let ring_blend = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent::OVER,
        };
        let ring_module = device.create_shader_module(wgpu::include_wgsl!("../shaders/ring.wgsl"));
        let ring_pipeline = pipeline(&device, &scene_layer_layout, &ring_module, "fs_main", HDR_FORMAT, &[], Some(ring_blend), "ring");
        // 前景 (光の帯・前ボケ・万華鏡): 加算
        let fg_blend = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent::OVER,
        };
        let fg_module = device.create_shader_module(wgpu::include_wgsl!("../shaders/foreground.wgsl"));
        let fg_pipeline = pipeline(&device, &scene_layer_layout, &fg_module, "fs_main", HDR_FORMAT, &[], Some(fg_blend), "foreground");

        let composite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("composite_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                uniform_entry(2),
            ],
        });
        let composite_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("composite_layout"),
            bind_group_layouts: &[Some(&composite_bgl)],
            immediate_size: 0,
        });
        let composite_module = device.create_shader_module(wgpu::include_wgsl!("../shaders/composite.wgsl"));
        // 情景 + 抽象背景 × 残す量 (ブレンド定数)
        let composite_blend = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::Constant, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent::OVER,
        };
        let composite_pipeline = pipeline(&device, &composite_layout, &composite_module, "fs_main", HDR_FORMAT, &[], Some(composite_blend), "scene_composite");
        let scene_scale = DEFAULT_SCENE_SCALE;

        let p_module = device.create_shader_module(wgpu::include_wgsl!("../shaders/particles.wgsl"));
        let inst_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Particle>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4],
        };
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent::OVER,
        };
        let particle_pipeline = pipeline(&device, &scene_layout, &p_module, "fs_main", HDR_FORMAT, &[Some(inst_layout)], Some(additive), "particles");
        let inst_cap = 4096;
        let inst_buf = instance_buffer(&device, inst_cap * std::mem::size_of::<Particle>());

        let w_module = device.create_shader_module(wgpu::include_wgsl!("../shaders/wire.wgsl"));
        let seg_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Seg>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4],
        };
        let wire_pipeline = pipeline(&device, &scene_layout, &w_module, "fs_main", HDR_FORMAT, &[Some(seg_layout)], Some(additive), "wire");
        let wire_cap = 8192;
        let wire_buf = instance_buffer(&device, wire_cap * std::mem::size_of::<Seg>());

        let ui_module = device.create_shader_module(wgpu::include_wgsl!("../shaders/ui.wgsl"));
        let ui_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<UiRect>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x4,
                1 => Float32x4,
                2 => Float32x4,
                3 => Float32x4,
                4 => Float32x4
            ],
        };
        let ui_pipeline = pipeline(
            &device,
            &scene_layout,
            &ui_module,
            "fs_main",
            format,
            &[Some(ui_layout)],
            Some(wgpu::BlendState::ALPHA_BLENDING),
            "ui",
        );
        let ui_cap = 512;
        let ui_buf = instance_buffer(&device, ui_cap * std::mem::size_of::<UiRect>());

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear_clamp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let tex_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let bloom_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bloom_bgl"),
            entries: &[
                tex_entry(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post_bgl"),
            entries: &[
                tex_entry(0),
                tex_entry(1),
                tex_entry(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                // Atmosphere Layer の値 (SceneUniform)
                uniform_entry(4),
            ],
        });
        let bloom_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bloom_layout"),
            bind_group_layouts: &[Some(&bloom_bgl)],
            immediate_size: 0,
        });
        let post_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post_layout"),
            bind_group_layouts: &[Some(&globals_bgl), Some(&post_bgl)],
            immediate_size: 0,
        });

        let bloom_module = device.create_shader_module(wgpu::include_wgsl!("../shaders/bloom.wgsl"));
        let bright_pipeline = pipeline(&device, &bloom_layout, &bloom_module, "fs_bright", HDR_FORMAT, &[], None, "bloom_bright");
        let blur_pipeline = pipeline(&device, &bloom_layout, &bloom_module, "fs_blur", HDR_FORMAT, &[], None, "bloom_blur");

        let post_module = device.create_shader_module(wgpu::include_wgsl!("../shaders/post.wgsl"));
        let post_pipeline = pipeline(&device, &post_layout, &post_module, "fs_main", format, &[], None, "post");

        let mk_ubuf = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of::<BloomParams>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let bloom_buf_bright = mk_ubuf("bloom_bright");
        let bloom_buf_h1 = mk_ubuf("bloom_h1");
        let bloom_buf_v1 = mk_ubuf("bloom_v1");
        let bloom_buf_down_q = mk_ubuf("bloom_down_q");
        let bloom_buf_qh = mk_ubuf("bloom_qh");
        let bloom_buf_qv = mk_ubuf("bloom_qv");

        let targets = create_targets(
            &device,
            &queue,
            &sampler,
            &bloom_bgl,
            &post_bgl,
            &bloom_buf_bright,
            &bloom_buf_h1,
            &bloom_buf_v1,
            &bloom_buf_down_q,
            &bloom_buf_qh,
            &bloom_buf_qv,
            &scene_buf,
            &composite_bgl,
            scene_scale,
            width,
            height,
        );
        let text = TextLayer::new(&device, &queue, format);
        let gui = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        let city = city_pass::CityPass::new(&device, &queue, width, height);
        Self {
            device,
            queue,
            width,
            height,
            globals_buf,
            globals_bg,
            bg_pipeline,
            ring_pipeline,
            fg_pipeline,
            scene_buf,
            scene_u_bg,
            scene_pipeline,
            composite_bgl,
            composite_pipeline,
            scene_scale,
            particle_pipeline,
            inst_buf,
            inst_cap,
            wire_pipeline,
            wire_buf,
            wire_cap,
            ui_pipeline,
            ui_buf,
            ui_cap,
            sampler,
            bloom_bgl,
            post_bgl,
            bright_pipeline,
            blur_pipeline,
            post_pipeline,
            bloom_buf_bright,
            bloom_buf_h1,
            bloom_buf_v1,
            bloom_buf_down_q,
            bloom_buf_qh,
            bloom_buf_qv,
            targets,
            text,
            gui,
            city,
        }
    }

    /// 映像と自前 UI の上に egui の操作画面を重ねる。
    /// egui のテクスチャ (フォントアトラス等) を GPU に反映する。
    /// 描画を飛ばすフレームでも必ず呼ぶ (差分は一度しか送られないため)。
    fn upload_gui_textures(&mut self, gui: &GuiFrame) {
        for (id, delta) in &gui.textures.set {
            for d in delta {
                self.gui.update_texture(&self.device, &self.queue, *id, d);
            }
        }
    }

    /// テクスチャは `upload_gui_textures` で反映済みであること。
    fn encode_gui(&mut self, enc: &mut wgpu::CommandEncoder, target_view: &wgpu::TextureView, gui: &GuiFrame) {
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [self.width, self.height], pixels_per_point: gui.pixels_per_point };
        let extra = self.gui.update_buffers(&self.device, &self.queue, enc, &gui.primitives, &screen);
        if !extra.is_empty() {
            self.queue.submit(extra);
        }
        let mut pass = enc
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            })
            .forget_lifetime();
        self.gui.render(&mut pass, &gui.primitives, &screen);
    }

    fn free_gui_textures(&mut self, gui: &GuiFrame) {
        for id in &gui.textures.free {
            self.gui.free_texture(id);
        }
    }

    /// Scene Layer の内部解像度を変える (0.25..1.0)。
    fn set_scene_scale(&mut self, scale: f32) {
        let scale = if scale.is_finite() { scale.clamp(0.25, 1.0) } else { DEFAULT_SCENE_SCALE };
        if (scale - self.scene_scale).abs() > 1e-3 {
            self.scene_scale = scale;
            self.resize(self.width, self.height);
        }
    }

    fn resize(&mut self, w: u32, h: u32) {
        self.width = w.max(1);
        self.height = h.max(1);
        self.targets = create_targets(
            &self.device,
            &self.queue,
            &self.sampler,
            &self.bloom_bgl,
            &self.post_bgl,
            &self.bloom_buf_bright,
            &self.bloom_buf_h1,
            &self.bloom_buf_v1,
            &self.bloom_buf_down_q,
            &self.bloom_buf_qh,
            &self.bloom_buf_qv,
            &self.scene_buf,
            &self.composite_bgl,
            self.scene_scale,
            self.width,
            self.height,
        );
        self.city.resize(&self.device, self.width, self.height);
    }

    /// スキャン都市に投影するアルバムアート (RGBA, 幅, 高さ)。
    fn set_city_art(&mut self, art: Option<(&[u8], u32, u32)>) {
        self.city.set_art(&self.device, &self.queue, art);
    }

    fn encode_frame(&mut self, enc: &mut wgpu::CommandEncoder, target_view: &wgpu::TextureView, vs: &VisualState, wire: &[Seg], ui: &[UiRect], frame_text: &TextFrame) {
        self.queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&vs.globals));
        let scene_on = vs.scene_active();
        if vs.particles.len() > self.inst_cap {
            self.inst_cap = vs.particles.len().next_power_of_two();
            self.inst_buf = instance_buffer(&self.device, self.inst_cap * std::mem::size_of::<Particle>());
        }
        if wire.len() > self.wire_cap {
            self.wire_cap = wire.len().next_power_of_two();
            self.wire_buf = instance_buffer(&self.device, self.wire_cap * std::mem::size_of::<Seg>());
        }
        if ui.len() > self.ui_cap {
            self.ui_cap = ui.len().next_power_of_two();
            self.ui_buf = instance_buffer(&self.device, self.ui_cap * std::mem::size_of::<UiRect>());
        }
        if !wire.is_empty() {
            self.queue.write_buffer(&self.wire_buf, 0, bytemuck::cast_slice(wire));
        }
        if !vs.particles.is_empty() {
            self.queue.write_buffer(&self.inst_buf, 0, bytemuck::cast_slice(&vs.particles));
        }
        if !ui.is_empty() {
            self.queue.write_buffer(&self.ui_buf, 0, bytemuck::cast_slice(ui));
        }
        self.text.prepare(&self.device, &self.queue, self.width, self.height, frame_text);

        // 0. Scene Layer (低解像度)
        if scene_on {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene_layer"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.scene_low_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.scene_pipeline);
            pass.set_bind_group(0, &self.globals_bg, &[]);
            pass.set_bind_group(1, &self.scene_u_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        // 1. HDR シーンパス (抽象背景 + 情景 + 粒子 + ワイヤー)
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hdr_scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.scene_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.globals_bg, &[]);
            pass.set_bind_group(1, &self.scene_u_bg, &[]);
            pass.set_pipeline(&self.bg_pipeline);
            pass.draw(0..3, 0..1);
            if scene_on {
                // 情景 + 抽象背景 × 残す量
                let keep = vs.scene_keep() as f64;
                pass.set_blend_constant(wgpu::Color { r: keep, g: keep, b: keep, a: 1.0 });
                pass.set_pipeline(&self.composite_pipeline);
                pass.set_bind_group(0, &self.targets.composite_bg, &[]);
                pass.draw(0..3, 0..1);
            }
        }

        // 1b. スキャン都市 (3D 線画。深度を使うので別パス)
        if let (Some(cf), Some(geo)) = (&vs.city, &vs.city_geo) {
            // 壁の歌詞: 行かカットが変わったら、字の形を点にして壁に並べ直す
            // 同じ行でも刻み直した (シークなど) ときは並べ直す
            let want = vs.city_lyric.as_ref().map(|l| l.key ^ l.shown_at.to_bits().rotate_left(17));
            if want != self.city.lyric_key() {
                let pts = vs.city_lyric.as_ref().map(|l| (l.key ^ l.shown_at.to_bits().rotate_left(17), if l.wall.project { relay_points(&mut self.text, &l.relay, geo) } else { lyric_points(&mut self.text, &l.text, &l.wall, geo) }));
                self.city.set_lyric(&self.device, &self.queue, pts.as_ref().map(|(k, p)| (*k, p.as_slice())));
            }
            self.city.encode(&self.device, &self.queue, enc, &self.targets.scene_view, geo, &cf.uniform);
        }
        // 情景の uniform は歌詞の点を載せたあとに書く (歌詞が映る範囲をポストプロセスに渡す)
        let mut su = vs.scene;
        su.calm = vs.city.as_ref().map_or([0.0; 4], |cf| self.city.lyric_rect(&cf.uniform));
        self.queue.write_buffer(&self.scene_buf, 0, bytemuck::bytes_of(&su));

        // 1c. リング・粒子・ワイヤー・前景
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hdr_overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.scene_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.globals_bg, &[]);
            pass.set_bind_group(1, &self.scene_u_bg, &[]);
            if vs.ring_active() {
                pass.set_bind_group(1, &self.scene_u_bg, &[]);
                pass.set_pipeline(&self.ring_pipeline);
                pass.draw(0..3, 0..1);
            }
            // スキャン都市が主役のときは汎用の粒子を出さない (街の点群と混ざって散らかるため)
            if !vs.particles.is_empty() && vs.city_weight() < 0.5 {
                pass.set_pipeline(&self.particle_pipeline);
                pass.set_vertex_buffer(0, self.inst_buf.slice(..));
                pass.draw(0..6, 0..vs.particles.len() as u32);
            }
            if !wire.is_empty() {
                pass.set_pipeline(&self.wire_pipeline);
                pass.set_vertex_buffer(0, self.wire_buf.slice(..));
                pass.draw(0..6, 0..wire.len() as u32);
            }
            if vs.fg_shader_active() {
                pass.set_bind_group(1, &self.scene_u_bg, &[]);
                pass.set_pipeline(&self.fg_pipeline);
                pass.draw(0..3, 0..1);
            }
        }

        // 2. 2 段階ピラミッド HDR ブルーム (1/2 解像度タイト + 1/4 解像度広域ハロー)
        run_fs_pass(enc, "bloom_bright", &self.targets.bloom_a_view, &self.bright_pipeline, &self.targets.bright_bg);
        run_fs_pass(enc, "bloom_h1", &self.targets.bloom_b_view, &self.blur_pipeline, &self.targets.blur_h1_bg);
        run_fs_pass(enc, "bloom_v1", &self.targets.bloom_a_view, &self.blur_pipeline, &self.targets.blur_v1_bg);
        run_fs_pass(enc, "bloom_down_q", &self.targets.bloom_qa_view, &self.bright_pipeline, &self.targets.down_q_bg);
        run_fs_pass(enc, "bloom_qh", &self.targets.bloom_qb_view, &self.blur_pipeline, &self.targets.blur_qh_bg);
        run_fs_pass(enc, "bloom_qv", &self.targets.bloom_qa_view, &self.blur_pipeline, &self.targets.blur_qv_bg);

        // 3. ポストプロセス合成 + 4. サイバーパンク UI パネル + 5. テキスト (歌詞・HUD・UI ラベル)
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("post_ui_text"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.post_pipeline);
            pass.set_bind_group(0, &self.globals_bg, &[]);
            pass.set_bind_group(1, &self.targets.post_bg, &[]);
            pass.draw(0..3, 0..1);
            if !ui.is_empty() {
                pass.set_pipeline(&self.ui_pipeline);
                pass.set_bind_group(0, &self.globals_bg, &[]);
                pass.set_vertex_buffer(0, self.ui_buf.slice(..));
                pass.draw(0..6, 0..ui.len() as u32);
            }
            self.text.render(&mut pass);
        }
    }
}

/// 1 フレーム分の egui の描画内容。
pub struct GuiFrame {
    pub primitives: Vec<egui::ClippedPrimitive>,
    pub textures: egui::TexturesDelta,
    pub pixels_per_point: f32,
}

impl Drop for GuiFrame {
    fn drop(&mut self) {
        // 描画時に適用済み (または描画を飛ばしたフレーム) の差分。egui の debug_assert を避けて破棄する。
        self.textures.clear();
    }
}

pub struct Renderer {
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    core: CoreRenderer,
    /// 使っている GPU の名前と、選べる GPU の名前
    pub adapter_name: String,
    pub adapter_names: Vec<String>,
    /// GPU デバイスを失った (ドライバーのリセットなど)。作り直しが要る
    lost: Arc<std::sync::atomic::AtomicBool>,
    // wgpu のサーフェスより後に破棄されるよう、ウィンドウは最後に置く
    window: Arc<Window>,
}

impl Renderer {
    /// `gpu` は GPU の名前 (空なら高性能な GPU を自動で選ぶ)。`vsync` は垂直同期。
    pub async fn new(window: Arc<Window>, display: winit::event_loop::OwnedDisplayHandle, gpu: &str, vsync: bool) -> Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display)));
        let surface = instance.create_surface(window.clone()).context("描画面を作れません")?;
        let adapters = instance.enumerate_adapters(wgpu::Backends::all()).await;
        let usable: Vec<&wgpu::Adapter> = adapters.iter().filter(|a| a.is_surface_supported(&surface)).collect();
        let mut adapter_names: Vec<String> = usable.iter().map(|a| a.get_info().name).collect();
        // 同じ GPU が DX12 と Vulkan で 2 回出るので、名前で重複を除く (順番は保つ)
        let mut seen = std::collections::HashSet::new();
        adapter_names.retain(|n| seen.insert(n.clone()));
        let chosen = (!gpu.is_empty()).then(|| usable.iter().find(|a| a.get_info().name == gpu)).flatten().map(|a| (*a).clone());
        let adapter = match chosen {
            Some(a) => a,
            None => instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: Some(&surface),
                    ..Default::default()
                })
                .await
                .context("GPU が見つかりません")?,
        };
        let adapter_name = adapter.get_info().name;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor { label: Some("lucid"), ..Default::default() })
            .await
            .context("GPU を初期化できません")?;
        let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = lost.clone();
        device.set_device_lost_callback(move |reason, msg| {
            // Destroyed は自分で破棄したとき (作り直し・終了) なので無視する
            if reason != wgpu::DeviceLostReason::Destroyed {
                eprintln!("GPU デバイスを失いました: {msg}");
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        });

        let caps = surface.get_capabilities(&adapter);
        let format = caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0]);
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: if vsync { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync },
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);
        let core = CoreRenderer::new(device, queue, format, config.width, config.height);
        Ok(Self { instance, surface, config, core, adapter_name, adapter_names, lost, window })
    }

    /// GPU デバイスを失ったか (要件定義書 12.2: 描画を作り直して復帰する)。
    pub fn is_lost(&self) -> bool {
        self.lost.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.core.device, &self.config);
        self.core.resize(w, h);
    }

    /// Scene Layer の内部解像度 (Settings の Scene Resolution Scale)。
    pub fn set_scene_scale(&mut self, scale: f32) {
        self.core.set_scene_scale(scale);
    }

    /// スキャン都市に投影するアルバムアート (RGBA, 幅, 高さ)。None で消す
    pub fn set_city_art(&mut self, art: Option<(&[u8], u32, u32)>) {
        self.core.set_city_art(art);
    }

    /// 垂直同期を切り替える。
    pub fn set_vsync(&mut self, on: bool) {
        self.config.present_mode = if on { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync };
        self.surface.configure(&self.core.device, &self.config);
    }

    pub fn size(&self) -> (f32, f32) {
        (self.config.width as f32, self.config.height as f32)
    }

    /// 動画の書き出しで、画面と同じ GPU デバイスを使う。
    pub fn gpu(&self) -> (wgpu::Device, wgpu::Queue) {
        (self.core.device.clone(), self.core.queue.clone())
    }

    /// egui に渡す日本語 UI フォント (標準と太字)。
    pub fn ui_fonts(&self) -> (Option<text::FontBytes>, Option<text::FontBytes>) {
        self.core.text.ui_fonts()
    }

    pub fn render(&mut self, vs: &VisualState, wire: &[Seg], ui: &[UiRect], frame_text: &TextFrame, gui: Option<&GuiFrame>) {
        if let Some(g) = gui {
            self.core.upload_gui_textures(g);
        }
        // Resized が届く前にウィンドウの大きさが変わっていたら (最大化の直後など) 先に合わせる。
        // egui はウィンドウの今の大きさで切り抜き範囲を作るので、描画面が古い大きさのままだと食い違う
        let ws = self.window.inner_size();
        if (ws.width, ws.height) != (self.config.width, self.config.height) {
            self.resize(ws.width, ws.height);
        }
        let acquired = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => Some(f),
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => None,
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => {
                // 受け取った画像を手放してから作り直す。持ったまま configure すると wgpu が止まる
                // (最大化で落ちていた原因)
                drop(f);
                self.surface.configure(&self.core.device, &self.config);
                None
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.core.device, &self.config);
                None
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                if let Ok(s) = self.instance.create_surface(self.window.clone()) {
                    self.surface = s;
                    self.surface.configure(&self.core.device, &self.config);
                }
                None
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                eprintln!("描画面の検証エラー");
                None
            }
        };
        let Some(frame) = acquired else {
            if let Some(g) = gui {
                self.core.free_gui_textures(g);
            }
            return;
        };

        let swap_view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self.core.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        self.core.encode_frame(&mut enc, &swap_view, vs, wire, ui, frame_text);
        if let Some(g) = gui {
            self.core.encode_gui(&mut enc, &swap_view, g);
        }
        self.core.queue.submit(Some(enc.finish()));
        if let Some(g) = gui {
            self.core.free_gui_textures(g);
        }
        self.window.pre_present_notify();
        self.core.queue.present(frame);
        self.core.text.trim();
    }
}

fn run_fs_pass(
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
fn create_targets(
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

fn instance_buffer(device: &wgpu::Device, bytes: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("instances"),
        size: bytes as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

#[allow(clippy::too_many_arguments)]
fn pipeline(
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

/// 歌詞の行を、壁の面に並ぶ光の点にする (左から現れるよう、横の位置 0..1 を持たせる)。
fn lyric_points(text_layer: &mut TextLayer, text: &str, wall: &crate::city::LyricWall, geo: &crate::city::CityGeometry) -> Vec<crate::city::CityPoint> {
    let step = 3;
    let (dots, tw, th) = if wall.vertical {
        // 縦書き: 1 字ずつ点にして、上から下へ積む
        let px = 64.0f32;
        let adv = px * 1.08;
        let mut all = Vec::new();
        let mut n = 0usize;
        for ch in text.chars().filter(|c| !c.is_whitespace()) {
            let (d, cw, _) = text_layer.rasterize_dots(&ch.to_string(), px, step);
            let dx = (px - cw).max(0.0) * 0.5;
            let d = vertical_form(ch, &d, dx, px);
            // 字の上端が 0 付近から始まるよう、行の上の余白 (px * 0.25 ほど) を詰める
            all.extend(d.iter().map(|q| [q[0], q[1] - px * 0.12 + adv * n as f32]));
            n += 1;
        }
        (all, px, adv * n.max(1) as f32)
    } else {
        text_layer.rasterize_dots(text, 64.0, step)
    };
    // 壁に収まる大きさ (横幅いっぱいか高さいっぱいの小さいほう)
    let s = (wall.width / tw.max(1.0)).min(wall.height / th.max(1.0));
    let (ox, oy) = ((wall.width - tw * s) * 0.5, (wall.height - th * s) * 0.5);
    let mut seed = 0x9E37_79B9u32;
    dots.iter()
        .map(|d| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let rnd = (seed >> 8) as f32 / (1u32 << 24) as f32;
            let x = ox + d[0] * s;
            let y = oy + (th - d[1]) * s;
            let mut p = [
                wall.origin[0] + wall.right[0] * x + wall.up[0] * y,
                wall.origin[1] + wall.right[1] * x + wall.up[1] * y,
                wall.origin[2] + wall.right[2] * x + wall.up[2] * y,
            ];
            // 投影: 真下の屋上か地面に置く
            if wall.drape {
                p[1] = geo.roof_at(p[0], p[2]) + 0.12;
            }
            // v.x = 読む順の位置 (0..1。横書きは左から、縦書きは上から)。この順に字が現れる
            let read = if wall.vertical { d[1] / th.max(1.0) } else { d[0] / tw.max(1.0) };
            crate::city::CityPoint { p: [p[0], p[1], p[2], 5.0], v: [read.clamp(0.0, 1.0), s, rnd, crate::city::LAYER_BUILDING] }
        })
        .collect()
}

/// 縦書きの字形 (字の点を、横書きの位置 `dx` から縦書きの 1 マスに置き直す)。
/// 長音・波線・ダッシュ・三点リーダー・括弧類は 90 度回してマスの真ん中に、句読点は右上に、
/// 小書きのかな (ぁぃぅぇぉっゃゅょゎ など) は少し右上に寄せる (縦書きの組版の決まり)
fn vertical_form(ch: char, dots: &[[f32; 2]], dx: f32, px: f32) -> Vec<[f32; 2]> {
    const ROTATE: &str = "ー－-‐―—–〜～~…‥＝=（）()［］[]｛｝{}「」『』【】〈〉《》〔〕＜＞<>→←";
    const CORNER: &str = "、。，．,.";
    const SMALL: &str = "ぁぃぅぇぉっゃゅょゎゕゖァィゥェォッャュョヮヵヶㇰㇱㇲㇳㇴㇵㇶㇷㇸㇹㇺㇻㇼㇽㇾㇿ";
    // 1 マス (横 px、縦は行の高さ 1.25px) の真ん中
    let (cx, cy) = (px * 0.5, px * 0.625);
    if ROTATE.contains(ch) && !dots.is_empty() {
        let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for q in dots {
            x0 = x0.min(q[0]);
            x1 = x1.max(q[0]);
            y0 = y0.min(q[1]);
            y1 = y1.max(q[1]);
        }
        let (gx, gy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        // 時計回りに 90 度 (横の線が縦に、「 が ﹁ に)
        return dots.iter().map(|q| [cx - (q[1] - gy), cy + (q[0] - gx)]).collect();
    }
    let (ox, oy) = if CORNER.contains(ch) {
        (px * 0.55, -px * 0.55)
    } else if SMALL.contains(ch) {
        (px * 0.1, -px * 0.1)
    } else {
        (0.0, 0.0)
    };
    dots.iter().map(|q| [q[0] + dx + ox, q[1] + oy]).collect()
}

/// 刻み継ぐ語が読む順に現れきるまでの秒
const RELAY_SWEEP: f32 = 0.35;

/// 平面 (面の上の点, 法線)
type Plane = ([f32; 3], [f32; 3]);

/// 刻み継ぐ歌詞: 語ごとに、そのカメラの前の仮の面に並べた字の点を、カメラから見て語の真ん中が当たる壁・屋上・路面の
/// 平面 (斜めすぎるか隠れるときは壁の手前のカメラに向けた平面) へ刻む。
/// 点は v = [現れる時刻, 点の間隔, 乱数, 消える時刻] (時刻は行の頭からの秒)
fn relay_points(text_layer: &mut TextLayer, words: &[crate::visual::RelayWord], geo: &crate::city::CityGeometry) -> Vec<crate::city::CityPoint> {
    let mut out: Vec<crate::city::CityPoint> = Vec::new();
    // 直前に刻んだ語 (同じ字・同じ遠くの平面なら刻み直さず、前の刻みを長く残す)
    let mut last: Option<(String, Plane, std::ops::Range<usize>)> = None;
    for w in words {
        let plane = geo.relay_plane(&w.cam, &w.panel);
        if let Some((text, (o, n), range)) = &last {
            let far = crate::city::dist3(o, &w.cam.eye) > 25.0;
            let same = *text == w.text && n.iter().zip(plane.1.iter()).all(|(a, b)| (a - b).abs() < 1e-3) && crate::city::plane_gap(*o, *n, plane.0) < 0.5;
            if far && same {
                for p in &mut out[range.clone()] {
                    p.v[3] = w.t1;
                }
                continue;
            }
        }
        let start = out.len();
        // 1 語は 1 枚の平面に刻む (壁や段差にまたがって字が割れない)
        let pts: Vec<_> = lyric_points(text_layer, &w.text, &w.panel, geo)
            .into_iter()
            .filter_map(|b| crate::city::CityGeometry::project_on_plane(&w.cam, plane, [b.p[0], b.p[1], b.p[2]]).map(|(q, k)| (q, k, b)))
            .collect();
        // 縦書きは地面から浮かせる: 字の下端を、地面から 3 m か字の高さの 2 割の高いほうまで持ち上げる
        // (谷間の低空や奥の地面に字の下が埋もれない)。立った面の上でまっすぐ上へずらすので、面からは外れない
        let lift = if w.panel.vertical && plane.1[1].abs() < 0.5 && !pts.is_empty() {
            let ymin = pts.iter().map(|p| p.0[1]).fold(f32::MAX, f32::min);
            let ymax = pts.iter().map(|p| p.0[1]).fold(f32::MIN, f32::max);
            (3.0f32.max((ymax - ymin) * 0.2) - ymin).max(0.0)
        } else {
            0.0
        };
        for (mut q, k, b) in pts {
            q[1] += lift;
            if q[1] >= 0.05 {
                // 語の最初の刻みは読む順に流れるように現れる (横書きも縦書きも同じ出方)。刻み直しは重ねて入れ替える
                let t0 = if w.sweep { w.t0 + b.v[0] * RELAY_SWEEP } else { w.t0 };
                // 刻み直しは白く焼き付かせない (v.z に 2 を足して知らせる。光ると入れ替わりがちらつく)
                let rnd = if w.sweep { b.v[2] } else { b.v[2] + 2.0 };
                out.push(crate::city::CityPoint { p: [q[0], q[1], q[2], b.p[3]], v: [t0, b.v[1] * k, rnd, w.t1] });
            }
        }
        last = Some((w.text.clone(), plane, start..out.len()));
    }
    out
}

#[cfg(test)]
mod vertical_tests {
    use super::vertical_form;

    /// 縦書きの長音「ー」は縦の棒になる。ふつうの字は向きを変えない
    #[test]
    fn long_vowel_mark_turns_vertical() {
        let bar: Vec<[f32; 2]> = (0..20).map(|i| [10.0 + i as f32 * 2.0, 40.0]).collect();
        let v = vertical_form('ー', &bar, 0.0, 64.0);
        let (w, h) = extent(&v);
        assert!(h > 30.0 && w < 1.0, "ー が縦になっていない: 幅 {w} 高さ {h}");
        let same = vertical_form('あ', &bar, 0.0, 64.0);
        assert_eq!(extent(&same), extent(&bar));
    }

    fn extent(d: &[[f32; 2]]) -> (f32, f32) {
        let xs = d.iter().map(|q| q[0]);
        let ys = d.iter().map(|q| q[1]);
        (xs.clone().fold(f32::MIN, f32::max) - xs.fold(f32::MAX, f32::min), ys.clone().fold(f32::MIN, f32::max) - ys.fold(f32::MAX, f32::min))
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    use crate::visual::{FxLevel, Theme, VisualMode};
    use crate::wire::{Frame, WireLayer};
    use lucid_core::decode::{DecodedAudio, TrackMeta};
    use lucid_core::lyrics::{self, LyricsSource, lrc};
    use lucid_core::{analysis, director};

    /// ヘッドレス Vulkan (lavapipe 等) で実描画パイプラインを動かし、
    /// 各モード・テーマ・新ワイヤー形状の 1280x720 プレビュー画像を書き出す。
    /// `LUCID_PREVIEW_DIR=/path cargo test -p lucid render_cyberpunk_previews -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn render_cyberpunk_previews() {
        let out_dir = std::env::var("LUCID_PREVIEW_DIR").unwrap_or_else(|_| "/tmp/lucid_previews".into());
        std::fs::create_dir_all(&out_dir).unwrap();
        let (w, h) = (1280u32, 720u32);
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .expect("Vulkan / GPU アダプタが見つかりません");
        eprintln!("Preview GPU adapter: {:?}", adapter.get_info());
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
        let mut core = CoreRenderer::new(device, queue, format, w, h);

        let out_tex = core.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("preview_out"),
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

        // デモ曲 + アニソン/サイバーパンク風歌詞を解析して本物の VisualScore を作る
        let sr = 44100u32;
        let dur_s = 28.0f32;
        let beat = 60.0 / 156.0;
        let mut samples = Vec::with_capacity((sr as f32 * dur_s) as usize);
        for i in 0..(sr as f32 * dur_s) as usize {
            let t = i as f32 / sr as f32;
            let bar = (t / (beat * 4.0)) as usize % 4;
            let freqs: [f32; 4] = match bar {
                0 => [174.61, 220.0, 261.63, 329.63],
                1 => [196.0, 246.94, 293.66, 349.23],
                2 => [164.81, 196.0, 246.94, 293.66],
                _ => [220.0, 261.63, 329.63, 440.0],
            };
            let env = if t > 12.0 { 0.9 } else { 0.4 };
            let bt = t % beat;
            let kick = 0.8 * (-bt * 32.0).exp() * (std::f32::consts::TAU * (55.0 + 60.0 * (-bt * 40.0).exp()) * bt).sin();
            let chord: f32 = freqs.iter().map(|&f| (std::f32::consts::TAU * f * t).sin()).sum::<f32>() * 0.12;
            samples.push((chord + kick) * env);
        }
        let audio = DecodedAudio {
            sample_rate: sr,
            channels: 1,
            samples,
            meta: TrackMeta { title: Some("NEON OVERDRIVE".into()), artist: Some("LUCID SYNTH".into()), album: None, track: None, disc: None },
        };
        let features = analysis::analyze(&audio, |_| {});
        let lrc_text = "[00:01.00]電脳ノイズが響くネオン街\n[00:07.00]運命の歯車が回り出す世界\n[00:13.00]刃で闇を切り裂け 閃光よ 超えてゆけ！\n[00:19.00]硝子の鏡に映る君と僕\n[00:25.00]";
        let lyr = lyrics::analyze(LyricsSource::Synced { lines: lrc::parse(lrc_text).unwrap(), origin: "demo.lrc".into() }, audio.duration());
        let score = director::direct(&audio.meta, features, Some(lyr));

        let shots: [(&str, VisualMode, Theme, FxLevel, f64); 5] = [
            ("01_cyberwire_cyber", VisualMode::CyberWire, Theme::Cyberpunk, FxLevel::Normal, 3.8),
            ("02_cyberwire_blade_tokyo", VisualMode::CyberWire, Theme::NeonTokyo, FxLevel::Overdrive, 15.6),
            ("03_cybergrid_clockwork", VisualMode::CyberGrid, Theme::Cyberpunk, FxLevel::Normal, 9.8),
            ("04_cyberwire_prism_matrix", VisualMode::CyberWire, Theme::Matrix, FxLevel::Normal, 21.8),
            ("05_aurora_original", VisualMode::Aurora, Theme::Original, FxLevel::Normal, 16.0),
        ];

        for (name, mode, theme, fx, target_t) in shots {
            let mut vs = VisualState::new();
            vs.set_mode(mode);
            vs.set_theme(theme);
            vs.set_fx_level(fx);
            vs.reset_for(&score);
            let mut wire = WireLayer::new();
            let mut spec = [0.0f32; 64];
            for step in 0..75 {
                let t = (target_t - 1.2 + step as f64 * (1.2 / 74.0)).max(0.0);
                for (k, s) in spec.iter_mut().enumerate() {
                    let u = k as f32 / 64.0;
                    *s = (0.18 + 0.65 * (1.0 - u * 0.65) * (0.5 + 0.5 * (t as f32 * 5.0 + k as f32 * 0.45).sin())).clamp(0.0, 1.0);
                }
                vs.update(Some(&score), t, 1.0 / 60.0, (w as f32, h as f32), true, &spec);
            }
            let g = &vs.globals;
            let frame = Frame {
                song_t: target_t,
                vt: g.res_time[2],
                g,
                aspect: w as f32 / h as f32,
                spectrum: &spec,
                wire_alpha: vs.wire_mode,
                show_hud_frame: true,
                motion_scale: 1.0,
                view_offset: [0.0, 0.0],
                view_scale: 1.0,
            };
            wire.update(Some(&score), &frame);
            let (lyric, next) = text::lyric_at(&score, target_t, true);
            let banners = lyric
                .as_ref()
                .map(|l| {
                    text::lyric_cutin_rects(
                        l,
                        w as f32,
                        h as f32,
                        [g.col_main[0], g.col_main[1], g.col_main[2]],
                        [g.col_accent[0], g.col_accent[1], g.col_accent[2]],
                        g.beat[1],
                        g.beat[0],
                        g.res_time[2],
                    )
                })
                .unwrap_or_default();
            let tf = TextFrame {
                lyric,
                next_line: next,
                hud: Some(format!("[LUCID // {} // {} // FX:{}]\nNEON OVERDRIVE — LUCID SYNTH\n▶ 0:{:02} / 0:28  156 BPM (4/4)  王道進行", mode.label(), theme.label(), fx.label(), target_t as u32)),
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
            core.encode_frame(&mut enc, &out_view, &vs, &wire.segs, &banners, &tf);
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
            slice.map_async(wgpu::MapMode::Read, move |r| { let _ = tx.send(r); });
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
            eprintln!("Wrote {path}");
        }
    }

    /// 操作画面 (Home / Library / Settings, egui) と Visual Stage (カットイン歌詞) の実レンダリング検証。
    /// `LUCID_PREVIEW_DIR=/path cargo test -p lucid render_ui_previews -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn render_ui_previews() {
        use crate::config::{MotionLevel, RepeatMode, UiTheme};
        use crate::gui::{Gui, GuiInput, NowPlaying};
        use crate::library::{AnalysisState, LibraryTrack, LyricsKind};
        use crate::library_db::Folder;
        use crate::ui::{UiState, ViewMode};
        use lucid_core::score::{LyricCue, LyricMotion, LyricStyle};
        use std::path::PathBuf;

        let out_dir = std::env::var("LUCID_PREVIEW_DIR").unwrap_or_else(|_| "/tmp/lucid_previews".into());
        std::fs::create_dir_all(&out_dir).unwrap();
        let (w, h) = (1280u32, 760u32);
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
            label: Some("ui_out"),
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

        let sr = 44100u32;
        let dur_s = 28.0f32;
        let beat = 60.0 / 156.0;
        let mut samples = Vec::with_capacity((sr as f32 * dur_s) as usize);
        for i in 0..(sr as f32 * dur_s) as usize {
            let t = i as f32 / sr as f32;
            let bar = (t / (beat * 4.0)) as usize % 4;
            let freqs: [f32; 4] = match bar {
                0 => [174.61, 220.0, 261.63, 329.63],
                1 => [196.0, 246.94, 293.66, 349.23],
                2 => [164.81, 196.0, 246.94, 293.66],
                _ => [220.0, 261.63, 329.63, 440.0],
            };
            let env = if t > 12.0 { 0.9 } else { 0.42 };
            let bt = t % beat;
            let kick = 0.8 * (-bt * 32.0).exp() * (std::f32::consts::TAU * (55.0 + 60.0 * (-bt * 40.0).exp()) * bt).sin();
            let chord: f32 = freqs.iter().map(|&f| (std::f32::consts::TAU * f * t).sin()).sum::<f32>() * 0.12;
            samples.push((chord + kick) * env);
        }
        let audio = DecodedAudio {
            sample_rate: sr,
            channels: 1,
            samples,
            meta: TrackMeta { title: Some("NEON OVERDRIVE".into()), artist: Some("CYBER UNIT 09".into()), album: None, track: None, disc: None },
        };
        let features = analysis::analyze(&audio, |_| {});
        let lrc_text = "[00:01.00]電脳ノイズが響くネオン街\n[00:07.00]運命の歯車が回り出す世界\n[00:13.00]刃で闇を切り裂け 閃光よ 超えてゆけ！\n[00:19.00]硝子の鏡に映る君と僕\n[00:25.00]";
        let lyr = lyrics::analyze(LyricsSource::Synced { lines: lrc::parse(lrc_text).unwrap(), origin: "demo.lrc".into() }, audio.duration());
        let mut score = director::direct(&audio.meta, features, Some(lyr));
        // カットイン 3 種 (CutInLeft / CenterImpact / CutInRight) の見た目を確実に検証できるように明示セット
        score.direction.lyric_cues = vec![
            LyricCue { line: 0, style: LyricStyle::CutInLeft, motion: LyricMotion::Slash, lane_y: 0.22, emphasis: 0.85 },
            LyricCue { line: 1, style: LyricStyle::CutInRight, motion: LyricMotion::Bounce, lane_y: 0.72, emphasis: 0.85 },
            LyricCue { line: 2, style: LyricStyle::CenterImpact, motion: LyricMotion::Slash, lane_y: 0.44, emphasis: 1.0 },
            LyricCue { line: 3, style: LyricStyle::SideLeft, motion: LyricMotion::Bloom, lane_y: 0.70, emphasis: 0.65 },
        ];

        let track = |p: &str, title: &str, artist: &str, album: &str, dur: f64, lyrics: LyricsKind, st: AnalysisState| LibraryTrack {
            track_no: None,
            path: PathBuf::from(p),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            duration: Some(dur),
            format: p.rsplit('.').next().unwrap().to_uppercase(),
            lyrics,
            lyric_lines: 40,
            subdir: String::new(),
            analysis: st,
            added_at: 0,
            last_played: None,
            play_count: 0,
            mtime: 0,
            size: 0,
        };
        let tracks = vec![
            track("/Music/neon_overdrive.flac", "NEON OVERDRIVE", "CYBER UNIT 09", "Signal", 228.0, LyricsKind::Lrc, AnalysisState::Completed),
            track("/Music/crimson_blade.mp3", "紅蓮の刃 -Crimson Slash-", "KAIRO feat. MIRA", "Crimson", 254.0, LyricsKind::Lrc, AnalysisState::Completed),
            track("/Music/clockwork_world.flac", "運命の歯車と終わらない夜", "ASTRAL ECHO", "Crimson", 241.0, LyricsKind::Lrc, AnalysisState::NotAnalyzed),
            track("/Music/glass_mirror.wav", "硝子の鏡に映る君と僕", "PHANTOM SYNTH", "Mirror", 267.0, LyricsKind::Txt, AnalysisState::Analyzing),
            track("/Music/rain_city.m4a", "雨の街で君を待っている", "Lumen", "Night Walk", 213.0, LyricsKind::None, AnalysisState::LyricsMissing),
            track("/Music/deep_blue.ogg", "Deep Blue", "Aquarium", "Ocean", 302.0, LyricsKind::Lrc, AnalysisState::Failed),
            track("/Music/starlight.mp3", "Starlight Parade", "Hoshino", "Night Sky", 199.0, LyricsKind::Lrc, AnalysisState::Completed),
            track("/Music/silent_forest.flac", "静かな森", "Mori", "Forest", 276.0, LyricsKind::None, AnalysisState::NotAnalyzed),
        ];
        let folders = vec![Folder { path: PathBuf::from("C:/Users/rei/Music"), recursive: true }];
        let recent = vec![tracks[1].path.clone(), tracks[3].path.clone(), tracks[6].path.clone()];
        let queue = vec![tracks[2].path.clone(), tracks[4].path.clone()];
        let mut gui = Gui::headless(core.text.ui_fonts());

        // (名前, 画面, UI テーマ, グリッド, 映像モード, 映像テーマ, 時刻, Stage の操作 UI)
        #[allow(clippy::type_complexity)]
        let shots: [(&str, ViewMode, UiTheme, bool, VisualMode, Theme, f64, bool); 16] = [
            ("20_home", ViewMode::Home, UiTheme::Standard, false, VisualMode::CyberWire, Theme::Original, 13.45, false),
            ("21_library_list", ViewMode::Library, UiTheme::Standard, false, VisualMode::CyberWire, Theme::Original, 9.8, false),
            ("22_library_grid_cyberpunk", ViewMode::Library, UiTheme::Cyberpunk, true, VisualMode::CyberGrid, Theme::Cyberpunk, 9.8, false),
            ("23_settings", ViewMode::Settings, UiTheme::Standard, false, VisualMode::CyberWire, Theme::Original, 9.8, false),
            ("24_score", ViewMode::Score, UiTheme::Standard, false, VisualMode::CyberWire, Theme::Original, 9.8, false),
            ("11_cutin_left", ViewMode::Stage, UiTheme::Standard, false, VisualMode::CyberWire, Theme::Cyberpunk, 2.2, false),
            ("12_stage_dock", ViewMode::Stage, UiTheme::Standard, false, VisualMode::CyberGrid, Theme::Cyberpunk, 8.6, true),
            ("13_center_impact_blade", ViewMode::Stage, UiTheme::Standard, false, VisualMode::CyberWire, Theme::NeonTokyo, 13.45, false),
            ("28_albums", ViewMode::Library, UiTheme::Standard, false, VisualMode::CyberWire, Theme::Original, 9.8, false),
            ("29_album_open", ViewMode::Library, UiTheme::Standard, false, VisualMode::CyberWire, Theme::Original, 9.8, false),
            ("25_library_en", ViewMode::Library, UiTheme::Standard, false, VisualMode::CyberWire, Theme::Original, 9.8, false),
            ("26_settings_en", ViewMode::Settings, UiTheme::Standard, false, VisualMode::CyberWire, Theme::Original, 9.8, false),
            ("27_score_en", ViewMode::Score, UiTheme::Standard, false, VisualMode::CyberWire, Theme::Original, 9.8, false),
            ("31_export_progress", ViewMode::Score, UiTheme::Standard, false, VisualMode::CyberWire, Theme::Original, 9.8, false),
            ("30_export_dialog", ViewMode::Library, UiTheme::Standard, false, VisualMode::CyberWire, Theme::Original, 9.8, false),
            ("32_export_dialog_en", ViewMode::Library, UiTheme::Standard, false, VisualMode::CyberWire, Theme::Original, 9.8, false),
        ];

        for (name, view, ui_theme, grid, mode, theme, target_t, show_dock) in shots {
            crate::i18n::set_language(if name.ends_with("_en") { "en" } else { "ja" });
            let mut vs = VisualState::new();
            vs.set_mode(mode);
            vs.set_theme(theme);
            vs.set_fx_level(FxLevel::Normal);
            vs.reset_for(&score);
            let mut wire = WireLayer::new();
            let mut ui = UiState::new(view);
            let mut spec = [0.0f32; 64];
            for step in 0..75 {
                let t = (target_t - 1.2 + step as f64 * (1.2 / 74.0)).max(0.0);
                for (k, s) in spec.iter_mut().enumerate() {
                    let u = k as f32 / 64.0;
                    *s = (0.18 + 0.65 * (1.0 - u * 0.65) * (0.5 + 0.5 * (t as f32 * 5.0 + k as f32 * 0.45).sin())).clamp(0.0, 1.0);
                }
                vs.update(Some(&score), t, 1.0 / 60.0, (w as f32, h as f32), true, &spec);
            }
            let (lyric, next) = text::lyric_at(&score, target_t, true);
            ui.update(0.5);
            let mut ui_rects = Vec::new();
            let g = &vs.globals;
            if view == ViewMode::Stage
                && let Some(l) = &lyric
            {
                let banners = text::lyric_cutin_rects(
                    l,
                    w as f32,
                    h as f32,
                    [g.col_main[0], g.col_main[1], g.col_main[2]],
                    [g.col_accent[0], g.col_accent[1], g.col_accent[2]],
                    g.beat[1],
                    g.beat[0],
                    g.res_time[2],
                );
                let mut combined = banners;
                combined.append(&mut ui_rects);
                ui_rects = combined;
            }

            // 操作画面 (egui)。レイアウトが落ち着くまで数フレーム回し、フォントの画像も GPU に送る
            let mut gui_frame = None;
            gui.set_stage_chrome_override(Some(show_dock));
            if name.contains("export_dialog") {
                gui.open_export(PathBuf::from("/Music/Crimson/01.flac"), "Crimson Pulse".into(), crate::config::ExportConfig::default());
            }
            gui.set_open_album(name.contains("album_open").then(|| ("Crimson".to_string(), std::path::PathBuf::from("/Music"))));
            {
                let input = GuiInput {
                    view,
                    ui_theme,
                    tracks: &tracks,
                    folders: &folders,
                    recent: &recent,
                    queue: &queue,
                    now: Some(NowPlaying {
                        path: &tracks[1].path,
                        title: &tracks[1].title,
                        artist: &tracks[1].artist,
                        album: &tracks[1].album,
                        t: target_t,
                        duration: 254.0,
                        playing: true,
                        score: &score,
                    }),
                    loading: Some((&tracks[3].path, "解析中: テンポ")),
                    scanning: false,
                    batch_current: None,
                    batch_progress: Some((12, 340)),
                    background_analysis: true,
                    import_lyrics_only: false,
                    lyrics_dir: None,
                    lyrics_lang: "",
                    ai_provider: "auto",
                    ai_send_music: true,
                    perf: &Default::default(),
                    general: &Default::default(),
                    buffer_frames: 0,
                    gpus: &[],
                    gpu_in_use: "lavapipe",
                    cache_bytes: 12_345_678,
                    output_devices: &[],
                    monitors: &[],
                    output_device: None,
                    score_view: (view == ViewMode::Score).then(|| crate::gui::ScoreView {
                        path: &tracks[4].path,
                        title: "紅蓮の刃 -Crimson Slash-",
                        artist: "KAIRO feat. MIRA",
                        score: &score,
                        is_playing_track: true,
                        t: target_t,
                    }),
                    scan_error: None,
                    volume: 0.85,
                    muted: false,
                    repeat: RepeatMode::All,
                    shuffle: false,
                    auto_next: true,
                    mode,
                    theme,
                    fx: FxLevel::Normal,
                    motion: MotionLevel::Balanced,
                    lyric_kinetic: true,
                    visual_cfg: &Default::default(),
                    scene: Some(lucid_core::semantics::SceneId::RainyCity),
                    wire_on: true,
                    wire_intensity: 1.0,
                    foreground: "wire",
                    ring: "auto",
                    show_lyrics: true,
                    show_hud: true,
                    stage: &Default::default(),
                    llm_enabled: true,
                    llm_endpoint: "http://localhost:11434",
                    llm_model: "qwen3:8b",
                    llm_key_display: "(NONE)",
                    llm_test_status: Some("OK: Ollama // qwen3:8b"),
                    llm_status: None,
                    offline: false,
                    recursive: true,
                    filter_lyrics: false,
                    layout: if name.contains("album") {
                        crate::ui::LibLayout::Albums
                    } else if grid {
                        crate::ui::LibLayout::Grid
                    } else {
                        crate::ui::LibLayout::List
                    },
                    default_view: ViewMode::Home,
                    toast: None,
                    fps: None,
                    export: name.contains("export_progress").then(|| crate::gui::ExportStatus { title: "Crimson Pulse", progress: 0.42, eta: Some(95.0) }),
                    chrome: crate::gui::WindowChrome { custom: true, maximized: false, focused: true, fullscreen: false },
                };
                for _ in 0..3 {
                    let raw = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32, h as f32))),
                        ..Default::default()
                    };
                    let (out, _) = gui.run_raw(raw, &input);
                    if let Some(r) = out.visual_rect {
                        ui.set_home_viewport(r, w as f32, h as f32);
                    }
                    core.upload_gui_textures(&out.frame);
                    let mut enc = core.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                    core.encode_gui(&mut enc, &out_view, &out.frame);
                    core.queue.submit(Some(enc.finish()));
                    core.free_gui_textures(&out.frame);
                    gui_frame = Some(out.frame);
                }
                // Home の枠へワイヤーを寄せる補間を収束させる
                for _ in 0..40 {
                    ui.update(0.5);
                }
            }

            let (view_offset, view_scale) = ui.wire_viewport_transform();
            let frame = Frame {
                song_t: target_t,
                vt: g.res_time[2],
                g,
                aspect: w as f32 / h as f32,
                spectrum: &spec,
                wire_alpha: if matches!(view, ViewMode::Library | ViewMode::Settings) { vs.wire_mode * 0.28 } else { vs.wire_mode },
                show_hud_frame: view == ViewMode::Stage && !show_dock,
                motion_scale: 1.0,
                view_offset,
                view_scale,
            };
            wire.update(Some(&score), &frame);

            let tf = TextFrame {
                lyric: if view == ViewMode::Stage { lyric } else { None },
                next_line: if view == ViewMode::Stage { next } else { None },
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
            core.encode_frame(&mut enc, &out_view, &vs, &wire.segs, &ui_rects, &tf);
            if let Some(gf) = &gui_frame {
                // テクスチャは更新済みなので描画だけ
                core.encode_gui(&mut enc, &out_view, gf);
            }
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
            slice.map_async(wgpu::MapMode::Read, move |r| { let _ = tx.send(r); });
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
            eprintln!("Wrote {path}");
        }
    }

    /// ローカル LLM の自由図形 (`Prim::Custom` + 対称・回転体・押し出し・スプライン補間) の実レンダリング検証。
    /// `LUCID_PREVIEW_DIR=/path cargo test -p lucid render_llm_custom_previews -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn render_llm_custom_previews() {
        use lucid_core::sketch::{CustomGeom, Motion, Prim, Symmetry, WirePrim};

        let out_dir = std::env::var("LUCID_PREVIEW_DIR").unwrap_or_else(|_| "/tmp/lucid_custom_previews".into());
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
            label: Some("custom_out"),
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

        let sr = 44100u32;
        let dur_s = 28.0f32;
        let beat = 60.0 / 150.0;
        let mut samples = Vec::with_capacity((sr as f32 * dur_s) as usize);
        for i in 0..(sr as f32 * dur_s) as usize {
            let t = i as f32 / sr as f32;
            let bt = t % beat;
            let kick = 0.7 * (-bt * 30.0).exp() * (std::f32::consts::TAU * (55.0 + 55.0 * (-bt * 40.0).exp()) * bt).sin();
            let pad = 0.14 * ((std::f32::consts::TAU * 220.0 * t).sin() + (std::f32::consts::TAU * 329.63 * t).sin());
            samples.push((pad + kick) * 0.85);
        }
        let audio = DecodedAudio {
            sample_rate: sr,
            channels: 1,
            samples,
            meta: TrackMeta { title: Some("PHANTOM SKETCH".into()), artist: Some("LLM DIRECTOR".into()), album: None, track: None, disc: None },
        };
        let features = analysis::analyze(&audio, |_| {});
        let lrc_text = concat!(
            "[00:01.00]天使の翼で夜空へ飛び立つ\n",
            "[00:07.00]赤い傘をさして雨の中を歩く\n",
            "[00:13.00]砂時計が零す永遠の秒針\n",
            "[00:19.00]光る魔法陣が未来を照らす\n",
            "[00:25.00]"
        );
        let mut lyr = lyrics::analyze(LyricsSource::Synced { lines: lrc::parse(lrc_text).unwrap(), origin: "llm_demo.lrc".into() }, audio.duration());
        lyr.analyzer = "llm:qwen2.5:7b".into();

        // 1) MirrorX + Smooth: 天使の翼 + きらめき
        lyr.lines[0].sketch = vec![
            WirePrim {
                shape: Prim::Custom,
                x: 0.0,
                y: 0.12,
                size: 0.86,
                count: 1,
                motion: Motion::Sway,
                custom: Some(CustomGeom {
                    label: "wings".into(),
                    symmetry: Symmetry::MirrorX,
                    smooth: true,
                    paths: vec![
                        vec![[0.06, -0.05, 0.0], [0.28, 0.45, 0.0], [0.95, 0.82, 0.0], [0.82, 0.25, 0.0], [0.58, -0.15, 0.0], [0.10, -0.25, 0.0]],
                        vec![[0.14, 0.08, 0.0], [0.46, 0.36, 0.0], [0.78, 0.48, 0.0]],
                        vec![[0.18, -0.08, 0.0], [0.48, 0.06, 0.0], [0.70, 0.10, 0.0]],
                    ],
                }),
            },
            WirePrim { shape: Prim::Sparkles, x: 0.0, y: 0.35, size: 0.9, count: 8, motion: Motion::Rise, custom: None },
        ];
        // 2) Extrude + Smooth: 傘 + 雨
        lyr.lines[1].sketch = vec![
            WirePrim {
                shape: Prim::Custom,
                x: 0.0,
                y: 0.10,
                size: 0.78,
                count: 1,
                motion: Motion::Sway,
                custom: Some(CustomGeom {
                    label: "umbrella".into(),
                    symmetry: Symmetry::Extrude,
                    smooth: true,
                    paths: vec![
                        vec![[-0.85, 0.12, 0.0], [-0.55, 0.65, 0.0], [0.0, 0.85, 0.0], [0.55, 0.65, 0.0], [0.85, 0.12, 0.0]],
                        vec![[-0.85, 0.12, 0.0], [-0.42, 0.22, 0.0], [0.0, 0.12, 0.0], [0.42, 0.22, 0.0], [0.85, 0.12, 0.0]],
                        vec![[0.0, 0.85, 0.0], [0.0, -0.75, 0.0], [0.16, -0.90, 0.0], [0.30, -0.74, 0.0]],
                    ],
                }),
            },
            WirePrim { shape: Prim::Rain, x: 0.0, y: 0.35, size: 0.95, count: 8, motion: Motion::Fall, custom: None },
        ];
        // 3) Lathe: 砂時計 + 輪
        lyr.lines[2].sketch = vec![
            WirePrim {
                shape: Prim::Custom,
                x: 0.0,
                y: 0.10,
                size: 0.80,
                count: 1,
                motion: Motion::Rotate,
                custom: Some(CustomGeom {
                    label: "hourglass".into(),
                    symmetry: Symmetry::Lathe,
                    smooth: false,
                    paths: vec![vec![
                        [0.62, 0.88, 0.0],
                        [0.54, 0.76, 0.0],
                        [0.42, 0.35, 0.0],
                        [0.07, 0.0, 0.0],
                        [0.42, -0.35, 0.0],
                        [0.54, -0.76, 0.0],
                        [0.62, -0.88, 0.0],
                    ]],
                }),
            },
            WirePrim { shape: Prim::Ring, x: 0.0, y: 0.10, size: 0.92, count: 1, motion: Motion::Rotate, custom: None },
        ];
        // 4) Radial + Smooth: 魔法陣 + きらめき
        lyr.lines[3].sketch = vec![
            WirePrim {
                shape: Prim::Custom,
                x: 0.0,
                y: 0.10,
                size: 0.86,
                count: 1,
                motion: Motion::Rotate,
                custom: Some(CustomGeom {
                    label: "magic_circle".into(),
                    symmetry: Symmetry::Radial,
                    smooth: true,
                    paths: vec![
                        vec![[0.0, 0.25, 0.0], [0.22, 0.60, 0.0], [0.0, 0.95, 0.0], [-0.22, 0.60, 0.0], [0.0, 0.25, 0.0]],
                        vec![[0.46, 0.78, 0.0], [0.0, 0.90, 0.0], [-0.46, 0.78, 0.0]],
                    ],
                }),
            },
            WirePrim { shape: Prim::Sparkles, x: 0.0, y: 0.20, size: 0.95, count: 6, motion: Motion::Orbit, custom: None },
        ];

        let score = director::direct(&audio.meta, features, Some(lyr));
        let shots: [(&str, VisualMode, Theme, f64); 4] = [
            ("20_custom_wings", VisualMode::CyberWire, Theme::Cyberpunk, 4.8),
            ("21_custom_umbrella", VisualMode::CyberWire, Theme::NeonTokyo, 10.8),
            ("22_custom_hourglass", VisualMode::CyberGrid, Theme::Cyberpunk, 16.8),
            ("23_custom_magic_circle", VisualMode::CyberWire, Theme::Matrix, 22.8),
        ];

        for (name, mode, theme, target_t) in shots {
            let mut vs = VisualState::new();
            vs.set_mode(mode);
            vs.set_theme(theme);
            vs.set_fx_level(FxLevel::Normal);
            vs.reset_for(&score);
            let mut wire = WireLayer::new();
            let mut spec = [0.0f32; 64];
            for step in 0..75 {
                let t = (target_t - 1.2 + step as f64 * (1.2 / 74.0)).max(0.0);
                for (k, s) in spec.iter_mut().enumerate() {
                    let u = k as f32 / 64.0;
                    *s = (0.18 + 0.58 * (1.0 - u * 0.65) * (0.5 + 0.5 * (t as f32 * 4.5 + k as f32 * 0.45).sin())).clamp(0.0, 1.0);
                }
                vs.update(Some(&score), t, 1.0 / 60.0, (w as f32, h as f32), true, &spec);
            }
            let g = &vs.globals;
            let frame = Frame {
                song_t: target_t,
                vt: g.res_time[2],
                g,
                aspect: w as f32 / h as f32,
                spectrum: &spec,
                wire_alpha: vs.wire_mode,
                show_hud_frame: true,
                motion_scale: 1.0,
                view_offset: [0.0, 0.0],
                view_scale: 1.0,
            };
            wire.update(Some(&score), &frame);
            let (lyric, next) = text::lyric_at(&score, target_t, true);
            let banners = lyric
                .as_ref()
                .map(|l| {
                    text::lyric_cutin_rects(
                        l,
                        w as f32,
                        h as f32,
                        [g.col_main[0], g.col_main[1], g.col_main[2]],
                        [g.col_accent[0], g.col_accent[1], g.col_accent[2]],
                        g.beat[1],
                        g.beat[0],
                        g.res_time[2],
                    )
                })
                .unwrap_or_default();
            let sketch_label = score
                .direction
                .wire
                .iter()
                .find(|s| target_t >= s.start && target_t < s.end)
                .map(|s| s.sketch.iter().map(|p| p.display_name()).collect::<Vec<_>>().join("+"))
                .unwrap_or_default();
            let tf = TextFrame {
                lyric,
                next_line: next,
                hud: Some(format!("[LUCID // LLM FREEFORM // SKETCH[{sketch_label}]]\nPHANTOM SKETCH — LLM DIRECTOR (qwen2.5:7b)")),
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
            core.encode_frame(&mut enc, &out_view, &vs, &wire.segs, &banners, &tf);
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
            slice.map_async(wgpu::MapMode::Read, move |r| { let _ = tx.send(r); });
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
            eprintln!("Wrote {path}");
        }
    }
}

#[cfg(test)]
mod scene_preview_tests {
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

}
