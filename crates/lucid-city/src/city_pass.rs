//! スキャン都市の 3D 線画パス (city.wgsl)。
//!
//! 街の頂点は曲の種が変わったときだけ GPU に載せ直す。深度は建物の面で書き、線と点は深度で隠れる。

use crate::HDR_FORMAT;
use crate::{CityGeometry, CityPoint, CitySeg, CityUniform, CityVert};
use std::sync::Arc;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// 一度に描く区画の最大数 (カメラに映る区画だけを近い順に)。点群は中央の 3×3 だけ
const MAX_TILES: usize = crate::MAX_TILES;
/// 動的オフセットの間隔 (wgpu の最小アラインメント)
const TILE_STRIDE: u64 = 256;

/// exe に埋め込んだ city.wgsl。開発中のホットリロードで、ディスクの中身と比べるのに使う
pub const CITY_WGSL: &str = include_str!("shaders/city.wgsl");

/// city.wgsl から作る描画パイプライン (シェーダーを差し替えるときはまとめて作り直す)
struct CityPipelines {
    face: wgpu::RenderPipeline,
    line: wgpu::RenderPipeline,
    point: wgpu::RenderPipeline,
    /// 夜明けの空と地平線の霞 (画面全体)
    sky: wgpu::RenderPipeline,
}

pub struct CityPass {
    pipes: CityPipelines,
    /// パイプラインの作り直しに使う (バインドグループの並び)
    layout: wgpu::PipelineLayout,
    uniform_buf: wgpu::Buffer,
    bgl: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    sampler: wgpu::Sampler,
    art_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    tile_buf: wgpu::Buffer,
    tile_bg: wgpu::BindGroup,
    geo: Option<(Arc<CityGeometry>, wgpu::Buffer, wgpu::Buffer, wgpu::Buffer)>,
    /// 壁の歌詞の点 (識別子, バッファ, 点の数)
    lyric: Option<(u64, wgpu::Buffer, u32)>,
    /// 歌詞の語ごとの箱 (色収差をかけない範囲を出すため)
    lyric_boxes: Vec<LyricBox>,
    /// 電車の線 (毎フレーム書き換える)
    train_buf: wgpu::Buffer,
    train_n: u32,
    /// 毎フレームのヒープ確保を避けるための再利用バッファ
    tiles_buf: Vec<(i32, i32)>,
    tile_staging: Vec<u8>,
    train_staging: Vec<CitySeg>,
}

impl CityPipelines {
    /// `src` (city.wgsl の中身) からパイプラインを作る。文法の誤りなどは wgpu の検証エラーになる
    fn build(device: &wgpu::Device, layout: &wgpu::PipelineLayout, src: &str) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("city.wgsl"), source: wgpu::ShaderSource::Wgsl(src.into()) });
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
        };
        // 面: rgb は加算、a で背後を暗くする
        let darken = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
        };
        let mk = |label: &str, vs: &str, fs: &str, buffers: &[Option<wgpu::VertexBufferLayout>], blend, write_depth: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(write_depth),
                    depth_compare: Some(if write_depth { wgpu::CompareFunction::Less } else { wgpu::CompareFunction::LessEqual }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let face_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<CityVert>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
        };
        let seg_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<CitySeg>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4],
        };
        let point_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<CityPoint>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
        };
        Self {
            face: mk("city_face", "vs_face", "fs_face", &[Some(face_layout)], darken, true),
            line: mk("city_line", "vs_line", "fs_line", &[Some(seg_layout)], additive, false),
            point: mk("city_point", "vs_point", "fs_point", &[Some(point_layout)], additive, false),
            sky: mk("city_sky", "vs_sky", "fs_sky", &[], additive, false),
        }
    }
}

