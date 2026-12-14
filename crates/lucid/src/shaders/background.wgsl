// 背景: ドメインワープした fbm ノイズによる「オーロラ/流体」+ スペクトルのリング。
//
// - 色は Visual Score の配色 (背景・主色・アクセント) だけを使い、コードで色相を少し回す
// - 低域で全体がふくらみ、拍でズームが脈打つ
// - 溜め (build) で周辺が締まり中心へ光が集まる → ドロップで衝撃波
// - ブレイクでは動きを遅く、暗くする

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
    spectrum: array<vec4<f32>, 16>,
};

@group(0) @binding(0) var<uniform> g: Globals;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// 画面全体を覆う 1 枚の三角形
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

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + vec2<f32>(1.0, 0.0));
    let c = hash2(i + vec2<f32>(0.0, 1.0));
    let d = hash2(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// octaves を明るさ (高域の多さ) で増やすと、音が明るいほど模様が細かくなる
fn fbm(p0: vec2<f32>, octaves: i32) -> f32 {
    var p = p0;
    var v = 0.0;
    var a = 0.5;
    let rot = mat2x2<f32>(0.8, 0.6, -0.6, 0.8);
    for (var i = 0; i < octaves; i = i + 1) {
        v = v + a * noise(p);
        p = rot * p * 2.02 + vec2<f32>(1.7, 9.2);
        a = a * 0.5;
    }
    return v;
}

// 灰色軸まわりの回転で色相を回す (Rodrigues の回転公式)
fn hue_rotate(c: vec3<f32>, a: f32) -> vec3<f32> {
    let k = vec3<f32>(0.57735);
    let cs = cos(a);
    return c * cs + cross(k, c) * sin(a) + k * dot(k, c) * (1.0 - cs);
}

fn band(i: i32) -> f32 {
    let j = clamp(i, 0, 63);
    return g.spectrum[j / 4][j % 4];
}

// ACES 近似のトーンマップ (加算で明るくなりすぎた部分を自然に丸める)
fn tonemap(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let res = g.res_time.xy;
    let aspect = res.x / max(res.y, 1.0);
    var p = (in.uv - 0.5) * vec2<f32>(aspect, 1.0) * 2.0;
    let t = g.res_time.z;

    let energy = g.energy.x;
    let low = g.energy.y;
    let high = g.energy.w;
    let bright = g.feel.x;
    let onset = g.feel.y;
    let build = g.feel.z;
    let drop = g.feel.w;
    let brk = g.mood.z;
    let arousal = g.mood.y;
    let beat_pulse = g.beat.y;
    let down_pulse = g.beat.w;

    let r = length(p);
    let ang = atan2(p.y, p.x);

    // 拍でズーム、溜めで中心へ吸い込む
    let zoom = 1.0 - 0.035 * beat_pulse - 0.05 * down_pulse + 0.25 * build;
    var q = p * zoom;
    q = q + normalize(p + 1e-4) * (0.15 * build * sin(r * 8.0 - t * 6.0));

    // ── ドメインワープ ──
    let oct = 4 + i32(round(bright * 2.0));
    let w1 = vec2<f32>(fbm(q * 1.2 + vec2<f32>(0.0, t * 0.07), oct), fbm(q * 1.2 + vec2<f32>(5.2, -t * 0.05), oct));
    let warp = 2.2 + 1.8 * energy + 1.5 * arousal;
    let w2 = vec2<f32>(
        fbm(q * 1.4 + warp * w1 + vec2<f32>(1.7, 9.2) + t * 0.11, oct),
        fbm(q * 1.4 + warp * w1 + vec2<f32>(8.3, 2.8) - t * 0.09, oct));
    let f = fbm(q * 1.1 + warp * w2, oct);

    let hue = g.mood.w;
    let bg = g.col_bg.rgb;
    let main = hue_rotate(g.col_main.rgb, hue);
    let accent = hue_rotate(g.col_accent.rgb, hue * 1.5);

    // 帯状に光る「オーロラ」の強さ
    let ribbon = smoothstep(0.35, 0.95, f) * (0.35 + 1.1 * energy + 0.5 * low);
    var col = bg * (0.6 + 0.6 * energy);
    col = col + main * ribbon * (0.9 + 0.6 * beat_pulse);
    col = col + accent * pow(clamp(w2.x * f * 1.6, 0.0, 1.0), 3.0) * (0.6 + 1.4 * high + 1.2 * onset);

    // ── スペクトルのリング ──
    let a01 = fract(ang / 6.2831853 + 0.25);
    let mirrored = 1.0 - abs(a01 * 2.0 - 1.0);    // 左右対称に 64 バンドを並べる
    let bi = mirrored * 63.0;
    let s = mix(band(i32(floor(bi))), band(i32(floor(bi)) + 1), fract(bi));
    let ring_r = 0.30 + 0.05 * low + 0.12 * build;
    let ring = ring_r + 0.16 * s * (0.6 + energy);
    let d_ring = abs(r - ring);
    col = col + mix(main, accent, s) * (0.012 / (d_ring + 0.006)) * (0.35 + 0.65 * s) * (1.0 - 0.7 * brk) * 0.35;
    // リングの内側をほんのり暗くして歌詞・中心の視認性を上げる
    col = col * mix(1.0, 0.75, smoothstep(ring_r, 0.0, r) * 0.5);

    // ── 溜め: 中心への放射線 ──
    let rays = pow(max(0.0, sin(ang * 24.0 + t * 3.0)), 12.0) * smoothstep(1.4, 0.1, r);
    col = col + accent * rays * build * 0.8;

    // ── ドロップ: 衝撃波と一瞬の白飛び ──
    let wave_r = (1.0 - drop) * 2.2;
    let shock = exp(-abs(r - wave_r) * 18.0) * drop;
    col = col + (accent + vec3<f32>(0.4)) * shock * 1.5 + vec3<f32>(drop * drop * 0.35);

    // ── 仕上げ ──
    let vig = smoothstep(1.9 - 0.5 * build, 0.3, r * (1.0 + 0.3 * build));
    col = col * mix(0.35, 1.0, vig);
    col = col * (1.0 - 0.45 * brk);
    let grain = (hash2(in.uv * res + fract(t) * 91.0) - 0.5) * 0.015;
    col = tonemap(col * 1.1) + vec3<f32>(grain);
    // ワイヤーモードでは背景を暗く沈めて、線を主役にする (トーンマップ後に掛ける。リニア値なので 0.09 倍でも見た目は 3 割ほどの明るさ)
    col = col * g.misc.x * mix(1.0, 0.09, g.misc.w);
    return vec4<f32>(max(col, vec3<f32>(0.0)), 1.0);
}
