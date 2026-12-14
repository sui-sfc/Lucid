// ワイヤー: 線分を 1 本ずつ四角形に広げ、中心線からの距離で「芯」と「光のにじみ」を描く (加算合成)。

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

struct Seg {
    @location(0) a: vec2<f32>,
    @location(1) b: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) params: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    // x: 線分方向の位置 (px), y: 垂直方向の距離 (px)
    @location(0) local: vec2<f32>,
    @location(1) color: vec4<f32>,
    // x: 線分の長さ, y: 太さ, z: にじみ
    @location(2) shape: vec3<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, s: Seg) -> VsOut {
    let res = g.res_time.xy;
    let pa = (s.a * 0.5 + 0.5) * res;
    let pb = (s.b * 0.5 + 0.5) * res;
    let d = pb - pa;
    let len = length(d);
    let dir = select(vec2<f32>(1.0, 0.0), d / len, len > 1e-4);
    let nrm = vec2<f32>(-dir.y, dir.x);
    let w = s.params.x;
    // にじみが十分に減衰する所まで四角形を広げる (狭いと四角い縁が見える)
    let pad = w * 0.5 + (w * 1.2 + 1.5) * 4.0 * min(s.params.y, 1.5) + 2.0;

    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0));
    let c = corners[vi];
    let along = mix(-pad, len + pad, c.x);
    let across = c.y * pad;
    let p = pa + dir * along + nrm * across;

    var o: VsOut;
    o.clip = vec4<f32>(p / res * 2.0 - 1.0, 0.0, 1.0);
    o.local = vec2<f32>(along, across);
    o.color = s.color;
    o.shape = vec3<f32>(len, w, s.params.y);
    return o;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let len = in.shape.x;
    let w = in.shape.y;
    // 線分 (端は丸い) までの距離
    let dx = max(max(-in.local.x, in.local.x - len), 0.0);
    let dist = length(vec2<f32>(dx, in.local.y));
    let core = 1.0 - smoothstep(w * 0.5 - 0.5, w * 0.5 + 0.8, dist);
    let fall = w * 1.2 + 1.5;
    let edge = 1.0 - smoothstep(fall * 2.5, fall * 4.0, dist);
    let glow = exp(-dist / fall) * in.shape.z * 0.45 * edge;
    // 歌詞の表示帯 (画面の上から 68〜88%) では線を薄くして文字を読みやすくする
    let y = in.clip.y / g.res_time.y;
    let band = smoothstep(0.62, 0.7, y) * (1.0 - smoothstep(0.86, 0.94, y));
    let readable = 1.0 - 0.6 * g.misc.z * band;
    let k = (core + glow) * in.color.a * readable;
    return vec4<f32>(in.color.rgb * k, 0.0);
}
