// サイバーパンク・ホログラム UI シェーダー。
// 面取り (チャンファー) パネル・ネオンボーダー・発光ハロー・微細走査線・シザー切抜きを
// 1 回のインスタンシング描画で描く。

struct Globals {
    res_time: vec4<f32>,
    beat: vec4<f32>,
    audio: vec4<f32>,
    col_main: vec4<f32>,
    col_accent: vec4<f32>,
    cue: vec4<f32>,
    cyber: vec4<f32>,
    pulse: vec4<f32>,
    fx: vec4<f32>,
    extra: vec4<f32>,
    spec: array<vec4<f32>, 16>,
};

@group(0) @binding(0) var<uniform> g: Globals;

struct UiInst {
    @location(0) rect: vec4<f32>,   // x, y, w, h (pixels)
    @location(1) clip: vec4<f32>,   // left, top, right, bottom (pixels)
    @location(2) fill: vec4<f32>,   // sRGB RGBA
    @location(3) border: vec4<f32>, // sRGB RGBA
    @location(4) params: vec4<f32>, // chamfer_px, border_px, scanline_or_mode, glow_px
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,  // center-relative pixel coordinates
    @location(1) half_sz: vec2<f32>,
    @location(2) px: vec2<f32>,     // screen pixel position
    @location(3) clip: vec4<f32>,
    @location(4) fill: vec4<f32>,
    @location(5) border: vec4<f32>,
    @location(6) params: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: UiInst) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];
    let pad = max(inst.params.w, 0.0) + 2.0;
    let half_sz = inst.rect.zw * 0.5;
    let center = inst.rect.xy + half_sz;
    let local = (c * 2.0 - vec2<f32>(1.0, 1.0)) * (half_sz + vec2<f32>(pad, pad));
    let px = center + local;
    let res = max(g.res_time.xy, vec2<f32>(1.0, 1.0));
    let ndc = vec2<f32>(px.x / res.x * 2.0 - 1.0, 1.0 - px.y / res.y * 2.0);

    var out: VsOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local = local;
    out.half_sz = half_sz;
    out.px = px;
    out.clip = inst.clip;
    out.fill = inst.fill;
    out.border = inst.border;
    out.params = inst.params;
    return out;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2));
}

// 45度斜めカット (面取り) されたサイバーパンク矩形の符号付き距離関数 (ピクセル単位)
fn sd_chamfer(p: vec2<f32>, b: vec2<f32>, ch: f32) -> f32 {
    let q = abs(p) - b;
    let box_d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0);
    if ch <= 0.01 {
        return box_d;
    }
    let cut = (abs(p.x) + abs(p.y) - (b.x + b.y - ch)) * 0.70710678;
    return max(box_d, cut);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if in.px.x < in.clip.x || in.px.x > in.clip.z || in.px.y < in.clip.y || in.px.y > in.clip.w {
        discard;
    }

    let ch = min(in.params.x, min(in.half_sz.x, in.half_sz.y));
    let bw = max(in.params.y, 0.0);
    let scan_mode = in.params.z;
    let glow_px = max(in.params.w, 0.0);

    let d = sd_chamfer(in.local, in.half_sz, ch);
    let inside = 1.0 - smoothstep(-0.75, 0.75, d);

    let fill_lin = srgb_to_linear(in.fill.rgb);
    let border_lin = srgb_to_linear(in.border.rgb);

    // 塗り部分: 微細なホログラム走査線 + 上辺のガラス反射ハイライト
    var col = fill_lin;
    var alpha = in.fill.a * inside;

    if inside > 0.01 && scan_mode > 0.0 {
        let scan = 0.5 + 0.5 * sin(in.px.y * 3.1415926);
        let top_norm = clamp((in.local.y + in.half_sz.y) / max(in.half_sz.y * 2.0, 1.0), 0.0, 1.0);
        let top_sheen = pow(1.0 - top_norm, 3.0) * 0.16 * scan_mode;
        col = col * (1.0 - 0.09 * scan_mode * scan) + border_lin * top_sheen;
    }

    // 特殊モード (scan_mode < 0.0): 四隅のサイバー照準ブラケットのみ表示する透過窓
    if scan_mode < -0.5 {
        let corner_len = min(22.0, min(in.half_sz.x, in.half_sz.y) * 0.45);
        let near_x = abs(in.local.x) > (in.half_sz.x - corner_len);
        let near_y = abs(in.local.y) > (in.half_sz.y - corner_len);
        let on_edge = (1.0 - smoothstep(bw * 0.4, bw + 0.8, abs(d))) * select(0.0, 1.0, near_x && near_y);
        let subtle_ring = (1.0 - smoothstep(0.4, 1.4, abs(d))) * 0.22;
        let b_alpha = in.border.a * max(on_edge, subtle_ring);
        let out_a = clamp(alpha + b_alpha * (1.0 - alpha), 0.0, 1.0);
        let out_rgb = mix(col, border_lin * 1.35, b_alpha);
        if out_a < 0.002 {
            discard;
        }
        return vec4<f32>(out_rgb, out_a);
    }

    // シャープなネオンボーダー
    if bw > 0.01 && in.border.a > 0.001 {
        let edge_mask = 1.0 - smoothstep(bw * 0.5 - 0.5, bw * 0.5 + 0.65, abs(d + bw * 0.45));
        let ba = in.border.a * edge_mask;
        col = mix(col, border_lin * 1.15, clamp(ba / max(alpha + ba * (1.0 - alpha), 0.001), 0.0, 1.0));
        alpha = alpha + ba * (1.0 - alpha);
    }

    // 外側への柔らかいネオン発光ハロー
    if glow_px > 0.5 && in.border.a > 0.001 && d > -1.0 {
        let glow = exp(-max(d, 0.0) / (glow_px * 0.42)) * 0.42 * in.border.a * (1.0 - inside * 0.85);
        let ga = clamp(glow, 0.0, 0.85);
        col = mix(col, border_lin * 1.25, clamp(ga / max(alpha + ga * (1.0 - alpha), 0.001), 0.0, 1.0));
        alpha = alpha + ga * (1.0 - alpha);
    }

    if alpha < 0.002 {
        discard;
    }
    return vec4<f32>(col, clamp(alpha, 0.0, 1.0));
}
