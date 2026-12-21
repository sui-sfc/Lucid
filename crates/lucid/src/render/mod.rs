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


pub mod offscreen;
pub mod text;
mod lyric_layout;
mod targets;

use lyric_layout::{lyric_points, relay_points};
use targets::{create_targets, instance_buffer, pipeline, run_fs_pass};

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
    city: lucid_city::CityPass,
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
        let city = lucid_city::CityPass::new(&device, &queue, width, height);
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


#[cfg(test)]
mod vertical_tests;

#[cfg(test)]
mod preview_tests;

#[cfg(test)]
mod scene_preview_tests;
