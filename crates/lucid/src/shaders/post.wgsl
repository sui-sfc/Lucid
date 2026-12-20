// ポストプロセス合成: HDR シーン + 2 段階ピラミッドブルーム (タイト 1/2 + 広域 1/4) +
// 音連動の色収差 (RGB 分離) + サイバーグリッチ帯 + 微細スキャンライン + ビネット + ACES トーンマップ。
// Atmosphere Layer (要件書 6.1 Layer 3): 光芒 (Light Rays)・ボリューム霧・カラーグレーディング・フィルムグレイン。
// 情景ごとの値は Scene Layer と同じ uniform (SceneU) から受け取る。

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

struct SceneU {
    ids: vec4<f32>,
    env_a: vec4<f32>,
    env_b: vec4<f32>,
    seeds: vec4<f32>,
    light_a: vec4<f32>,
    light_b: vec4<f32>,
    // 色温度, 彩度, コントラスト, 暗部の持ち上げ
    grade: vec4<f32>,
    misc: vec4<f32>,
    // 光芒の強さ, 霧の高さ, 未使用, 未使用
    atmo: vec4<f32>,
    fog_col: vec4<f32>,
    ring: vec4<f32>,
    fg: vec4<f32>,
    melody: array<vec4<f32>, 8>,
    hist: array<vec4<f32>, 8>,
    drops: array<vec4<f32>, 6>,
    // 歌詞が映っている画面の範囲 (0..1 の x0, y0, x1, y1)。ここは色収差とグリッチ帯をかけない
    calm: vec4<f32>,
};
@group(1) @binding(4) var<uniform> s: SceneU;

fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + vec2<f32>(1.0, 0.0));
    let c = hash2(i + vec2<f32>(0.0, 1.0));
    let d = hash2(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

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
    // 歌詞の範囲 (縁はなめらかに): 字をにじませない
    let cr = s.calm;
    let in_x = smoothstep(cr.x - 0.03, cr.x, in.uv.x) * (1.0 - smoothstep(cr.z, cr.z + 0.03, in.uv.x));
    let in_y = smoothstep(cr.y - 0.03, cr.y, in.uv.y) * (1.0 - smoothstep(cr.w, cr.w + 0.03, in.uv.y));
    let calm = select(0.0, in_x * in_y, cr.z > cr.x);

    // 1. 音連動のサイバーグリッチ帯 (ドロップ・転調・極高ノイズの一撃のみ鋭く発動)
    let glitch_trig = max(drop * 1.05, max(mod_pulse * 1.15, max(snare * 0.55, max(0.0, noisiness - 0.72) * 1.3)));
    let glitch_amt = glitch_trig * fx_level;
    var band_shift = 0.0;
    if (glitch_amt > 0.38) {
        let t_quant = floor(t * 20.0);
        let row = floor(uv.y * 26.0);
        let r_row = hash1(row + t_quant * 17.3);
        if (r_row > 0.91 - 0.09 * min(glitch_amt, 1.4)) {
            band_shift = (hash1(row * 3.1 + t_quant) - 0.5) * 0.022 * min(glitch_amt - 0.25, 1.3) * (1.0 - calm);
            uv.x = clamp(uv.x + band_shift, 0.0, 1.0);
        }
        // 部分的な矩形モザイクブロック (センサー欠損風・歌詞帯にはかけない)
        if (glitch_amt > 0.48 && calm < 0.05) {
            let b_grid = vec2<f32>(18.0, 11.0);
            let b_cell = floor(uv * b_grid);
            let b_rnd = hash2(b_cell + vec2<f32>(t_quant * 0.37, t_quant * 1.13));
            if (b_rnd > 0.945 - 0.045 * min(glitch_amt - 0.48, 1.0)) {
                let q_res = vec2<f32>(96.0, 54.0);
                uv = (floor(uv * q_res) + vec2<f32>(0.5)) / q_res;
            }
        }
    }

    // 2. 放射状 + グリッチ連動の色収差 (通常時は極薄でシャープに、キック/ドロップ/転調で鋭く分離)
    let from_c = uv - vec2<f32>(0.5, 0.5);
    let dist_c = length(from_c);
    let ca_base = (0.00035 + 0.0011 * dist_c * dist_c) * fx_level;
    let ca_dyn = (0.0022 * kick + 0.0055 * drop + 0.0075 * mod_pulse + 0.0028 * snare + abs(band_shift) * 0.35) * fx_level;
    let ca = (ca_base + ca_dyn) * (1.0 - calm) * (from_c / max(dist_c, 0.001));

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

    let aspect = res.x / max(res.y, 1.0);

    // 3b. 光芒 (Light Rays): 光源へ向かって高輝度部分を放射状にぼかす (太陽・月・水面・木漏れ日)
    let rays_amt = s.atmo.x;
    if (rays_amt > 0.01) {
        let lp = mix(s.light_a.xy, s.light_b.xy, s.ids.z);
        let light_uv = vec2<f32>(lp.x / (aspect * 2.0) + 0.5, 0.5 - lp.y * 0.5);
        let step_uv = (uv - light_uv) * (0.9 / 20.0);
        var suv = uv;
        var acc = vec3<f32>(0.0);
        var w = 1.0;
        for (var i = 0; i < 20; i = i + 1) {
            suv = suv - step_uv;
            acc = acc + textureSampleLevel(bloom_wide, tex_samp, clamp(suv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb * w;
            w = w * 0.93;
        }
        col = col + acc * (1.0 / 20.0) * rays_amt * (1.1 + 0.5 * beat_pulse + 0.6 * build);
    }

    // 3c. ボリューム霧: 画面下側に溜まり、ゆっくり流れる
    let fog_amt = s.fog_col.w;
    if (fog_amt > 0.001) {
        let hy = (0.5 - in.uv.y) * 2.0;
        let fq = vec2<f32>(in.uv.x * aspect * 2.5 + t * 0.04, in.uv.y * 5.0);
        let drift = 0.55 + 0.45 * (vnoise(fq) * 0.65 + vnoise(fq * 2.3 + 7.0) * 0.35);
        let dens = smoothstep(s.atmo.y + 0.6, s.atmo.y - 0.5, hy) * drift;
        col = mix(col, s.fog_col.rgb, clamp(dens * fog_amt, 0.0, 0.6));
    }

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

    // 5b. カラーグレーディング (情景ごとの色温度・彩度・暗部の持ち上げ)
    let temp = s.grade.x;
    col = col * vec3<f32>(1.0 + 0.12 * temp, 1.0 + 0.02 * temp, 1.0 - 0.12 * temp);
    let luma = dot(col, vec3<f32>(0.2126, 0.7152, 0.0722));
    col = max(mix(vec3<f32>(luma), col, s.grade.y), vec3<f32>(0.0));
    col = col + g.col_bg.rgb * s.grade.w * 0.5;

    // 5c. 歌詞帯 (s.calm) の背景をわずかに沈め、明るいシーンでも 2D 歌詞の可読性を保つ
    col = col * mix(1.0, 0.72, calm);

    // 6. ACES フィルミックトーンマップ + コントラスト + フィルムグレイン (極暗部はロールオフして圧縮耐性を向上)
    col = tonemap_aces(col * 1.08);
    col = clamp((col - vec3<f32>(0.5)) * s.grade.z + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0));
    let gl = dot(col, vec3<f32>(0.333));
    let shadow_rolloff = smoothstep(0.015, 0.12, gl);
    let grain_amp = (0.010 + s.misc.w * 0.045 * (1.0 - gl) * (0.4 + gl)) * shadow_rolloff;
    // 6b. ドロップ・転調時の白/アンバー横長データ断片フラッシュ (歌詞帯は避ける)
    let bar_trig = max(drop, mod_pulse) * fx_level;
    if (bar_trig > 0.58 && calm < 0.05) {
        let bt = floor(t * 24.0);
        let b_cell = floor(vec2<f32>(in.uv.x * 10.0, in.uv.y * 42.0));
        let b_f = fract(vec2<f32>(in.uv.x * 10.0, in.uv.y * 42.0));
        let h_bar = hash2(b_cell + vec2<f32>(bt * 1.7, bt * 0.43));
        if (h_bar > 0.968 && b_f.y > 0.25 && b_f.y < 0.72 && b_f.x > 0.12 && b_f.x < 0.88) {
            let is_amber = hash1(b_cell.x * 13.0 + b_cell.y * 29.0 + bt) > 0.65;
            let bar_col = select(vec3<f32>(0.85, 0.88, 0.92), vec3<f32>(1.0, 0.52, 0.16), is_amber);
            let bar_k = clamp((bar_trig - 0.58) * 2.2, 0.0, 0.85);
            col = mix(col, bar_col, bar_k);
        }
    }

    let grain = (hash2(in.uv * res + fract(t * 7.0) * 97.0) - 0.5) * grain_amp;
    col = col + vec3<f32>(grain);
    return vec4<f32>(max(col, vec3<f32>(0.0)), 1.0);
}
