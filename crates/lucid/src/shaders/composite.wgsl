// Scene Layer の合成: 低解像度で描いた情景をアップスケールして HDR シーンに重ねる。
// ブレンドは「情景 + 抽象背景 × 残す量」(dst の係数はブレンド定数で渡す)。
// この後に粒子とワイヤーが加算で乗るので、抽象 (Wire) は常に情景の上に見える。

struct SceneU {
    ids: vec4<f32>,
    env_a: vec4<f32>,
    env_b: vec4<f32>,
    seeds: vec4<f32>,
    light_a: vec4<f32>,
    light_b: vec4<f32>,
    grade: vec4<f32>,
    misc: vec4<f32>,
    atmo: vec4<f32>,
    fog_col: vec4<f32>,
};

@group(0) @binding(0) var scene_low: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> s: SceneU;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: VsOut;
    o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(scene_low, samp, in.uv).rgb;
    return vec4<f32>(c * s.misc.y, 1.0);
}
