// ワイヤー (HDR 出力): レーザー管のように白熱する芯と彩度の高いネオンの滲みを描く (加算合成)。
// スネアや高ノイズ時に水平グリッチ・オフセットを掛け、高エネルギー時に線上の電流パルスを走らせる。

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

struct Seg {
    @location(0) a: vec2<f32>,
    @location(1) b: vec2<f32>,
    @location(2) color: vec4<f32>,
    // x: 太さ (px), y: にじみ, z: HUDフラグ (>0.5 なら歌詞帯で薄くしない), w: 電流パルス位相
    @location(3) params: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) shape: vec4<f32>,
};

fn hash1(x: f32) -> f32 {
    return fract(sin(x * 127.1) * 43758.5453);
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, s: Seg) -> VsOut {
    let res = g.res_time.xy;
    var pa = (s.a * 0.5 + 0.5) * res;
    var pb = (s.b * 0.5 + 0.5) * res;

    // サイバーグリッチ: ドロップ/転調/強いスネアの瞬間だけ鋭く横ずれさせ、通常時の輪郭を崩さない
    let is_hud = s.params.z;
    let glitch_lvl = g.fx.y;
    if (is_hud < 0.5 && glitch_lvl > 0.1) {
        let trigger = max(g.feel.w * 1.1, max(g.pulse.y * 1.2, max(g.pulse.z * 0.75, max(0.0, g.cyber.x - 0.70) * 1.5)));
        if (trigger > 0.56) {
            let slice = floor(pa.y / 32.0) + floor(g.res_time.z * 16.0) * 13.0;
            let rnd = hash1(slice);
            if (rnd > 0.88 - 0.08 * min(trigger, 1.4) * glitch_lvl) {
                let shift = (hash1(slice + 5.7) - 0.5) * 15.0 * (trigger - 0.45) * glitch_lvl;
                pa.x = pa.x + shift;
                pb.x = pb.x + shift;
            }
        }
    }

    let d = pb - pa;
    let len = length(d);
    let dir = select(vec2<f32>(1.0, 0.0), d / len, len > 1e-4);
    let nrm = vec2<f32>(-dir.y, dir.x);
    let w = s.params.x;
    let pad = w * 0.5 + (w * 1.2 + 1.5) * 4.0 * min(s.params.y, 1.8) + 2.0;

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
    o.shape = vec4<f32>(len, w, s.params.y, is_hud);
    return o;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let len = in.shape.x;
    let w = in.shape.y;
    let is_hud = in.shape.w;
    let dx = max(max(-in.local.x, in.local.x - len), 0.0);
    let dist = length(vec2<f32>(dx, in.local.y));
    let core = 1.0 - smoothstep(w * 0.45 - 0.4, w * 0.5 + 0.65, dist);
    let fall = w * 1.15 + 1.45;
    let edge = 1.0 - smoothstep(fall * 2.5, fall * 3.8, dist);
    let glow = exp(-dist / fall) * in.shape.z * 0.45 * edge;

    // 歌詞の表示帯 (画面の上から 68〜88%) では線を薄くして文字を読みやすくする (HUD 要素はそのまま)
    let y = in.clip.y / g.res_time.y;
    let band = smoothstep(0.62, 0.70, y) * (1.0 - smoothstep(0.86, 0.94, y));
    let readable = select(1.0 - 0.58 * g.misc.z * band, 1.0, is_hud > 0.5);

    // レーザー管のような鮮明なネオン芯 + 抑えた光彩 (線同士が白飛びで潰れないバランス)
    let base_col = in.color.rgb;
    let hot_core = mix(base_col, vec3<f32>(1.0), 0.40) * core * 1.32;
    let neon_halo = base_col * glow * 1.05;
    let final_rgb = (hot_core + neon_halo) * in.color.a * readable;
    return vec4<f32>(final_rgb, 0.0);
}