impl CityPass {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, w: u32, h: u32) -> Self {
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("city_uniform"),
            size: std::mem::size_of::<CityUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("city_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("city_art"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let art_view = art_texture(device, queue, 1, 1, &[0, 0, 0, 255]);
        let bind_group = make_bg(device, &bgl, &uniform_buf, &art_view, &sampler);
        let tile_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("city_tile_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(16) },
                count: None,
            }],
        });
        let tile_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("city_tiles"),
            // 区画の数 + 歌詞の点用のずれなし 1 つ
            size: TILE_STRIDE * (MAX_TILES + 1) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let tile_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("city_tile_bg"),
            layout: &tile_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &tile_buf, offset: 0, size: wgpu::BufferSize::new(16) }),
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("city"),
            bind_group_layouts: &[Some(&bgl), Some(&tile_bgl)],
            immediate_size: 0,
        });
        let pipes = CityPipelines::build(device, &layout, CITY_WGSL);
        let depth_view = depth_texture(device, w, h);
        Self {
            pipes,
            layout,
            uniform_buf,
            bgl,
            bind_group,
            sampler,
            art_view,
            depth_view,
            tile_buf,
            tile_bg,
            geo: None,
            lyric: None,
            lyric_boxes: Vec::new(),
            train_buf: train_buffer(device, 4096),
            train_n: 0,
            tiles_buf: Vec::with_capacity(MAX_TILES),
            tile_staging: vec![0u8; (TILE_STRIDE as usize) * (MAX_TILES + 1)],
            train_staging: Vec::with_capacity(128),
        }
    }

    /// 街のシェーダーを `src` (city.wgsl の中身) に差し替える (開発中のホットリロード用)。
    /// 文法の誤りなどで作れなかったときは前のまま描き続け、エラーの説明を返す
    pub fn reload_shader(&mut self, device: &wgpu::Device, src: &str) -> Result<(), String> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pipes = CityPipelines::build(device, &self.layout, src);
        match pollster::block_on(scope.pop()) {
            None => {
                self.pipes = pipes;
                Ok(())
            }
            Some(e) => Err(e.to_string()),
        }
    }

    /// いま見えている歌詞が映る画面の範囲 (0..1 の x0, y0, x1, y1。無ければ全部 0)。
    /// ポストプロセスはこの範囲に色収差とグリッチ帯をかけない (字がにじまない)
    pub fn lyric_rect(&self, u: &CityUniform) -> [f32; 4] {
        if u.lyric[1] < 0.01 {
            return [0.0; 4];
        }
        let relay = u.lyric[2] > 0.5;
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for b in &self.lyric_boxes {
            if relay && !(b.t0 - 0.05..=b.t1).contains(&u.lyric[3]) {
                continue;
            }
            for k in 0..8 {
                let p = [
                    if k & 1 == 0 { b.lo[0] } else { b.hi[0] },
                    if k & 2 == 0 { b.lo[1] } else { b.hi[1] },
                    if k & 4 == 0 { b.lo[2] } else { b.hi[2] },
                ];
                if let Some(q) = crate::project(&u.view_proj, p, 1.0, 1.0) {
                    x0 = x0.min(q[0]);
                    y0 = y0.min(q[1]);
                    x1 = x1.max(q[0]);
                    y1 = y1.max(q[1]);
                }
            }
        }
        if x0 > x1 {
            return [0.0; 4];
        }
        let m = 0.02;
        [(x0 - m).max(0.0), (y0 - m).max(0.0), (x1 + m).min(1.0), (y1 + m).min(1.0)]
    }

    /// 壁の歌詞の識別子 (同じなら点を作り直さなくてよい)
    pub fn lyric_key(&self) -> Option<u64> {
        self.lyric.as_ref().map(|l| l.0)
    }

    /// 壁の歌詞の点を載せる (None で消す)。
    pub fn set_lyric(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, lyric: Option<(u64, &[CityPoint])>) {
        self.lyric_boxes = lyric.map(|(_, p)| lyric_boxes(p)).unwrap_or_default();
        self.lyric = lyric.filter(|(_, p)| !p.is_empty()).map(|(key, pts)| {
            let bytes: &[u8] = bytemuck::cast_slice(pts);
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("city_lyric"),
                size: bytes.len() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&b, 0, bytes);
            (key, b, pts.len() as u32)
        });
    }

    pub fn resize(&mut self, device: &wgpu::Device, w: u32, h: u32) {
        self.depth_view = depth_texture(device, w, h);
    }

    /// 投影するアルバムアート (None で黒)。
    pub fn set_art(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, art: Option<(&[u8], u32, u32)>) {
        self.art_view = match art {
            Some((rgba, w, h)) if rgba.len() == (w * h * 4) as usize && w > 0 && h > 0 => art_texture(device, queue, w, h, rgba),
            _ => art_texture(device, queue, 1, 1, &[0, 0, 0, 255]),
        };
        self.bind_group = make_bg(device, &self.bgl, &self.uniform_buf, &self.art_view, &self.sampler);
    }

    fn sync(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, geo: &Arc<CityGeometry>) {
        if self.geo.as_ref().is_some_and(|g| Arc::ptr_eq(&g.0, geo)) {
            return;
        }
        let mk = |label: &str, bytes: &[u8]| {
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (bytes.len() as u64).max(64),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&b, 0, bytes);
            b
        };
        let faces = mk("city_faces", bytemuck::cast_slice(&geo.faces));
        let segs = mk("city_segs", bytemuck::cast_slice(&geo.segs));
        let points = mk("city_points", bytemuck::cast_slice(&geo.points));
        self.geo = Some((geo.clone(), faces, segs, points));
    }

    /// `color` (HDR シーン) の上に街を描く。
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        geo: &Arc<CityGeometry>,
        u: &CityUniform,
    ) {
        self.sync(device, queue, geo);
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(u));
        geo.train_segs_into(u.reveal[2] as f64, &mut self.train_staging);
        let train_bytes: &[u8] = bytemuck::cast_slice(&self.train_staging);
        if train_bytes.len() as u64 > self.train_buf.size() {
            self.train_buf = train_buffer(device, train_bytes.len() as u64);
        }
        if !train_bytes.is_empty() {
            queue.write_buffer(&self.train_buf, 0, train_bytes);
        }
        self.train_n = self.train_staging.len() as u32;
        // カメラに映る区画を、霞で消える距離まで近い順に敷く (再利用バッファでヒープ確保なし)
        let span = 2.0 * crate::WORLD;
        crate::visible_tiles_into(u, geo.max_height, &mut self.tiles_buf);
        let tile_count = self.tiles_buf.len();
        let needed_bytes = (TILE_STRIDE as usize) * (tile_count + 1);
        if self.tile_staging.len() < needed_bytes {
            self.tile_staging.resize(needed_bytes, 0);
        }
        for (i, &(dx, dz)) in self.tiles_buf.iter().enumerate() {
            let v = [dx as f32 * span, dz as f32 * span, 0.0f32, 0.0];
            let o = i * TILE_STRIDE as usize;
            self.tile_staging[o..o + 16].copy_from_slice(bytemuck::bytes_of(&v));
        }
        // 末尾の 1 スロットは歌詞・夜明け空用のずれなし (0, 0)
        let zero_off = tile_count * TILE_STRIDE as usize;
        self.tile_staging[zero_off..zero_off + 16].fill(0);
        queue.write_buffer(&self.tile_buf, 0, &self.tile_staging[..needed_bytes]);
        let Some((g, faces, segs, points)) = &self.geo else {
            return;
        };
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("city"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth_view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.bind_group, &[]);
        let offset = |i: usize| (i as u64 * TILE_STRIDE) as u32;
        // 空: 地平線の街明かりの霞 (いつも) + 夜明け (夜明けのときだけ強まる)。面より先に描き、ビルの面が手前を隠す
        pass.set_pipeline(&self.pipes.sky);
        pass.set_bind_group(1, &self.tile_bg, &[offset(tile_count)]);
        pass.draw(0..3, 0..1);
        // 透視 (X-Ray) 時は全フラグメントが discard されるため、面描画自体をスキップして GPU 負荷を削減
        let is_xray = u.style[1] > 0.5 && u.style[1] < 1.5;
        if !is_xray {
            pass.set_pipeline(&self.pipes.face);
            pass.set_vertex_buffer(0, faces.slice(..));
            for i in 0..tile_count {
                pass.set_bind_group(1, &self.tile_bg, &[offset(i)]);
                pass.draw(0..g.faces.len() as u32, 0..1);
            }
        }
        pass.set_pipeline(&self.pipes.line);
        pass.set_vertex_buffer(0, segs.slice(..));
        for i in 0..tile_count {
            pass.set_bind_group(1, &self.tile_bg, &[offset(i)]);
            pass.draw(0..6, 0..g.segs.len() as u32);
        }
        // 電車 (ときどき線路を走る)
        if self.train_n > 0 {
            pass.set_vertex_buffer(0, self.train_buf.slice(..));
            for i in 0..tile_count {
                pass.set_bind_group(1, &self.tile_bg, &[offset(i)]);
                pass.draw(0..6, 0..self.train_n);
            }
        }
        pass.set_pipeline(&self.pipes.point);
        pass.set_vertex_buffer(0, points.slice(..));
        let (fx, fz) = ((u.focus[0] / span).round() as i32, (u.focus[1] / span).round() as i32);
        for (i, &(dx, dz)) in self.tiles_buf.iter().enumerate() {
            if (dx - fx).abs() > 1 || (dz - fz).abs() > 1 {
                continue;
            }
            pass.set_bind_group(1, &self.tile_bg, &[offset(i)]);
            pass.draw(0..6, 0..g.points.len() as u32);
        }
        if let Some((_, buf, n)) = &self.lyric
            && u.lyric[1] > 0.001
        {
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.set_bind_group(1, &self.tile_bg, &[offset(tile_count)]);
            pass.draw(0..6, 0..*n);
        }
    }
}

