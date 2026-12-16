// Scene Layer (要件書 6.1 Layer 2): 具体的な情景を様式化して描く。
//
// 写実ではなく、ワイヤー・粒子・霧・発光を中心にした表現で、既存の Wire Renderer と画風を揃える。
// 低解像度のターゲットに描いてからアップスケールして合成する (composite.wgsl)。
// シーンの切り替えは 2 つのシーンを描いて混ぜる (クロスフェード)。
//
// 0 = rainy_city, 1 = deep_ocean, 2 = night_sky, 3 = forest, 4 = mountain, 5 = sunset, 6 = scan_city, 7 = abstract_void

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

struct SceneU {
    // シーン a, シーン b, 混ぜ具合 (0 = a .. 1 = b), 情景の出現度 (0..1)
    ids: vec4<f32>,
    // density, fog, light, motion
    env_a: vec4<f32>,
    env_b: vec4<f32>,
    // 種 a (0..1), 種 b (0..1), カメラの動き (0 Still / 1 SlowForward / 2 Drift / 3 Rise), カメラの強さ
    seeds: vec4<f32>,
    // 光源 (x, y, 大きさ, 強さ) — シーン a / b
    light_a: vec4<f32>,
    light_b: vec4<f32>,
    // 色温度 (-1 寒色 .. 1 暖色), 彩度, コントラスト, 霧の量
    grade: vec4<f32>,
    // 抽象レイヤーを残す量, 情景の強さ (設定 × 出現度), カメラの時間, フィルムグレイン
    misc: vec4<f32>,
    // 光芒 (light rays) の強さ, 霧の高さ, 未使用, 未使用
    atmo: vec4<f32>,
    // 霧の色 (rgb), 霧の量
    fog_col: vec4<f32>,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(1) @binding(0) var<uniform> s: SceneU;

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

fn noise1(x: f32) -> f32 {
    let i = floor(x);
    let f = fract(x);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(hash1(i), hash1(i + 1.0), u);
}

// 稜線用の 1 次元 fbm
fn ridge1(x: f32, oct: i32) -> f32 {
    var v = 0.0;
    var a = 0.5;
    var f = x;
    for (var i = 0; i < oct; i = i + 1) {
        v = v + a * (1.0 - abs(noise1(f) * 2.0 - 1.0));
        f = f * 2.1 + 3.7;
        a = a * 0.5;
    }
    return v;
}

// 光の点 (粒子・星・蛍): 中心からの距離で柔らかく光る
fn glow_dot(d: f32, r: f32) -> f32 {
    return r * r / (d * d + r * r * 0.6) * smoothstep(r * 7.0, 0.0, d);
}

// カメラの動き (x ずらし, y ずらし, 前進量)
fn camera(t: f32) -> vec3<f32> {
    let mv = s.seeds.z;
    let k = s.seeds.w;
    let ct = s.misc.z;
    var c = vec3<f32>(0.0);
    if (mv > 0.5 && mv < 1.5) {
        c.z = ct * 0.06 * (0.4 + k);
    } else if (mv > 1.5 && mv < 2.5) {
        c.x = sin(ct * 0.05) * 0.25 * (0.3 + k);
        c.z = ct * 0.015;
    } else if (mv > 2.5) {
        c.y = -0.06 * k * (0.5 + 0.5 * sin(ct * 0.08));
        c.z = ct * 0.03 * (0.4 + k);
    }
    // 低音でわずかに揺らす
    let low = g.energy.y;
    c.x = c.x + (noise1(t * 9.0) - 0.5) * 0.006 * low;
    c.y = c.y + (noise1(t * 9.0 + 17.0) - 0.5) * 0.006 * low;
    return c;
}

fn palette_main() -> vec3<f32> {
    return g.col_main.rgb;
}

fn palette_accent() -> vec3<f32> {
    return g.col_accent.rgb;
}

// ───────────────────────── 0: 雨の都市 ─────────────────────────

fn city_skyline(p: vec2<f32>, horizon: f32, env: vec4<f32>, seed: f32, t: f32, cam: vec3<f32>) -> vec3<f32> {
    let dy = p.y - horizon;
    let main = palette_main();
    let accent = palette_accent();
    let sky_top = vec3<f32>(0.012, 0.016, 0.035) + g.col_bg.rgb * 0.6;
    let glow_col = mix(vec3<f32>(0.10, 0.07, 0.12), mix(main, accent, 0.4) * 0.35, 0.55) * (0.5 + env.z);
    var col = mix(glow_col, sky_top, smoothstep(-0.05, 1.1, dy));
    // 低い雲に街の灯りが映る
    let cloud = fbm(vec2<f32>(p.x * 1.3 + t * 0.03 * (0.5 + env.w), dy * 2.5 + seed * 11.0), 4);
    col = col + glow_col * smoothstep(0.45, 0.85, cloud) * smoothstep(1.2, 0.2, dy) * 0.5;

    let fog_col = mix(glow_col, vec3<f32>(0.08, 0.09, 0.12), 0.4) * (0.6 + 0.6 * env.y);
    // 遠景 → 近景の 3 層
    for (var i = 0; i < 3; i = i + 1) {
        let l = f32(i);
        let depth = 3.0 - l; // 3 = 遠い, 1 = 近い
        let scale = 3.0 + l * 2.6;
        let x = p.x * scale + seed * 91.0 + l * 13.7 + cam.x * (1.0 + l) * 2.0 + cam.z * (0.3 + l * 0.25);
        let id = floor(x);
        let fx = fract(x);
        let r = hash2(vec2<f32>(id, seed * 31.0 + l));
        let h = (0.08 + 0.5 * pow(r, 1.6)) * (1.25 - l * 0.22) + 0.03 * l;
        let w0 = 0.04 + 0.12 * hash2(vec2<f32>(id, 4.0 + l));
        let inside = step(w0, fx) * step(fx, 1.0 - w0) * step(0.0, dy + 0.002) * step(dy, h);
        if (inside > 0.5) {
            let shade = mix(vec3<f32>(0.006, 0.007, 0.012), fog_col * 0.55, clamp((depth - 1.0) * 0.38 + env.y * 0.25, 0.0, 1.0));
            var b = shade;
            // 窓 (点いている窓は曲の灯りの量で増える)
            let wx = fract(fx * (6.0 - l));
            let wy = fract(dy * (34.0 + l * 10.0));
            let win = step(0.3, wx) * step(wx, 0.75) * step(0.35, wy) * step(wy, 0.8);
            let wid = vec2<f32>(id * 7.0 + floor(fx * (6.0 - l)), floor(dy * (34.0 + l * 10.0)));
            let lit = step(hash2(wid + seed), 0.12 + 0.35 * env.z + 0.12 * g.energy.x);
            let flick = 0.75 + 0.25 * sin(t * (2.0 + 6.0 * hash2(wid)) + wid.x);
            let warm = mix(vec3<f32>(1.0, 0.72, 0.4), mix(main, accent, hash2(wid * 1.3)), 0.35 + 0.3 * hash2(wid.yx));
            b = b + warm * win * lit * flick * (0.35 + 0.25 * l) * (1.0 - 0.3 * env.y);
            // 縦長のネオン看板
            if (hash2(vec2<f32>(id, 77.0 + l)) > 0.62) {
                let sx = abs(fx - 0.5 - (hash2(vec2<f32>(id, 5.0)) - 0.5) * 0.4);
                let sy0 = h * (0.25 + 0.4 * hash2(vec2<f32>(id, 6.0)));
                let sign_on = smoothstep(0.045, 0.02, sx) * step(sy0, dy) * step(dy, sy0 + 0.05 + 0.1 * hash2(vec2<f32>(id, 8.0)));
                let ncol = select(main, accent, hash2(vec2<f32>(id, 9.0)) > 0.5);
                let blink = select(1.0, step(0.15, fract(t * 0.7 + hash2(vec2<f32>(id, 3.0)))), hash2(vec2<f32>(id, 10.0)) > 0.7);
                b = b + ncol * sign_on * blink * (1.2 + 1.5 * g.beat.y) * (0.5 + 0.5 * env.z);
            }
            // 屋上の航空灯
            col = b;
        }
        // 屋上のふちの光 (ワイヤー風)
        let edge = smoothstep(0.006, 0.0, abs(dy - h)) * step(w0, fx) * step(fx, 1.0 - w0);
        col = col + mix(main, accent, l * 0.5) * edge * 0.25 * (0.4 + env.z) * (0.6 + 0.4 * l);
        // 層の間の霧
        col = mix(col, fog_col, env.y * 0.16 * (depth - 0.8) * smoothstep(0.5, 0.0, dy));
    }
    return col;
}

fn rainy_city(p0: vec2<f32>, env: vec4<f32>, seed: f32, t: f32) -> vec3<f32> {
    let cam = camera(t);
    let p = p0 + cam.xy;
    let horizon = -0.22;
    let dy = p.y - horizon;
    let main = palette_main();
    let accent = palette_accent();
    var col: vec3<f32>;
    if (dy >= 0.0) {
        col = city_skyline(p, horizon, env, seed, t, cam);
    } else {
        // 濡れた路面: 街の反射を縦に引き伸ばし、雨の波紋で揺らす
        let depth = 0.3 / (-dy + 0.03);
        let ripple = (noise(vec2<f32>(p.x * 18.0, depth * 3.0 - t * 2.0)) - 0.5) * 0.035 * (0.4 + env.x);
        let rp = vec2<f32>(p.x + ripple, horizon - dy * 0.7);
        let refl = city_skyline(rp, horizon, env, seed, t, cam);
        let streak = 0.55 + 0.45 * noise(vec2<f32>(p.x * 40.0, dy * 4.0));
        let asphalt = vec3<f32>(0.01, 0.012, 0.018) + g.col_bg.rgb * 0.3;
        col = asphalt + refl * streak * (0.35 + 0.35 * env.x) * smoothstep(-1.1, 0.0, dy);
        // 雨粒の波紋
        let cell = vec2<f32>(p.x * 5.0, depth * 1.5);
        let cid = floor(cell);
        let cf = fract(cell) - 0.5;
        let phase = fract(t * 0.9 + hash2(cid + seed));
        let ring = smoothstep(0.035, 0.0, abs(length(cf * vec2<f32>(1.0, 2.5)) - phase * 0.45)) * (1.0 - phase);
        col = col + mix(main, vec3<f32>(0.8, 0.85, 0.95), 0.5) * ring * 0.18 * env.x * smoothstep(-1.0, -0.05, dy);
        // 路面のレーン線 (ワイヤー)
        let lane = smoothstep(0.012, 0.0, abs(abs(p.x * depth * 0.4) - 0.8)) * smoothstep(-1.0, -0.02, dy);
        col = col + accent * lane * 0.15 * fract(depth * 0.5 - t * 0.5);
    }

    // 雨 (3 層の斜めの筋)
    let slant = -0.08 - 0.3 * env.w;
    for (var i = 0; i < 3; i = i + 1) {
        let l = f32(i);
        let sc = vec2<f32>(26.0 + l * 22.0, 2.4 + l * 1.5);
        let speed = 2.2 + l * 1.0 + 1.5 * g.energy.x;
        var q = vec2<f32>(p0.x - p0.y * slant, p0.y) * sc + vec2<f32>(0.0, t * speed * sc.y);
        q.x = q.x + l * 17.0;
        let cid = floor(q);
        let f = fract(q);
        let h = hash2(cid + seed * 3.0 + l);
        let on = step(h, 0.1 + 0.45 * env.x);
        let xoff = 0.2 + 0.6 * hash2(cid.yx + 1.3);
        let line = smoothstep(0.06 + 0.03 * l, 0.0, abs(f.x - xoff)) * smoothstep(0.0, 0.35, f.y) * smoothstep(1.0, 0.55, f.y);
        let rc = mix(vec3<f32>(0.55, 0.62, 0.78), main, 0.35);
        col = col + rc * line * on * (0.16 + 0.1 * l) * (0.6 + 0.5 * g.energy.w);
    }
    // ドロップで稲光
    let flash = g.feel.w * g.feel.w;
    col = col + vec3<f32>(0.6, 0.65, 0.9) * flash * 0.35 * smoothstep(-0.5, 1.0, p.y);
    return col;
}

// ───────────────────────── 1: 深海 ─────────────────────────

fn deep_ocean(p0: vec2<f32>, env: vec4<f32>, seed: f32, t: f32, light: vec4<f32>) -> vec3<f32> {
    let cam = camera(t);
    // 水中のゆらぎ
    let wob = vec2<f32>(noise(p0 * 2.0 + t * 0.2), noise(p0 * 2.0 - t * 0.17)) - 0.5;
    let p = p0 + cam.xy + wob * 0.02 * (0.5 + env.w);
    let main = palette_main();
    let accent = palette_accent();
    let surface = mix(vec3<f32>(0.03, 0.2, 0.28), main * 0.5, 0.2);
    let deep = vec3<f32>(0.0, 0.01, 0.025) + g.col_bg.rgb * 0.4;
    var col = mix(deep, surface, pow(smoothstep(-1.3, 1.15, p.y), 1.7));

    // 水面のきらめき (上端)
    let caus = fbm(vec2<f32>(p.x * 3.0 + t * 0.1, p.y * 1.5 - t * 0.15), 4);
    col = col + surface * pow(abs(sin(caus * 9.0)), 6.0) * smoothstep(0.55, 1.0, p.y) * (0.4 + env.z);

    // 光の筋 (光源から放射状に)
    let rel = p - light.xy;
    let ang = atan2(rel.x, -rel.y);
    let shaft = fbm(vec2<f32>(ang * 5.0 + seed * 10.0, t * 0.06), 3);
    let shafts = smoothstep(0.42, 0.85, shaft) * smoothstep(-1.1, 0.9, p.y) * smoothstep(2.6, 0.3, length(rel));
    col = col + mix(surface * 1.6, vec3<f32>(0.6, 0.85, 0.9), 0.3) * shafts * (0.25 + 0.6 * env.z) * (0.7 + 0.5 * g.energy.x + 0.6 * g.feel.z);

    // 濁り
    let murk = fbm(p * 1.2 + vec2<f32>(t * 0.02, 0.0), 3);
    col = mix(col, deep + surface * 0.25, env.y * 0.35 * murk);

    // 海底の砂丘と海藻
    let floor_y = -0.78 + 0.08 * ridge1(p.x * 1.3 + seed * 20.0 + cam.z * 0.2, 3);
    if (p.y < floor_y) {
        col = mix(col, deep * 0.4 + surface * 0.06, 0.85);
    }
    col = col + main * smoothstep(0.008, 0.0, abs(p.y - floor_y)) * 0.25;
    for (var k = 0; k < 2; k = k + 1) {
        let kx = p.x * (4.0 + f32(k) * 3.0) + seed * 50.0 + f32(k) * 3.1;
        let kid = floor(kx);
        let kf = fract(kx) - 0.5;
        let kh = 0.25 + 0.4 * hash2(vec2<f32>(kid, 2.0 + f32(k)));
        let sway = sin(t * 0.8 + kid + p.y * 3.0) * 0.12 * (p.y - floor_y) * (0.5 + env.w);
        let blade = smoothstep(0.05, 0.0, abs(kf - sway)) * step(floor_y - 0.05, p.y) * step(p.y, floor_y + kh) * step(0.55, hash2(vec2<f32>(kid, 9.0 + f32(k))));
        col = mix(col, deep * 0.3, blade * 0.8);
        col = col + accent * blade * 0.06;
    }

    // マリンスノー (3 層)
    for (var i = 0; i < 3; i = i + 1) {
        let l = f32(i);
        let sc = 5.0 + l * 4.0;
        let q = p * sc + vec2<f32>(t * 0.05 * (1.0 + env.w) * (l + 1.0), t * 0.12 * (1.0 + l * 0.3)) + l * 7.3;
        let cid = floor(q);
        let f = fract(q) - 0.5;
        let h = hash2(cid + seed);
        if (h < 0.25 + 0.5 * env.x) {
            let o = vec2<f32>(hash2(cid + 1.7), hash2(cid + 4.1)) - 0.5;
            let d = length(f - o * 0.7);
            let tw = 0.6 + 0.4 * sin(t * 2.0 + h * 40.0);
            col = col + mix(vec3<f32>(0.7, 0.9, 0.95), main, 0.3) * glow_dot(d, 0.035 + 0.02 * l) * 0.14 * tw * (0.6 + 0.6 * g.energy.w);
        }
    }
    // 発光プランクトン (拍で明滅)
    let bq = p * 9.0 + vec2<f32>(t * 0.08, -t * 0.03);
    let bid = floor(bq);
    let bf = fract(bq) - 0.5;
    let bh = hash2(bid + seed * 2.0);
    if (bh > 0.93) {
        let d = length(bf);
        col = col + accent * glow_dot(d, 0.05) * (0.3 + 1.2 * g.beat.y) * (0.4 + env.z);
    }
    // 泡 (オンセットで立ちのぼる)
    let uq = vec2<f32>(p.x * 7.0, p.y * 3.0 - t * 1.2);
    let uid = floor(uq);
    let uf = fract(uq) - 0.5;
    if (hash2(uid + seed * 5.0) > 0.9) {
        let ring = smoothstep(0.02, 0.0, abs(length(uf * vec2<f32>(1.0, 2.3)) - 0.12));
        col = col + vec3<f32>(0.6, 0.85, 0.95) * ring * 0.2 * (0.3 + g.feel.y);
    }
    return col;
}

// ───────────────────────── 2: 星空 ─────────────────────────

fn star_layer(p: vec2<f32>, sc: f32, seed: f32, density: f32, t: f32) -> f32 {
    let q = p * sc;
    let cid = floor(q);
    let f = fract(q) - 0.5;
    let h = hash2(cid + seed);
    if (h > density) {
        return 0.0;
    }
    let o = vec2<f32>(hash2(cid + 3.1), hash2(cid + 8.7)) - 0.5;
    let d = length(f - o * 0.75);
    let tw = 0.55 + 0.45 * sin(t * (1.5 + 4.0 * hash2(cid)) + h * 60.0);
    let size = 0.025 + 0.05 * pow(hash2(cid + 1.9), 4.0);
    return glow_dot(d, size) * tw;
}

fn night_sky(p0: vec2<f32>, env: vec4<f32>, seed: f32, t: f32, light: vec4<f32>) -> vec3<f32> {
    let cam = camera(t);
    let p = p0 + cam.xy;
    let main = palette_main();
    let accent = palette_accent();
    let horizon = -0.45;
    let top = vec3<f32>(0.004, 0.006, 0.02) + g.col_bg.rgb * 0.5;
    let low = mix(vec3<f32>(0.04, 0.05, 0.12), main * 0.25, 0.4);
    var col = mix(low, top, smoothstep(horizon - 0.1, 1.0, p.y));

    // 空はゆっくり巡る (極点のまわりを回す)
    let rot = cam.z * 0.04 + t * 0.004 * (0.5 + env.w);
    let cs = cos(rot);
    let sn = sin(rot);
    let pole = vec2<f32>(0.3, 1.6);
    let rp = pole + mat2x2<f32>(cs, sn, -sn, cs) * (p - pole);

    // 天の川: 斜めの帯に fbm
    let band_dir = normalize(vec2<f32>(1.0, 0.45 + 0.3 * (seed - 0.5)));
    let across = dot(rp, vec2<f32>(-band_dir.y, band_dir.x)) - 0.15;
    let along = dot(rp, band_dir);
    let band = exp(-across * across * 6.0);
    let dust = fbm(vec2<f32>(along * 2.0, across * 4.0) + seed * 9.0, 5);
    let lane = smoothstep(0.55, 0.75, fbm(vec2<f32>(along * 3.5, across * 9.0) + 3.0, 4));
    let milky = band * (0.4 + 0.8 * dust) * (1.0 - 0.6 * lane);
    col = col + mix(main, accent, dust) * milky * (0.12 + 0.35 * env.z) * (0.8 + 0.4 * g.energy.x);
    col = col + vec3<f32>(0.9, 0.9, 1.0) * milky * milky * 0.08 * env.z;

    // 星 (3 層)
    var stars = 0.0;
    stars = stars + star_layer(rp, 14.0, seed, 0.18 + 0.5 * env.x, t);
    stars = stars + star_layer(rp + 5.0, 26.0, seed, 0.12 + 0.4 * env.x, t) * 0.7;
    stars = stars + star_layer(rp + 11.0, 48.0, seed, 0.1 + 0.3 * env.x + 0.3 * band, t) * 0.5;
    let star_col = mix(vec3<f32>(0.85, 0.9, 1.0), main, 0.15);
    col = col + star_col * stars * (0.7 + 0.5 * g.energy.w) * smoothstep(horizon, horizon + 0.25, p.y);

    // 月
    let md = length(p - light.xy);
    let moon = smoothstep(light.z, light.z * 0.92, md);
    let crater = fbm((p - light.xy) * 18.0 + seed * 4.0, 3);
    col = mix(col, vec3<f32>(0.92, 0.9, 0.82) * (0.8 + 0.25 * crater), moon * light.w);
    col = col + vec3<f32>(0.6, 0.65, 0.8) * exp(-md * 3.5) * 0.25 * light.w;

    // 雲
    let cl = fbm(vec2<f32>(p.x * 0.9 + t * 0.02 * (0.5 + env.w) + seed * 3.0, p.y * 2.2), 5);
    let clouds = smoothstep(0.5 - 0.25 * env.y, 0.9, cl) * env.y * smoothstep(1.0, -0.2, p.y);
    col = mix(col, low * 0.6 + vec3<f32>(0.03, 0.03, 0.05), clouds * 0.75);
    col = col + vec3<f32>(0.5, 0.55, 0.7) * clouds * exp(-md * 2.0) * 0.3 * light.w;

    // 流れ星 (オンセットのたびに)
    let sid = floor(t * 0.35 + seed * 10.0);
    let sp = fract(t * 0.35 + seed * 10.0);
    let s0 = vec2<f32>(hash1(sid) * 2.4 - 1.2, 0.4 + 0.5 * hash1(sid + 3.0));
    let sdir = normalize(vec2<f32>(-0.8, -0.45));
    let head = s0 + sdir * sp * 1.6;
    let rel = p - head;
    let along_s = dot(rel, -sdir);
    let perp = abs(dot(rel, vec2<f32>(-sdir.y, sdir.x)));
    let trail = smoothstep(0.004, 0.0, perp) * smoothstep(0.35, 0.0, along_s) * step(0.0, along_s);
    let show = step(hash1(sid + 7.0), 0.35 + 0.5 * g.energy.x) * smoothstep(0.0, 0.1, sp) * smoothstep(1.0, 0.7, sp);
    col = col + mix(vec3<f32>(1.0), accent, 0.3) * trail * show * 1.2;

    // 丘の稜線 (ワイヤー風の光るふち)
    let hill = horizon + 0.12 * ridge1(p.x * 1.6 + seed * 30.0 + cam.z * 0.1, 4) - 0.05;
    if (p.y < hill) {
        col = vec3<f32>(0.003, 0.004, 0.01) + g.col_bg.rgb * 0.15;
    }
    col = col + mix(main, accent, 0.5) * smoothstep(0.006, 0.0, abs(p.y - hill)) * (0.25 + 0.4 * g.energy.x);
    return col;
}

// ───────────────────────── 3: 森林 ─────────────────────────

fn forest(p0: vec2<f32>, env: vec4<f32>, seed: f32, t: f32, light: vec4<f32>) -> vec3<f32> {
    let cam = camera(t);
    let p = p0 + cam.xy;
    let main = palette_main();
    let accent = palette_accent();
    let sky = mix(vec3<f32>(0.10, 0.20, 0.13), main * 0.3, 0.25);
    let dark = vec3<f32>(0.004, 0.012, 0.008) + g.col_bg.rgb * 0.25;
    let mist_col = mix(vec3<f32>(0.14, 0.26, 0.18), main * 0.4, 0.2);
    var col = mix(sky * 0.5, sky * 1.2, smoothstep(-0.6, 1.0, p.y));

    // 奥の光 (光源のまわりが明るく抜ける)
    let ld = length(p - light.xy);
    col = col + mix(vec3<f32>(1.0, 0.92, 0.7), main, 0.2) * exp(-ld * 1.4) * (0.25 + 0.45 * env.z);

    // 幹 (遠 → 近の 4 層)。上に行くほど細く、近いほど暗いシルエットになる
    for (var i = 0; i < 4; i = i + 1) {
        let l = f32(i);
        let sc = 1.3 + l * 1.1;
        let sway = sin(t * 0.6 + l) * 0.015 * env.w * (p.y + 1.0);
        let x = (p.x + sway) * sc + seed * 40.0 + l * 9.1 + cam.x * (1.0 + l) + cam.z * 0.2 * (l + 1.0);
        let id = floor(x);
        let fx = fract(x) - 0.5;
        let present = step(0.55 - 0.3 * env.x, hash2(vec2<f32>(id, l + seed)));
        let ground = -0.62 - l * 0.07;
        let hgt = clamp((p.y - ground) / 1.8, 0.0, 1.0);
        let wid = (0.035 + 0.06 * hash2(vec2<f32>(id, 3.3))) * (1.0 - 0.45 * hgt) * (1.0 + 0.25 * smoothstep(0.08, 0.0, p.y - ground));
        let off = (hash2(vec2<f32>(id, 1.1)) - 0.5) * 0.5 + sin(p.y * 2.0 + id) * 0.02;
        let trunk = smoothstep(wid, wid * 0.75, abs(fx - off)) * present * step(ground, p.y);
        let near = l / 3.0;
        let tshade = mix(mix(mist_col, sky, 0.3) * 0.85, dark * 0.5, clamp(near * 1.1 + 0.1, 0.0, 1.0));
        col = mix(col, tshade, trunk);
        // 幹のふちの光 (光源側だけ)
        let side = select(-1.0, 1.0, light.x > p.x);
        let rim = smoothstep(0.25 * wid, 0.0, abs(fx - off - side * wid * 0.8)) * present * step(ground, p.y);
        col = col + mix(vec3<f32>(1.0, 0.88, 0.55), main, 0.3) * rim * 0.25 * env.z * (0.4 + 0.6 * near) * exp(-ld * 0.6);
        // 枝 (斜めの細い線)
        let bf = fract(p.y * 3.0 + hash2(vec2<f32>(id, 7.0)));
        let branch = smoothstep(0.02, 0.0, abs((fx - off) * side * 1.5 - (bf - 0.2))) * step(bf, 0.6) * present * step(0.6, hash2(vec2<f32>(id, floor(p.y * 3.0)))) * step(0.0, p.y);
        col = mix(col, tshade, branch * 0.8);
        // 層の間の朝霧
        col = mix(col, mist_col, env.y * 0.1 * (3.0 - l) * smoothstep(0.5, -0.7, p.y));
    }
    // 樹冠 (上の暗い葉のかたまり、すき間から光)
    let canopy = fbm(vec2<f32>(p.x * 2.5 + seed * 7.0 + sin(t * 0.3) * 0.05 * env.w, p.y * 3.0), 5);
    let cmask = smoothstep(0.25, 0.75, p.y + canopy * 0.6 - 0.1);
    col = mix(col, dark * 1.2, cmask * 0.9);
    // 木漏れ日 (光源からの光の筋)
    let rel = p - light.xy;
    let ang = atan2(rel.x, -rel.y);
    let rays = smoothstep(0.5, 0.85, fbm(vec2<f32>(ang * 7.0 + seed * 3.0, t * 0.05), 3));
    let ray_mask = smoothstep(2.4, 0.2, length(rel)) * (1.0 - cmask * 0.7);
    col = col + mix(vec3<f32>(1.0, 0.92, 0.65), main, 0.25) * rays * ray_mask * (0.12 + 0.4 * env.z) * (0.8 + 0.4 * g.energy.x);
    // 地面の草
    let gl = -0.72 + 0.04 * ridge1(p.x * 6.0 + seed * 11.0, 3);
    let grass = smoothstep(0.0, 0.015, gl - p.y);
    col = mix(col, dark * 0.8, grass);
    let blades = smoothstep(0.02, 0.0, abs(fract(p.x * 60.0 + sin(t + p.x * 3.0) * 0.3 * env.w) - 0.5)) * smoothstep(gl + 0.06, gl, p.y) * step(gl - 0.02, p.y);
    col = col + main * blades * 0.08;
    // 蛍
    for (var i = 0; i < 2; i = i + 1) {
        let l = f32(i);
        let q = p * (4.0 + l * 3.0) + vec2<f32>(sin(t * 0.3 + l) * 0.6, t * 0.1);
        let cid = floor(q);
        let f = fract(q) - 0.5;
        let h = hash2(cid + seed + l);
        if (h < 0.08 + 0.2 * env.x) {
            let o = vec2<f32>(sin(t * (0.7 + h) + h * 30.0), cos(t * (0.5 + h) + h * 20.0)) * 0.3;
            let d = length(f - o);
            let pulse = pow(0.5 + 0.5 * sin(t * (1.5 + h * 2.0) + h * 50.0), 3.0) * (0.6 + 0.8 * g.beat.y);
            col = col + mix(vec3<f32>(0.75, 1.0, 0.45), accent, 0.3) * glow_dot(d, 0.04) * pulse * 0.6 * smoothstep(0.5, -0.4, p.y);
        }
    }
    return col;
}

// ───────────────────────── 4: 山岳 ─────────────────────────

fn mountain(p0: vec2<f32>, env: vec4<f32>, seed: f32, t: f32, light: vec4<f32>) -> vec3<f32> {
    let cam = camera(t);
    let p = p0 + cam.xy;
    let main = palette_main();
    let accent = palette_accent();
    let dawn = mix(vec3<f32>(1.0, 0.55, 0.35), accent, 0.3);
    let top = vec3<f32>(0.02, 0.03, 0.08) + g.col_bg.rgb * 0.5;
    var col = mix(dawn * (0.25 + 0.5 * env.z), top, smoothstep(-0.3, 1.0, p.y));
    // 太陽 (光源)
    let sd = length(p - light.xy);
    col = col + dawn * exp(-sd * 4.0) * 0.6 * light.w + vec3<f32>(1.0, 0.9, 0.75) * smoothstep(light.z, light.z * 0.9, sd) * light.w;
    // 高い雲
    let hc = fbm(vec2<f32>(p.x * 1.2 + t * 0.03 * (0.4 + env.w), p.y * 4.0 + seed * 5.0), 4);
    col = col + dawn * smoothstep(0.55, 0.85, hc) * smoothstep(0.0, 0.7, p.y) * 0.25 * env.z;

    // 稜線 (遠 → 近の 4 層)。遠いほど空の色に溶ける (空気遠近法)
    for (var i = 0; i < 4; i = i + 1) {
        let l = f32(i);
        let base = 0.15 - l * 0.22;
        let amp = 0.45 - l * 0.06;
        let x = p.x * (0.8 + l * 0.45) + seed * 20.0 + l * 5.3 + cam.x * (0.5 + l) + cam.z * 0.05 * (l + 1.0);
        let ridge = base + amp * ridge1(x, 6) - amp * 0.4;
        let haze = clamp(1.0 - l * 0.28, 0.0, 1.0);
        let rock = mix(vec3<f32>(0.006, 0.008, 0.018), mix(top * 2.6, dawn * 0.3, 0.35), haze * 0.7);
        if (p.y < ridge) {
            var c = rock;
            // 雪の頂
            // 雪の頂 (高い峰の上のほうだけ。斜面に沿ってまだらに残る)
            let r = (ridge - base) / amp + 0.4;
            let peak = smoothstep(0.62 - 0.12 * env.x, 0.8, r);
            let streak = noise(vec2<f32>(x * 9.0, p.y * 30.0));
            let snow = smoothstep(ridge - 0.12, ridge - 0.005, p.y + streak * 0.05) * peak;
            c = mix(c, mix(vec3<f32>(0.7, 0.74, 0.82), dawn, 0.3) * (0.35 + 0.35 * haze), snow * (0.3 + 0.5 * env.x));
            col = c;
        }
        // 稜線の光 (ワイヤー風)
        col = col + mix(dawn, main, 0.4 + 0.15 * l) * smoothstep(0.006, 0.0, abs(p.y - ridge)) * (0.15 + 0.3 * env.z) * haze;
        // 層の間の雲海
        if (i < 3) {
            let sea_y = ridge - 0.12;
            let cl = fbm(vec2<f32>(p.x * 2.0 + t * 0.05 * (0.4 + env.w) + l * 3.0, p.y * 6.0), 4);
            let sea = smoothstep(sea_y + 0.14, sea_y - 0.12, p.y + (cl - 0.5) * 0.25) * env.y * smoothstep(sea_y - 0.35, sea_y - 0.05, p.y) * smoothstep(0.3, 0.7, cl + 0.2);
            col = mix(col, mix(vec3<f32>(0.5, 0.5, 0.6), dawn, 0.4) * (0.35 + 0.4 * env.z) * haze, sea * 0.38);
        }
    }
    // 舞う雪
    let q = p * 10.0 + vec2<f32>(t * 0.3 * (0.4 + env.w), t * 0.6);
    let cid = floor(q);
    let f = fract(q) - 0.5;
    if (hash2(cid + seed) < 0.12 * env.x) {
        col = col + vec3<f32>(0.85, 0.9, 1.0) * glow_dot(length(f), 0.04) * 0.25;
    }
    return col;
}

// ───────────────────────── 5: 夕景 ─────────────────────────

fn sunset(p0: vec2<f32>, env: vec4<f32>, seed: f32, t: f32, light: vec4<f32>) -> vec3<f32> {
    let cam = camera(t);
    let p = p0 + cam.xy;
    let main = palette_main();
    let accent = palette_accent();
    let horizon = -0.18;
    let sun_col = mix(vec3<f32>(1.0, 0.55, 0.2), accent, 0.25);
    let mid_col = mix(vec3<f32>(0.85, 0.25, 0.35), main, 0.3);
    let high_col = vec3<f32>(0.05, 0.05, 0.16) + g.col_bg.rgb * 0.5;
    let dy = p.y - horizon;
    var col = mix(sun_col * (0.6 + 0.5 * env.z), mid_col * 0.6, smoothstep(0.0, 0.45, dy));
    col = mix(col, high_col, smoothstep(0.35, 1.2, dy));

    // 太陽
    let sd = length((p - light.xy) * vec2<f32>(1.0, 1.0));
    let disc = smoothstep(light.z, light.z * 0.94, sd) * step(horizon, p.y);
    col = col + sun_col * exp(-sd * 2.5) * 0.7 * light.w;
    col = mix(col, vec3<f32>(1.0, 0.85, 0.6) * 1.6, disc * light.w);

    // 横に流れる雲 (下から照らされる)
    let cx = p.x * 0.7 + t * 0.015 * (0.4 + env.w) + seed * 13.0;
    let cl = fbm(vec2<f32>(cx, dy * 5.0), 5);
    let clouds = smoothstep(0.62 - 0.25 * env.x, 0.85, cl) * smoothstep(0.02, 0.15, dy) * smoothstep(1.2, 0.3, dy);
    let lit = mix(mid_col * 0.5, sun_col * 1.4, exp(-length(p - light.xy) * 1.2));
    col = mix(col, lit, clouds * 0.8);
    // 霞
    col = mix(col, mix(sun_col, mid_col, 0.5) * 0.5, env.y * 0.3 * exp(-abs(dy) * 6.0));

    // 地平線の街の影 + 水面
    let sky_x = p.x * 6.0 + seed * 30.0;
    let bh = 0.012 + 0.05 * pow(hash2(vec2<f32>(floor(sky_x), seed)), 2.0) * step(0.4, hash2(vec2<f32>(floor(sky_x * 0.3), 2.0)));
    if (dy >= 0.0 && dy < bh) {
        col = vec3<f32>(0.03, 0.015, 0.03) + mid_col * 0.05;
    }
    if (dy < 0.0) {
        // 水面: 空の色を上下反転して映し、太陽の光の道が細かくきらめく
        let depth = 0.2 / (-dy + 0.02);
        let wv = noise(vec2<f32>(p.x * 3.0, depth * 3.0 - t * 0.6));
        let refl_dy = -dy * (1.0 + 0.3 * (wv - 0.5));
        var water = mix(sun_col * (0.5 + 0.4 * env.z), mid_col * 0.5, smoothstep(0.0, 0.45, refl_dy));
        water = mix(water, high_col, smoothstep(0.35, 1.2, refl_dy)) * 0.75;
        let rows = fract(depth * 4.0 - t * 0.5 + wv * 2.0);
        let glint = smoothstep(0.08, 0.0, abs(rows - 0.5)) * noise(vec2<f32>(p.x * 40.0, depth * 9.0 - t * 2.0));
        let path = exp(-abs(p.x - light.x) * (2.5 + 6.0 * (-dy)));
        water = water + vec3<f32>(1.0, 0.8, 0.5) * (glint * 1.6 + 0.25) * path * (0.6 + 0.6 * g.energy.x) * light.w;
        col = water;
    }
    // 鳥 (遠くを横切る線)
    let bx = fract(p.x * 0.25 - t * 0.02 + seed) * 4.0 - 2.0;
    let by = p.y - 0.35 - 0.1 * sin(seed * 9.0);
    let wing = abs(by - abs(bx * 0.6) * 0.15 - 0.01 * sin(t * 6.0));
    col = mix(col, vec3<f32>(0.02, 0.01, 0.02), smoothstep(0.004, 0.0, wing) * step(abs(bx), 0.06) * 0.8);
    return col;
}

// ───────────────────────── 6: スキャン都市 ─────────────────────────
// 街そのものは 3D 線画パス (city.wgsl) が描く。ここは夜の底の暗い背景だけ

fn scan_backdrop(p: vec2<f32>, env: vec4<f32>, seed: f32, t: f32) -> vec3<f32> {
    let r = length(p * vec2<f32>(0.6, 1.0));
    var col = vec3<f32>(0.012, 0.016, 0.026) * (1.2 - 0.5 * r);
    // ごく弱いノイズの揺らぎ (受信中のモニタのような)
    let n = noise(vec2<f32>(p.x * 3.0 + seed * 10.0, p.y * 3.0 - t * 0.05));
    col = col + vec3<f32>(0.01, 0.014, 0.022) * n * (0.5 + env.y);
    return max(col, vec3<f32>(0.0));
}

fn render_scene(id: f32, p: vec2<f32>, env: vec4<f32>, seed: f32, t: f32, light: vec4<f32>) -> vec3<f32> {
    if (id < 0.5) {
        return rainy_city(p, env, seed, t);
    } else if (id < 1.5) {
        return deep_ocean(p, env, seed, t, light);
    } else if (id < 2.5) {
        return night_sky(p, env, seed, t, light);
    } else if (id < 3.5) {
        return forest(p, env, seed, t, light);
    } else if (id < 4.5) {
        return mountain(p, env, seed, t, light);
    } else if (id < 5.5) {
        return sunset(p, env, seed, t, light);
    } else if (id < 6.5) {
        return scan_backdrop(p, env, seed, t);
    }
    // abstract_void: 情景なし (抽象レイヤーだけが残る)
    return vec3<f32>(0.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let res = g.res_time.xy;
    let aspect = res.x / max(res.y, 1.0);
    let p = vec2<f32>((in.uv.x - 0.5) * aspect * 2.0, (0.5 - in.uv.y) * 2.0);
    let t = g.res_time.z;
    let k = s.ids.z;
    var col = vec3<f32>(0.0);
    if (k < 0.999) {
        col = render_scene(s.ids.x, p, s.env_a, s.seeds.x, t, s.light_a) * (1.0 - k);
    }
    if (k > 0.001) {
        col = col + render_scene(s.ids.y, p, s.env_b, s.seeds.y, t, s.light_b) * k;
    }
    // ブレイクでは情景も静まり、ドロップでは一瞬明るく
    let brk = g.mood.z;
    col = col * (1.0 - 0.3 * brk) * (1.0 + 0.35 * g.feel.w);
    return vec4<f32>(max(col, vec3<f32>(0.0)), 1.0);
}
