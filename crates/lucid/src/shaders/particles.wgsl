// 粒子 (HDR 出力): インスタンスごとに四角形を 1 枚描き、フラグメントで形を作る (加算合成)。
// 形: 0 = 柔らかい丸, 1 = 速度方向の線, 2 = 十字の煌めき, 3 = 花びら, 4 = ネオン六角片, 5 = デジタルデータ片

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

struct Inst {
    @location(0) pos: vec2<f32>,
    @location(1) vel: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) params: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) shape: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Inst) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
    let c = corners[vi];
    let aspect = g.res_time.x / max(g.res_time.y, 1.0);
    let size = inst.params.x * (1.0 + 0.55 * g.beat.y + 0.35 * g.pulse.w);
    let shape = inst.params.y;

    var offset: vec2<f32>;
    if (shape > 0.5 && shape < 1.5) {
        // 線: 速度方向に伸ばす
        let sp = length(inst.vel);
        let dir = select(vec2<f32>(0.0, 1.0), inst.vel / sp, sp > 1e-4);
        let nrm = vec2<f32>(-dir.y, dir.x);
        offset = dir * c.y * (size * 1.7 + sp * 0.035) + nrm * c.x * size * 0.55;
    } else if (shape > 4.5) {
        // デジタルデータ片: 縦長の細いネオンバー
        offset = vec2<f32>(c.x * size * 0.55, c.y * size * 3.8);
    } else {
        let a = inst.params.z;
        let rot = mat2x2<f32>(cos(a), sin(a), -sin(a), cos(a));
        offset = rot * c * size * 2.2;
    }
    let world = inst.pos + offset;

    var o: VsOut;
    o.clip = vec4<f32>(world.x / aspect, world.y, 0.0, 1.0);
    o.local = c;
    let life = inst.params.w;
    let fade = smoothstep(0.0, 0.22, life) * smoothstep(1.0, 0.9, life);
    let lyric_band = 1.0 - smoothstep(0.08, 0.3, abs(world.y + 0.55));
    let readable = 1.0 - 0.72 * g.misc.z * lyric_band;
    let wire_scale = select(1.0, mix(1.0, 0.42, g.misc.w), g.fx.x < 0.5);
    // HDR 出力にしてブルームが美しく乗るようにする
    let hdr = 1.15 + 0.95 * g.energy.x + 0.5 * g.feel.w;
    o.color = vec4<f32>(inst.color.rgb * hdr, fade * readable * g.misc.x * wire_scale);
    o.shape = shape;
    return o;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.local;
    let r = length(p);
    var a: f32;
    var core: f32 = 0.0;
    if (in.shape < 0.5) {
        a = exp(-r * r * 5.0);
        core = exp(-r * r * 28.0);
    } else if (in.shape < 1.5) {
        a = exp(-p.x * p.x * 8.0) * smoothstep(1.0, 0.2, abs(p.y));
        core = exp(-p.x * p.x * 32.0) * smoothstep(0.85, 0.0, abs(p.y));
    } else if (in.shape < 2.5) {
        let cross_ = exp(-abs(p.x) * 18.0) + exp(-abs(p.y) * 18.0);
        a = cross_ * smoothstep(1.0, 0.0, r) + exp(-r * r * 30.0);
        core = exp(-r * r * 40.0);
    } else if (in.shape < 3.5) {
        let e = length(vec2<f32>(p.x * 1.8, p.y));
        a = smoothstep(1.0, 0.4, e) * 0.65;
    } else if (in.shape < 4.5) {
        // ネオン六角片 (中空ワイヤー + 発光エッジ)
        let q = abs(p);
        let d = max(q.x * 0.8660254 + q.y * 0.5, q.y);
        let ring = exp(-abs(d - 0.65) * 16.0);
        let fill = smoothstep(0.7, 0.0, d) * 0.22;
        a = (ring + fill) * smoothstep(1.0, 0.82, d);
        core = ring * 0.6;
    } else {
        // デジタルデータ片 (ドット状の縦バー)
        let seg = step(0.28, fract(p.y * 4.5 + 0.5));
        let bar = exp(-p.x * p.x * 10.0) * smoothstep(1.0, 0.1, abs(p.y));
        a = bar * (0.35 + 0.65 * seg);
        core = bar * seg * 0.5;
    }
    let tint = mix(in.color.rgb, vec3<f32>(1.0), core * 0.55);
    let col = tint * a * in.color.a;
    return vec4<f32>(col, 0.0);
}
