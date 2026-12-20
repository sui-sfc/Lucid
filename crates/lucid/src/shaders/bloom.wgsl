// ブルーム (2 パス: 高輝度抽出 + 分離ガウシアンぼかし)。
// HDR シーンテクスチャから閾値を超えるネオン光を抜き出し、水平・垂直にぼかす。

struct BloomParams {
    // xy: ぼかし方向 (水平なら (1/w, 0), 垂直なら (0, 1/h)), z: 閾値, w: ニー幅
    dir_thresh: vec4<f32>,
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_samp: sampler;
@group(0) @binding(2) var<uniform> params: BloomParams;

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

fn karis_weight(c: vec3<f32>) -> f32 {
    let l = dot(max(c, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
    return 1.0 / (1.0 + l);
}

// Karis 平均付き 4 点ダウンサンプル + ソフト閾値 & ハイライト上限による白飛び抑制抽出
@fragment
fn fs_bright(in: VsOut) -> @location(0) vec4<f32> {
    let texel = params.dir_thresh.xy;
    let c0 = max(textureSample(src_tex, src_samp, in.uv + vec2<f32>(-texel.x, -texel.y)).rgb, vec3<f32>(0.0));
    let c1 = max(textureSample(src_tex, src_samp, in.uv + vec2<f32>( texel.x, -texel.y)).rgb, vec3<f32>(0.0));
    let c2 = max(textureSample(src_tex, src_samp, in.uv + vec2<f32>(-texel.x,  texel.y)).rgb, vec3<f32>(0.0));
    let c3 = max(textureSample(src_tex, src_samp, in.uv + vec2<f32>( texel.x,  texel.y)).rgb, vec3<f32>(0.0));

    let w0 = karis_weight(c0);
    let w1 = karis_weight(c1);
    let w2 = karis_weight(c2);
    let w3 = karis_weight(c3);
    let c = (c0 * w0 + c1 * w1 + c2 * w2 + c3 * w3) / max(w0 + w1 + w2 + w3, 1e-5);

    let lum = max(c.r, max(c.g, c.b));
    let thresh = params.dir_thresh.z;
    let knee = max(params.dir_thresh.w, 1e-4);
    let soft = clamp(lum - thresh + knee, 0.0, 2.0 * knee);
    let contrib = max(lum - thresh, soft * soft / (4.0 * knee)) / max(lum, 1e-5);
    var out_col = c * contrib;
    // 極端な加算スパイク (消失点や走査前線の重なり) で色相が白く潰れるのを防ぐソフト上限
    let out_lum = max(out_col.r, max(out_col.g, out_col.b));
    let cap = 5.5;
    if (out_lum > 3.0) {
        let compressed = 3.0 + (cap - 3.0) * (1.0 - exp(-(out_lum - 3.0) / (cap - 3.0)));
        out_col = out_col * (compressed / max(out_lum, 1e-5));
    }
    return vec4<f32>(out_col, 1.0);
}

// 9 タップ分離ガウシアンぼかし
@fragment
fn fs_blur(in: VsOut) -> @location(0) vec4<f32> {
    let step_uv = params.dir_thresh.xy;
    var acc = textureSample(src_tex, src_samp, in.uv).rgb * 0.227027;
    acc = acc + (textureSample(src_tex, src_samp, in.uv + step_uv * 1.384615).rgb
               + textureSample(src_tex, src_samp, in.uv - step_uv * 1.384615).rgb) * 0.316216;
    acc = acc + (textureSample(src_tex, src_samp, in.uv + step_uv * 3.230769).rgb
               + textureSample(src_tex, src_samp, in.uv - step_uv * 3.230769).rgb) * 0.070270;
    return vec4<f32>(acc, 1.0);
}
