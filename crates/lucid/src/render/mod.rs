//! GPU 描画 (wgpu)。Windows では DirectX 12 (なければ Vulkan) で動く。
//!
//! 1 フレームは 1 つのレンダーパスで、次の順に重ねる:
//! 1. 背景 (全画面シェーダー)
//! 2. 粒子 (インスタンス描画・加算合成)
//! 3. ワイヤー (線分のインスタンス描画・加算合成)
//! 4. 歌詞と情報表示 (glyphon)

pub mod text;

use crate::visual::{Globals, Particle, VisualState};
use crate::wire::Seg;
use anyhow::{Context, Result};
use std::sync::Arc;
use text::{TextFrame, TextLayer};
use winit::window::Window;

pub struct Renderer {
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    globals_buf: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    bg_pipeline: wgpu::RenderPipeline,
    particle_pipeline: wgpu::RenderPipeline,
    inst_buf: wgpu::Buffer,
    inst_cap: usize,
    wire_pipeline: wgpu::RenderPipeline,
    wire_buf: wgpu::Buffer,
    wire_cap: usize,
    pub text: TextLayer,
    // wgpu のサーフェスより後に破棄されるよう、ウィンドウは最後に置く
    window: Arc<Window>,
}

impl Renderer {
    pub async fn new(window: Arc<Window>, display: winit::event_loop::OwnedDisplayHandle) -> Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display)));
        let surface = instance.create_surface(window.clone()).context("描画面を作れません")?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .context("GPU が見つかりません")?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor { label: Some("lucid"), ..Default::default() })
            .await
            .context("GPU を初期化できません")?;

        let caps = surface.get_capabilities(&adapter);
        // シェーダーはリニアな色で計算するので、sRGB 形式の描画面を選ぶ
        let format = caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0]);
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);

        let globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals_buf.as_entire_binding() }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lucid"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });

        let bg_module = device.create_shader_module(wgpu::include_wgsl!("../shaders/background.wgsl"));
        let bg_pipeline = pipeline(&device, &layout, &bg_module, format, &[], None, "background");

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
        let particle_pipeline = pipeline(&device, &layout, &p_module, format, &[Some(inst_layout)], Some(additive), "particles");
        let inst_cap = 4096;
        let inst_buf = instance_buffer(&device, inst_cap * std::mem::size_of::<Particle>());

        let w_module = device.create_shader_module(wgpu::include_wgsl!("../shaders/wire.wgsl"));
        let seg_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Seg>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4],
        };
        let wire_pipeline = pipeline(&device, &layout, &w_module, format, &[Some(seg_layout)], Some(additive), "wire");
        let wire_cap = 8192;
        let wire_buf = instance_buffer(&device, wire_cap * std::mem::size_of::<Seg>());

        let text = TextLayer::new(&device, &queue, format);
        Ok(Self { instance, surface, device, queue, config, globals_buf, globals_bg, bg_pipeline, particle_pipeline, inst_buf, inst_cap, wire_pipeline, wire_buf, wire_cap, text, window })
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
    }

    pub fn size(&self) -> (f32, f32) {
        (self.config.width as f32, self.config.height as f32)
    }

    pub fn render(&mut self, vs: &VisualState, wire: &[Seg], frame_text: &TextFrame) {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => f,
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Suboptimal(_) => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                if let Ok(s) = self.instance.create_surface(self.window.clone()) {
                    self.surface = s;
                    self.surface.configure(&self.device, &self.config);
                }
                return;
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                eprintln!("描画面の検証エラー");
                return;
            }
        };

        self.queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&vs.globals));
        if vs.particles.len() > self.inst_cap {
            self.inst_cap = vs.particles.len().next_power_of_two();
            self.inst_buf = instance_buffer(&self.device, self.inst_cap * std::mem::size_of::<Particle>());
        }
        if wire.len() > self.wire_cap {
            self.wire_cap = wire.len().next_power_of_two();
            self.wire_buf = instance_buffer(&self.device, self.wire_cap * std::mem::size_of::<Seg>());
        }
        if !wire.is_empty() {
            self.queue.write_buffer(&self.wire_buf, 0, bytemuck::cast_slice(wire));
        }
        if !vs.particles.is_empty() {
            self.queue.write_buffer(&self.inst_buf, 0, bytemuck::cast_slice(&vs.particles));
        }
        self.text.prepare(&self.device, &self.queue, self.config.width, self.config.height, frame_text);

        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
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
            pass.set_pipeline(&self.bg_pipeline);
            pass.draw(0..3, 0..1);
            if !vs.particles.is_empty() {
                pass.set_pipeline(&self.particle_pipeline);
                pass.set_vertex_buffer(0, self.inst_buf.slice(..));
                pass.draw(0..6, 0..vs.particles.len() as u32);
            }
            if !wire.is_empty() {
                pass.set_pipeline(&self.wire_pipeline);
                pass.set_vertex_buffer(0, self.wire_buf.slice(..));
                pass.draw(0..6, 0..wire.len() as u32);
            }
            self.text.render(&mut pass);
        }
        self.queue.submit(Some(enc.finish()));
        self.window.pre_present_notify();
        self.queue.present(frame);
        self.text.trim();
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

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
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
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
