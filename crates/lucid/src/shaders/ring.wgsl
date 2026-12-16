// 背景の円形リング (Abstract Layer)。型 0 (鏡像スペクトル) は background.wgsl が描き、
// ここでは型 1〜5 を描く。曲の山場で型が変わるときは 2 つを混ぜる。
//
// 1 = 二重反転, 2 = 波形サークル, 3 = 粒子リング, 4 = 日食コロナ, 5 = 幾何学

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

struct SceneU {
    ids: vec4<f32>,
    env_a: vec4<f32>,
    env_b: vec4<f32>,
    seeds: vec4<f32>,
    light_a: vec4<f32>,
    light_b: vec4<f32>,
    grade: vec4<f32>,
    misc: vec4<f32>,
    atmo: vec4<f32>,
    fog_col: vec4<f32>,
    // リング: 型 a, 型 b, 混ぜ具合, 強さ
    ring: vec4<f32>,
    // 前景: 型, 強さ, 種, コードの色相
    fg: vec4<f32>,
    // 主旋律の高さ 32 点 ([8] が現在)
    melody: array<vec4<f32>, 8>,
    // 音量の履歴 32 点 ([0] が現在、0.125 秒ごとに過去へ)
    hist: array<vec4<f32>, 8>,
    // 直近の強拍: 経過秒, 強さ, 位置の種 x, y
    drops: array<vec4<f32>, 6>,
};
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

fn band(i: i32) -> f32 {
    let j = clamp(i, 0, 63);
    return g.spectrum[j / 4][j % 4];
}

fn sample_spec(u: f32) -> f32 {
    let bi = clamp(u, 0.0, 1.0) * 63.0;
    let i0 = i32(floor(bi));
    return mix(band(i0), band(min(i0 + 1, 63)), fract(bi));
}

fn hue_rotate(c: vec3<f32>, a: f32) -> vec3<f32> {
    let k = vec3<f32>(0.57735);
    let cs = cos(a);
    return max(c * cs + cross(k, c) * sin(a) + k * dot(k, c) * (1.0 - cs), vec3<f32>(0.0));
}

// 細い線: 距離 d、半幅 w の光る線 (芯 + にじみ)
fn neon(d: f32, w: f32) -> f32 {
    return smoothstep(w, w * 0.3, abs(d)) + 0.3 * w / (abs(d) + w);
}

fn screen_p(uv: vec2<f32>) -> vec2<f32> {
    let res = g.res_time.xy;
    let aspect = res.x / max(res.y, 1.0);
    return vec2<f32>((uv.x - 0.5) * aspect * 2.0, (0.5 - uv.y) * 2.0);
}

const TAU: f32 = 6.2831853;

fn ring_twin(p: vec2<f32>, r: f32, ang: f32, t: f32, main: vec3<f32>, accent: vec3<f32>) -> vec3<f32> {
    let low = g.energy.y;
    // 小節内の位相 (毎小節 0 に戻る) を足すと小節頭で巻き戻って飛ぶので、累積した加速ぶんを使う
    let rot = t * 0.35 + s.atmo.w;
    let a_in = fract((ang + rot) / TAU);
    let a_out = fract((ang - rot * 1.7) / TAU);
    let bass = sample_spec(abs(a_in * 2.0 - 1.0) * 0.35);
    let arcs = step(fract(a_in * 8.0), 0.78);
    let r_in = 0.31 + 0.03 * bass + 0.025 * g.beat.y + 0.04 * g.feel.z;
    let inner = neon(r - r_in, 0.008 + 0.022 * bass) * arcs * (0.6 + bass + 0.5 * low);
    let treble = sample_spec(0.45 + abs(a_out * 2.0 - 1.0) * 0.55);
    let tick = step(abs(fract(a_out * 120.0) - 0.5), 0.18);
    let r_out = 0.56 + 0.02 * g.beat.y;
    let outer = step(r_out, r) * step(r, r_out + 0.03 + 0.14 * treble * (0.6 + g.energy.x)) * tick;
    let mid = neon(r - 0.45, 0.003) * step(fract(a_out * 3.0), 0.6);
    return accent * inner * 0.9 + main * outer * (0.5 + 0.8 * treble) + mix(main, vec3<f32>(1.0), 0.5) * mid * 0.5;
}