/// 歌詞の 1 語 (刻み継ぎでは現れる時刻と消える時刻が同じ点の並び) を囲む箱
struct LyricBox {
    t0: f32,
    t1: f32,
    lo: [f32; 3],
    hi: [f32; 3],
}

fn lyric_boxes(pts: &[CityPoint]) -> Vec<LyricBox> {
    let mut out: Vec<LyricBox> = Vec::new();
    for p in pts {
        let q = [p.p[0], p.p[1], p.p[2]];
        let n = out.len();
        let join = out.last().is_some_and(|b| b.t0 == p.v[0] && b.t1 == p.v[3]) || n >= 256;
        if join {
            let b = &mut out[n - 1];
            b.lo = std::array::from_fn(|a| b.lo[a].min(q[a]));
            b.hi = std::array::from_fn(|a| b.hi[a].max(q[a]));
        } else {
            out.push(LyricBox { t0: p.v[0], t1: p.v[3], lo: q, hi: q });
        }
    }
    out
}

fn train_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("city_train"),
        size: size.max(4096),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn make_bg(device: &wgpu::Device, bgl: &wgpu::BindGroupLayout, buf: &wgpu::Buffer, art: &wgpu::TextureView, sampler: &wgpu::Sampler) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("city_bg"),
        layout: bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(art) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    })
}

fn depth_texture(device: &wgpu::Device, w: u32, h: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("city_depth"),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

fn art_texture(device: &wgpu::Device, queue: &wgpu::Queue, w: u32, h: u32, rgba: &[u8]) -> wgpu::TextureView {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("city_art"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        rgba,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}
