//! WGSL シェーダーから作る描画パイプラインをまとめて作る。
//!
//! 開発ビルドではシェーダーを保存したら作り直す (`shaders.rs`) ので、`CoreRenderer::new` から切り出してある。
//! バインドグループの並び (`PipeLayouts`) は作り直さず使い回す。

use super::*;
use shaders::source;

/// パイプラインの作り直しで使い回すもの (バインドグループの並びと出力の形式)
pub(super) struct PipeLayouts {
    /// group 0 = Globals (粒子・ワイヤー・UI)
    pub scene: wgpu::PipelineLayout,
    /// group 0 = Globals, group 1 = SceneUniform (情景・抽象背景・リング・前景)
    pub scene_layer: wgpu::PipelineLayout,
    pub composite: wgpu::PipelineLayout,
    pub bloom: wgpu::PipelineLayout,
    pub post: wgpu::PipelineLayout,
    /// 画面 (または書き出し) の色の形式。ポストプロセスと UI はここへ描く
    pub format: wgpu::TextureFormat,
}

/// 本体の描画パイプライン一式
pub(super) struct Pipelines {
    pub scene: wgpu::RenderPipeline,
    pub bg: wgpu::RenderPipeline,
    pub ring: wgpu::RenderPipeline,
    pub fg: wgpu::RenderPipeline,
    pub composite: wgpu::RenderPipeline,
    pub particle: wgpu::RenderPipeline,
    pub wire: wgpu::RenderPipeline,
    pub ui: wgpu::RenderPipeline,
    pub bright: wgpu::RenderPipeline,
    pub blur: wgpu::RenderPipeline,
    pub post: wgpu::RenderPipeline,
}

impl Pipelines {
    /// 最初の一式を作る。開発ビルドはディスクのシェーダーで作り、誤りがあれば埋め込みのシェーダーで作り直す
    /// (編集の途中で書き出しやプレビューを始めても落ちないように)
    pub(super) fn new(device: &wgpu::Device, l: &PipeLayouts) -> Self {
        #[cfg(debug_assertions)]
        {
            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let p = Self::build(device, l, true);
            match pollster::block_on(scope.pop()) {
                None => return p,
                Some(e) => eprintln!("シェーダーに誤りがあるので、埋め込みのシェーダーで始めます:\n{e}"),
            }
        }
        Self::build(device, l, false)
    }

    /// シェーダーを読み直して一式を作る。作れなかったら前のまま使えるよう、エラーの説明を返す
    #[cfg(debug_assertions)]
    pub(super) fn reload(device: &wgpu::Device, l: &PipeLayouts) -> std::result::Result<Self, String> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let p = Self::build(device, l, true);
        match pollster::block_on(scope.pop()) {
            None => Ok(p),
            Some(e) => Err(e.to_string()),
        }
    }

    /// `from_disk` が真ならディスクのシェーダー (開発ビルドだけ)、偽なら exe に埋め込んだシェーダーで作る
    fn build(device: &wgpu::Device, l: &PipeLayouts, from_disk: bool) -> Self {
        let module = |name: &'static str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(name), source: wgpu::ShaderSource::Wgsl(source(name, from_disk)) })
        };
        // ── Scene Layer: 情景シェーダー ──
        let scene = pipeline(device, &l.scene_layer, &module("scene.wgsl"), "fs_main", HDR_FORMAT, &[], None, "scene_layer");
        // 抽象背景もリングの指定 (SceneUniform) を読む
        let bg = pipeline(device, &l.scene_layer, &module("background.wgsl"), "fs_main", HDR_FORMAT, &[], None, "background");
        // 円形リング (型 1〜5): rgb は加算、a で背後を暗くする (日食の円盤)
        let ring_blend = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent::OVER,
        };
        let ring = pipeline(device, &l.scene_layer, &module("ring.wgsl"), "fs_main", HDR_FORMAT, &[], Some(ring_blend), "ring");
        // 前景 (光の帯・前ボケ・万華鏡) と粒子・ワイヤー: 加算
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent::OVER,
        };
        let fg = pipeline(device, &l.scene_layer, &module("foreground.wgsl"), "fs_main", HDR_FORMAT, &[], Some(additive), "foreground");
        // 情景 + 抽象背景 × 残す量 (ブレンド定数)
        let composite_blend = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::Constant, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent::OVER,
        };
        let composite = pipeline(device, &l.composite, &module("composite.wgsl"), "fs_main", HDR_FORMAT, &[], Some(composite_blend), "scene_composite");

        let inst_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Particle>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4],
        };
        let particle = pipeline(device, &l.scene, &module("particles.wgsl"), "fs_main", HDR_FORMAT, &[Some(inst_layout)], Some(additive), "particles");
        let seg_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Seg>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4],
        };
        let wire = pipeline(device, &l.scene, &module("wire.wgsl"), "fs_main", HDR_FORMAT, &[Some(seg_layout)], Some(additive), "wire");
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
        let ui = pipeline(device, &l.scene, &module("ui.wgsl"), "fs_main", l.format, &[Some(ui_layout)], Some(wgpu::BlendState::ALPHA_BLENDING), "ui");

        let bloom = module("bloom.wgsl");
        let bright = pipeline(device, &l.bloom, &bloom, "fs_bright", HDR_FORMAT, &[], None, "bloom_bright");
        let blur = pipeline(device, &l.bloom, &bloom, "fs_blur", HDR_FORMAT, &[], None, "bloom_blur");
        let post = pipeline(device, &l.post, &module("post.wgsl"), "fs_main", l.format, &[], None, "post");
        Self { scene, bg, ring, fg, composite, particle, wire, ui, bright, blur, post }
    }
}