fn ring_wave(p: vec2<f32>, r: f32, ang: f32, t: f32, main: vec3<f32>, accent: vec3<f32>) -> vec3<f32> {
    var col = vec3<f32>(0.0);
    for (var k = 0; k < 4; k = k + 1) {
        let kf = f32(k);
        let ph = t * 1.4 - kf * 0.35;
        let sp = sample_spec(abs(fract((ang + kf * 0.2) / TAU) * 2.0 - 1.0));
        let wave = (0.05 * sin(ang * 7.0 + ph) * (0.4 + sp) + 0.03 * sin(ang * 13.0 - ph * 1.7) * g.energy.z) * (1.0 + 0.4 * kf);
        let rr = 0.4 + kf * (0.045 + 0.03 * g.beat.y) + wave + 0.05 * g.feel.z;
        let al = 1.0 / (1.0 + kf * 1.4);
        let c = mix(main, accent, 0.5 + 0.5 * sin(ang + t * 0.3 + kf));
        col = col + c * neon(r - rr, 0.005 + 0.002 * kf) * al * (0.6 + 0.8 * g.cyber.z + 0.4 * g.energy.x);
    }
    return col;
}

fn ring_dots(p: vec2<f32>, r: f32, ang: f32, t: f32, main: vec3<f32>, accent: vec3<f32>) -> vec3<f32> {
    var col = vec3<f32>(0.0);
    for (var k = 0; k < 5; k = k + 1) {
        let kf = f32(k);
        let rr = 0.3 + kf * 0.075 + 0.02 * g.beat.y * (1.0 - kf * 0.15);
        let n = 36.0 + kf * 18.0;
        let a = fract(ang / TAU + kf * 0.013 + t * 0.01 * (select(-1.0, 1.0, k % 2 == 0))) * n;
        let cell = floor(a);
        let fa = (a - cell - 0.5) * (TAU * rr / n);
        let sp = sample_spec(abs(((cell + 0.5) / n) * 2.0 - 1.0) * (0.3 + 0.15 * kf));
        let size = 0.004 + 0.012 * sp * (1.0 - kf * 0.12) * (0.6 + g.energy.x);
        let d = length(vec2<f32>(fa, r - rr - 0.03 * sp));
        let dot = smoothstep(size, size * 0.3, d) + 0.25 * size / (d + size);
        col = col + mix(main, accent, kf / 4.0) * dot * (0.6 + sp);
    }
    return col;
}

fn ring_corona(p: vec2<f32>, r: f32, ang: f32, t: f32, main: vec3<f32>, accent: vec3<f32>) -> vec4<f32> {
    // 戻り値の w は、背後を暗くする円盤の濃さ
    let a01 = fract(ang / TAU + 0.25);
    let sp = sample_spec(1.0 - abs(a01 * 2.0 - 1.0));
    let disc_r = 0.29 + 0.015 * g.beat.y;
    let open = 0.25 + 0.6 * g.energy.x + 0.6 * g.feel.z + 0.8 * g.feel.w;
    let ray = smoothstep(0.14, 0.0, abs(fract(a01 * 96.0 + t * 0.05) - 0.5));
    let rl = disc_r + 0.04 + 0.35 * sp * open;
    let rays = ray * step(disc_r, r) * step(r, rl) * (1.0 - (r - disc_r) / max(rl - disc_r, 1e-3));
    let corona = exp(-abs(r - disc_r - 0.004) * (32.0 - 10.0 * g.energy.x)) * (1.2 + 0.8 * g.beat.y);
    let col = mix(vec3<f32>(1.0), accent, 0.25) * corona + mix(main, accent, sp) * rays * (0.6 + sp);
    let disc = smoothstep(disc_r, disc_r - 0.01, r);
    return vec4<f32>(col, disc);
}

fn ring_geo(p: vec2<f32>, r: f32, ang: f32, t: f32, main: vec3<f32>, accent: vec3<f32>) -> vec3<f32> {
    var col = vec3<f32>(0.0);
    let chord = g.mood.w;
    for (var k = 0; k < 4; k = k + 1) {
        let kf = f32(k);
        var n = 6.0;
        if (k == 2) {
            n = 3.0;
        } else if (k == 3) {
            n = 12.0;
        }
        let rr = 0.32 + kf * 0.1 + 0.02 * g.beat.y;
        let rot = chord * (1.0 + kf * 0.5) + t * 0.05 * (select(-1.0, 1.0, k % 2 == 0)) + kf * 0.52;
        let seg = TAU / n;
        let th = ((ang - rot) % seg + seg) % seg - seg * 0.5;
        let poly = r * cos(th) / cos(3.14159265 / n);
        let sp = sample_spec(kf * 0.25);
        let edge = neon(poly - rr - 0.03 * sp, 0.004);
        let vtx = exp(-abs(r - rr / cos(3.14159265 / n)) * 90.0) * smoothstep(0.05, 0.0, abs(th) * r) * (0.6 + 1.6 * g.beat.y);
        col = col + mix(main, accent, kf / 3.0) * (edge * (1.0 - 0.15 * kf) + vtx);
    }
    return col;
}

