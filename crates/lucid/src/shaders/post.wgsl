// ポストプロセス合成: HDR シーン + 2 段階ピラミッドブルーム (タイト 1/2 + 広域 1/4) +
// 音連動の色収差 (RGB 分離) + サイバーグリッチ帯 + 微細スキャンライン + ビネット + ACES トーンマップ。

struct Globals {
    res_time: vec4<f32>,
    beat: vec4<f32>,
    energy: vec4<f32>,
    feel: vec4<f32>,
    mood: vec4<f32>,
    col_bg: vec4<f32>,
    col_main: vec4<f32>,
    col_accent: vec4<f32>,
    misc: vec4<f32>,
    cyber: vec4<f32>,
    pulse: vec4<f32>,
    fx: vec4<f32>,
    extra: vec4<f32>,
    spectrum: array<vec4<f32>, 16>,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(1) @binding(0) var scene_tex: texture_2d<f32>;
@group(1) @binding(1) var bloom_tight: texture_2d<f32>;
@group(1) @binding(2) var bloom_wide: texture_2d<f32>;
@group(1) @binding(3) var tex_samp: sampler;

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

fn hash2(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(123.34, 456.21));
    let r = q + dot(q, q + 45.32);
    return fract(r.x * r.y);
}

fn hash1(x: f32) -> f32 {
    return fract(sin(x * 127.1 + 311.7) * 43758.5453);
}

fn tonemap_aces(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let res = g.res_time.xy;
    let t = g.res_time.z;
    let beat_pulse = g.beat.y;
    let build = g.feel.z;
    let drop = g.feel.w;
    let noisiness = g.cyber.x;
    let tension = g.cyber.w;
    let mod_pulse = g.pulse.y;
    let snare = g.pulse.z;
    let kick = g.pulse.w;
    let fx_level = g.fx.y;
    let bloom_strength = g.fx.w;

    var uv = in.uv;

    // 1. 音連動のサイバーグリッチ帯 (ドロップ・転調・極高ノイズの一撃のみ鋭く発動)
    let glitch_trig = max(drop * 1.05, max(mod_pulse * 1.15, max(snare * 0.55, max(0.0, noisiness - 0.72) * 1.3)));
    let glitch_amt = glitch_trig * fx_level;
    var band_shift = 0.0;
    if (glitch_amt > 0.38) {
        let t_quant = floor(t * 20.0);
        let row = floor(uv.y * 26.0);
        let r_row = hash1(row + t_quant * 17.3);
        if (r_row > 0.91 - 0.09 * min(glitch_amt, 1.4)) {
            band_shift = (hash1(row * 3.1 + t_quant) - 0.5) * 0.022 * min(glitch_amt - 0.25, 1.3);
            uv.x = clamp(uv.x + band_shift, 0.0, 1.0);
        }
    }

    // 2. 放射状 + グリッチ連動の色収差 (通常時は極薄でシャープに、キック/ドロップ/転調で鋭く分離)
    let from_c = uv - vec2<f32>(0.5, 0.5);
    let dist_c = length(from_c);
    let ca_base = (0.00035 + 0.0011 * dist_c * dist_c) * fx_level;
    let ca_dyn = (0.0022 * kick + 0.0055 * drop + 0.0075 * mod_pulse + 0.0028 * snare + abs(band_shift) * 0.35) * fx_level;
    let ca = (ca_base + ca_dyn) * (from_c / max(dist_c, 0.001));

    let uv_r = clamp(uv + ca, vec2<f32>(0.0), vec2<f32>(1.0));
    let uv_b = clamp(uv - ca, vec2<f32>(0.0), vec2<f32>(1.0));

    let r_ch = textureSample(scene_tex, tex_samp, uv_r).r;
    let g_ch = textureSample(scene_tex, tex_samp, uv).g;
    let b_ch = textureSample(scene_tex, tex_samp, uv_b).b;
    var col = vec3<f32>(r_ch, g_ch, b_ch);

    // 3. 2 段階ピラミッド HDR ブルーム合成 (鋭いネオン芯 + 広域シネマティックハロー + 水平フレア)
    let b_tight = textureSample(bloom_tight, tex_samp, uv).rgb;
    let b_wide = textureSample(bloom_wide, tex_samp, uv).rgb;
    let flare_l = textureSample(bloom_wide, tex_samp, clamp(uv - vec2<f32>(0.024, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
    let flare_r = textureSample(bloom_wide, tex_samp, clamp(uv + vec2<f32>(0.024, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
    let anamorphic = (flare_l + flare_r) * 0.24;
    let bloom_total = b_tight * 0.65 + b_wide * 0.58 + anamorphic * (0.35 + 0.55 * tension);
    col = col + bloom_total * bloom_strength * (0.85 + 0.30 * beat_pulse + 0.42 * drop);

    // 4. 微細なサイバー CRT スキャンライン
    if (fx_level > 0.05) {
        let scan = 0.5 + 0.5 * sin(in.pos.y * 3.14159265);
        let scan_depth = 0.042 * min(fx_level, 1.5);
        col = col * (1.0 - scan_depth * scan);
    }

    // 5. ビネット (BuildUp で周囲が締まる)
    let p_aspect = (in.uv - 0.5) * vec2<f32>(res.x / max(res.y, 1.0), 1.0) * 2.0;
    let r = length(p_aspect);
    let vig = smoothstep(2.05 - 0.45 * build, 0.35, r * (1.0 + 0.22 * build));
    col = col * mix(0.42, 1.0, vig);

    // 6. ACES フィルミックトーンマップ + バンディング防止の微粒ノイズ
    let grain = (hash2(in.uv * res + fract(t) * 97.0) - 0.5) * 0.011;
    col = tonemap_aces(col * 1.08) + vec3<f32>(grain);
    return vec4<f32>(max(col, vec3<f32>(0.0)), 1.0);
}
