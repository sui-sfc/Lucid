// 粒子: インスタンスごとに四角形を 1 枚描き、フラグメントで形を作る (加算合成)。
// 形: 0 = 柔らかい丸, 1 = 速度方向に伸びた線 (雨・流れ), 2 = 十字の煌めき (星), 3 = 花びら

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
    let size = inst.params.x * (1.0 + 0.6 * g.beat.y);
    let shape = inst.params.y;

    var offset: vec2<f32>;
    if (shape > 0.5 && shape < 1.5) {
        // 線: 速度方向に伸ばす
        let sp = length(inst.vel);
        let dir = select(vec2<f32>(0.0, 1.0), inst.vel / sp, sp > 1e-4);
        let nrm = vec2<f32>(-dir.y, dir.x);
        offset = dir * c.y * (size * 1.5 + sp * 0.03) + nrm * c.x * size * 0.6;
    } else {
        let a = inst.params.z;
        let rot = mat2x2<f32>(cos(a), sin(a), -sin(a), cos(a));
        offset = rot * c * size * 2.0;
    }
    let world = inst.pos + offset;

    var o: VsOut;
    o.clip = vec4<f32>(world.x / aspect, world.y, 0.0, 1.0);
    o.local = c;
    // 寿命の最初と最後でフェード
    let life = inst.params.w;
    let fade = smoothstep(0.0, 0.25, life) * smoothstep(1.0, 0.9, life);
    // 歌詞の表示帯 (画面下寄り) では粒子を薄くして文字を読みやすくする
    let lyric_band = 1.0 - smoothstep(0.08, 0.3, abs(world.y + 0.55));
    let readable = 1.0 - 0.75 * g.misc.z * lyric_band;
    o.color = vec4<f32>(inst.color.rgb * (0.7 + 0.8 * g.energy.x), fade * readable * g.misc.x * mix(1.0, 0.25, g.misc.w));
    o.shape = shape;
    return o;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.local;
    let r = length(p);
    var a: f32;
    if (in.shape < 0.5) {
        a = exp(-r * r * 5.0);
    } else if (in.shape < 1.5) {
        a = exp(-p.x * p.x * 8.0) * smoothstep(1.0, 0.2, abs(p.y));
    } else if (in.shape < 2.5) {
        let cross_ = exp(-abs(p.x) * 18.0) + exp(-abs(p.y) * 18.0);
        a = cross_ * smoothstep(1.0, 0.0, r) + exp(-r * r * 30.0);
    } else {
        // 花びら: 横に潰した楕円
        let e = length(vec2<f32>(p.x * 1.8, p.y));
        a = smoothstep(1.0, 0.4, e) * 0.6;
    }
    let col = in.color.rgb * a * in.color.a;
    // 加算合成なので alpha は使わない
    return vec4<f32>(col, 0.0);
}