fn hist_at(x: f32) -> f32 {
    let u = clamp(x, 0.0, 1.0) * 31.0;
    let i = i32(floor(u));
    let j = min(i + 1, 31);
    return mix(s.hist[i / 4][i % 4], s.hist[j / 4][j % 4], fract(u));
}

// 年輪: 中心が「いま」、外へ行くほど 4 秒前までの音量。大きな音ほど輪が太く明るく、刻みが揺れる
fn ring_tree(p: vec2<f32>, r: f32, ang: f32, t: f32, main: vec3<f32>, accent: vec3<f32>) -> vec3<f32> {
    let r0 = 0.14;
    let r1 = 0.62;
    if (r < r0 - 0.03 || r > r1 + 0.06) {
        return vec3<f32>(0.0);
    }
    let x = (r - r0) / (r1 - r0);
    // 年輪のゆらぎ: 角度方向の低周波ノイズ (外ほど大きい)
    let wob = 0.012 * x * (sin(ang * 3.0 + t * 0.15) + 0.6 * sin(ang * 7.0 - t * 0.11 + 1.3));
    let xx = (r + wob - r0) / (r1 - r0);
    // 曲の中の相対的な大きさで太さを決める (平均より大きい所が目立つ)
    var avg = 0.0;
    for (var i = 0; i < 32; i = i + 1) {
        avg = avg + s.hist[i / 4][i % 4];
    }
    avg = avg / 32.0;
    let e = clamp(0.35 + (hist_at(xx) - avg) * 3.0, 0.0, 1.0);
    // 32 本の輪 (0.125 秒ごと)。音量が大きいほど太い
    let lines = xx * 31.0;
    let d = abs(fract(lines) - 0.5) / 31.0 * (r1 - r0);
    let w = 0.0012 + 0.0045 * e;
    var col = mix(accent, main, clamp(xx, 0.0, 1.0)) * neon(d, w) * (0.1 + 1.1 * e * e) * (1.0 - 0.55 * clamp(xx, 0.0, 1.0));
    // いまの輪 (最内周) は拍で光る
    col = col + mix(vec3<f32>(1.0), accent, 0.35) * neon(r - r0 + 0.01 * g.beat.y, 0.003) * (0.6 + 1.5 * g.beat.y);
    // 外周の樹皮: スペクトルで細かく刻む
    let a01 = ang / TAU + 0.5;
    let bark = sample_spec(abs(fract(a01 * 2.0) * 2.0 - 1.0));
    col = col + main * neon(r - r1 - 0.025 * bark, 0.002) * (0.4 + bark);
    return col * smoothstep(-0.03, 0.02, r - r0 + 0.03);
}

fn ring_style(id: f32, p: vec2<f32>, r: f32, ang: f32, t: f32, main: vec3<f32>, accent: vec3<f32>) -> vec4<f32> {
    if (id < 0.5) {
        return vec4<f32>(0.0);
    } else if (id < 1.5) {
        return vec4<f32>(ring_twin(p, r, ang, t, main, accent), 0.0);
    } else if (id < 2.5) {
        return vec4<f32>(ring_wave(p, r, ang, t, main, accent), 0.0);
    } else if (id < 3.5) {
        return vec4<f32>(ring_dots(p, r, ang, t, main, accent), 0.0);
    } else if (id < 4.5) {
        return ring_corona(p, r, ang, t, main, accent);
    } else if (id < 5.5) {
        return vec4<f32>(ring_geo(p, r, ang, t, main, accent), 0.0);
    }
    return vec4<f32>(ring_tree(p, r, ang, t, main, accent), 0.0);
}

// 出力: rgb は加算、a は背後を暗くする量 (日食の円盤)。ブレンドは src + dst × (1 - a)
@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if (s.ring.w < 0.01) {
        return vec4<f32>(0.0);
    }
    let p = screen_p(in.uv) - vec2<f32>(0.0, 0.14);
    let r = length(p);
    let ang = atan2(p.y, p.x);
    let t = g.res_time.z;
    let hue = g.mood.w;
    let main = hue_rotate(g.col_main.rgb, hue);
    let accent = hue_rotate(g.col_accent.rgb, hue * 1.35);
    let k = s.ring.z;
    var c = vec4<f32>(0.0);
    if (k < 0.999) {
        c = c + ring_style(s.ring.x, p, r, ang, t, main, accent) * (1.0 - k);
    }
    if (k > 0.001) {
        c = c + ring_style(s.ring.y, p, r, ang, t, main, accent) * k;
    }
    // 情景があるときは抽象背景と同じくらいに抑える (ただし消えすぎない)
    let keep = max(s.misc.x, 0.45);
    let brk = g.mood.z;
    let amt = s.ring.w * keep * (1.0 - 0.6 * brk) * g.misc.x;
    return vec4<f32>(c.rgb * amt, clamp(c.a * 0.85 * s.ring.w, 0.0, 1.0));
}
