// 前景 (ワイヤーの代わりに選べる表現)。加算で最前面に重ねる。
// 1 = 光の帯 (主旋律), 3 = 前ボケ, 4 = 万華鏡, 5 = 墨流し, 6 = 波紋, 7 = 光跡。0 (ワイヤー) と 2 (星座) はワイヤーの線画で描く。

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

fn melody_at(i: i32) -> f32 {
    let j = clamp(i, 0, 31);
    return s.melody[j / 4][j % 4];
}

fn melody(u: f32) -> f32 {
    let x = clamp(u, 0.0, 1.0) * 31.0;
    let i = i32(floor(x));
    let f = fract(x);
    // なめらかにつなぐ (Catmull-Rom)
    let p0 = melody_at(i - 1);
    let p1 = melody_at(i);
    let p2 = melody_at(i + 1);
    let p3 = melody_at(i + 2);
    let f2 = f * f;
    let f3 = f2 * f;
    return 0.5 * ((2.0 * p1) + (-p0 + p2) * f + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * f2 + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * f3);
}

// 光の帯: 左端が 2 秒前、左から 1/4 が「いま」、右が先の主旋律
fn ribbons(p: vec2<f32>, aspect: f32, t: f32, main: vec3<f32>, accent: vec3<f32>) -> vec3<f32> {
    let u = (p.x / aspect) * 0.5 + 0.5;
    var col = vec3<f32>(0.0);
    let vocal = g.cyber.z;
    let energy = g.energy.x;
    for (var k = 0; k < 5; k = k + 1) {
        let kf = f32(k);
        let lag = kf * 0.012;
        let m = melody(u - lag);
        let y = (m - 0.5) * 1.3 + (kf - 2.0) * (0.035 + 0.05 * g.feel.z) + 0.05 * sin(p.x * (2.0 + kf) + t * (0.8 + 0.2 * kf) + kf);
        let w = (0.004 + 0.008 * vocal) * (1.0 - kf * 0.12) * smoothstep(0.0, 0.08, u) * smoothstep(1.0, 0.85, u);
        let d = p.y - y;
        let line = smoothstep(w, w * 0.2, abs(d)) + 0.35 * w / (abs(d) + w);
        let c = mix(main, accent, kf / 4.0 + 0.2 * sin(u * 6.0 + t));
        col = col + c * line * (1.0 - kf * 0.13) * (0.5 + 0.9 * vocal + 0.4 * energy + 0.5 * g.beat.y * (1.0 - kf * 0.2));
    }
    // 「いま」の位置で光る点
    let now_u = 8.0 / 31.0;
    let now = vec2<f32>((now_u * 2.0 - 1.0) * aspect, (melody(now_u) - 0.5) * 1.3);
    let d = length(p - now);
    col = col + mix(vec3<f32>(1.0), accent, 0.3) * (0.02 / (d + 0.02)) * smoothstep(0.4, 0.0, d) * (0.6 + 1.2 * g.beat.y);
    return col;
}

// 前ボケ: 手前を漂うぼけた光の玉 (3 層の奥行き)
fn bokeh(p: vec2<f32>, t: f32, main: vec3<f32>, accent: vec3<f32>, seed: f32) -> vec3<f32> {
    var col = vec3<f32>(0.0);
    for (var k = 0; k < 3; k = k + 1) {
        let kf = f32(k);
        let sc = 1.4 + kf * 0.9;
        let drift = vec2<f32>(t * (0.02 + 0.015 * kf), t * (0.012 + 0.01 * kf));
        let q = p * sc + drift + kf * 3.7 + seed * 13.0;
        let cid = floor(q);
        let f = fract(q) - 0.5;
        let h = hash2(cid + kf * 7.1);
        if (h < 0.45) {
            let o = (vec2<f32>(hash2(cid + 2.3), hash2(cid + 5.9)) - 0.5) * 0.5;
            let rad = (0.16 + 0.22 * hash2(cid + 9.1)) * (1.0 - kf * 0.2);
            let d = length(f - o);
            let disc = smoothstep(rad, rad - 0.03, d);
            let rim = smoothstep(0.04, 0.0, abs(d - rad + 0.02)) * 0.6;
            let warm = vec3<f32>(1.0, 0.75, 0.45);
            var c = main;
            let pick = hash2(cid + 4.4);
            if (pick > 0.66) {
                c = warm;
            } else if (pick > 0.33) {
                c = accent;
            }
            let blink = 0.55 + 0.45 * sin(t * (0.6 + h) + h * 40.0) + 0.5 * g.beat.y * step(0.7, h);
            col = col + c * (disc * (0.1 + 0.08 * pow(d / rad, 3.0)) + rim * 0.08) * blink * (0.6 + 0.3 * kf);
        }
    }
    return col * (0.7 + 0.6 * g.energy.x);
}

// 光の万華鏡: 8 回対称に折り返した光の模様
fn kaleido(p: vec2<f32>, t: f32, main: vec3<f32>, accent: vec3<f32>) -> vec3<f32> {
    let r = length(p);
    if (r > 0.95) {
        return vec3<f32>(0.0);
    }
    let n = 8.0;
    let seg = TAU / n;
    var ang = atan2(p.y, p.x) + t * 0.08 + g.mood.w * 0.6;
    ang = ((ang % seg) + seg) % seg;
    ang = min(ang, seg - ang);
    let q = vec2<f32>(cos(ang), sin(ang)) * r * (1.0 - 0.06 * g.beat.y);
    var col = vec3<f32>(0.0);
    for (var k = 0; k < 6; k = k + 1) {
        let kf = f32(k);
        let sp = sample_spec(kf / 6.0);
        let c0 = vec2<f32>(0.12 + 0.09 * kf + 0.03 * sin(t * 0.5 + kf), 0.02 + 0.015 * kf * (1.0 + sin(t * 0.3 + kf)));
        let rad = 0.045 + 0.018 * kf + 0.03 * sp;
        let d = length(q - c0) - rad;
        col = col + mix(main, accent, kf / 5.0) * (smoothstep(0.005, 0.0012, abs(d)) + 0.15 * 0.005 / (abs(d) + 0.005)) * (0.5 + sp);
    }
    // 放射状の細い線と外周
    let spoke = smoothstep(0.004, 0.0, abs(q.y - q.x * 0.18)) * step(r, 0.7);
    col = col + main * spoke * 0.25 + mix(main, accent, 0.5) * smoothstep(0.004, 0.0, abs(r - 0.8 - 0.02 * g.beat.y)) * 0.6;
    return col * (0.7 + 0.6 * g.energy.x) * smoothstep(0.95, 0.75, r);
}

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

fn fbm(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var a = 0.5;
    var q = p;
    for (var i = 0; i < 4; i = i + 1) {
        v = v + a * vnoise(q);
        q = q * 2.03 + vec2<f32>(1.7, 9.2);
        a = a * 0.5;
    }
    return v;
}

fn drop_center(d: vec4<f32>, aspect: f32) -> vec2<f32> {
    return vec2<f32>((d.z * 2.0 - 1.0) * aspect * 0.75, (d.w * 2.0 - 1.0) * 0.6);
}

// 墨流し: 水面に浮いた墨の縞模様。強拍ごとに墨が落ち、縞を押し広げる (マーブリングの写像をそのまま逆にたどる)
fn ink(p: vec2<f32>, aspect: f32, t: f32, main: vec3<f32>, accent: vec3<f32>, seed: f32) -> vec3<f32> {
    var q = p;
    var col = vec3<f32>(0.0);
    // 新しい墨から順に: 中に入っていればその墨の輪、外なら押し広げられる前の位置へ戻す
    for (var k = 0; k < 6; k = k + 1) {
        let d = s.drops[k];
        if (d.x > 40.0) {
            break;
        }
        let c = drop_center(d, aspect);
        let rad = (0.06 + 0.1 * d.y) * sqrt(min(d.x, 8.0) * 1.4 + 0.05);
        let v = q - c;
        let l2 = dot(v, v);
        if (l2 < rad * rad) {
            let l = sqrt(l2);
            let tint = mix(accent, main, f32(k) / 5.0);
            // 墨の縁と、内側の淡い同心の縞
            let rim = neon(l - rad, 0.003);
            let inner = neon(fract(l / rad * 3.0 - 0.15 * min(d.x, 4.0)) - 0.5, 0.05) * 0.12;
            return tint * (rim * 0.9 + inner) * (1.0 - 0.1 * f32(k));
        }
        q = c + v * sqrt(1.0 - rad * rad / l2);
    }
    // 流れ: ゆっくり渦を巻く流れ場で縞をなびかせる
    let flow = vec2<f32>(fbm(q * 1.1 + vec2<f32>(t * 0.03, seed * 7.0)), fbm(q * 1.1 + vec2<f32>(4.1, -t * 0.025))) - 0.5;
    let w = q + flow * (0.35 + 0.4 * g.energy.x);
    let stripes = w.y * 7.0 + 0.6 * sin(w.x * 1.7 + seed * 6.0);
    let line = neon(fract(stripes) - 0.5, 0.035);
    let band = floor(stripes);
    let tint = mix(main, accent, 0.5 + 0.5 * sin(band * 1.7 + seed * 9.0));
    col = tint * line * (0.16 + 0.22 * g.energy.x + 0.15 * g.beat.y);
    return col;
}

// 波紋: 強拍ごとに水面へ輪が広がる。重なった所は干渉して明暗ができる
fn ripples(p: vec2<f32>, aspect: f32, t: f32, main: vec3<f32>, accent: vec3<f32>) -> vec3<f32> {
    var h = 0.0;
    for (var k = 0; k < 6; k = k + 1) {
        let d = s.drops[k];
        if (d.x > 40.0) {
            break;
        }
        let c = drop_center(d, aspect);
        // 水面を少し斜めから見たように縦をつぶす
        let v = (p - c) * vec2<f32>(1.0, 1.7);
        let l = length(v);
        let front = d.x * (0.32 + 0.12 * d.y);
        let x = l - front;
        let env = exp(-x * x * 140.0) * exp(-d.x * 0.45) * (0.6 + d.y) * 1.2;
        // 外側ほど波長が長い (分散)
        h = h + sin(x * (70.0 - 25.0 * clamp(d.x / 4.0, 0.0, 1.0))) * env;
    }
    let crest = smoothstep(0.1, 0.8, h);
    let trough = smoothstep(0.1, 0.8, -h);
    return main * crest * 0.6 + accent * trough * 0.25;
}

fn trail_pos(i: f32, tau: f32, ratio: f32, aspect: f32) -> vec2<f32> {
    let ph = i * 1.13;
    let ax = (0.3 + 0.09 * i) * aspect * 0.55;
    let ay = 0.2 + 0.055 * i;
    return vec2<f32>(ax * sin(tau * 0.5 + ph), 0.14 + ay * sin(tau * 0.5 * ratio + ph * 1.7));
}

fn seg_dist(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h);
}

// 光跡: 光の点が軌道を回り、長時間露光のように尾を引く。軌道の形 (周波数比) はコードで変わる
fn trails(p: vec2<f32>, aspect: f32, t: f32, main: vec3<f32>, accent: vec3<f32>) -> vec3<f32> {
    var col = vec3<f32>(0.0);
    let chord = fract(g.mood.w / TAU + 1.0);
    let ratio = 1.0 + floor(chord * 4.0) * 0.25 + 0.5;
    let speed = 0.9 + 1.2 * g.energy.x;
    for (var i = 0; i < 7; i = i + 1) {
        let fi = f32(i);
        let now = t * speed * (1.0 + fi * 0.07);
        var prev = trail_pos(fi, now, ratio, aspect);
        // 粗い当たり判定で遠いものは飛ばす
        if (length(p - prev) > 1.6) {
            continue;
        }
        var best = 1e3;
        var best_age = 1.0;
        for (var j = 1; j < 24; j = j + 1) {
            let age = f32(j) / 23.0;
            let cur = trail_pos(fi, now - age * 3.4, ratio, aspect);
            let d = seg_dist(p, prev, cur);
            if (d < best) {
                best = d;
                best_age = age;
            }
            prev = cur;
        }
        let fade = pow(1.0 - best_age, 1.6);
        let w = 0.0025 + 0.004 * (1.0 - best_age);
        let c = mix(main, accent, fi / 6.0);
        col = col + c * neon(best, w) * fade * 1.2;
        let head = trail_pos(fi, now, ratio, aspect);
        let dh = length(p - head);
        col = col + mix(vec3<f32>(1.0), c, 0.4) * (0.012 / (dh + 0.012)) * smoothstep(0.25, 0.0, dh) * (0.5 + 1.2 * g.beat.y);
    }
    return col;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let id = s.fg.x;
    let amt = s.fg.y;
    if (amt < 0.01 || id < 0.5) {
        return vec4<f32>(0.0);
    }
    let res = g.res_time.xy;
    let aspect = res.x / max(res.y, 1.0);
    let p = screen_p(in.uv);
    let t = g.res_time.z;
    let hue = g.mood.w;
    let main = hue_rotate(g.col_main.rgb, hue);
    let accent = hue_rotate(g.col_accent.rgb, hue * 1.35);
    var col = vec3<f32>(0.0);
    if (id < 1.5) {
        col = ribbons(p, aspect, t, main, accent);
    } else if (id > 2.5 && id < 3.5) {
        col = bokeh(p, t, main, accent, s.fg.z);
    } else if (id < 4.5) {
        col = kaleido(p - vec2<f32>(0.0, 0.14), t, main, accent);
    } else if (id < 5.5) {
        col = ink(p, aspect, t, main, accent, s.fg.z);
    } else if (id < 6.5) {
        col = ripples(p, aspect, t, main, accent);
    } else {
        col = trails(p, aspect, t, main, accent);
    }
    // 歌詞の帯は少し控えめに
    let lyric_band = smoothstep(0.60, 0.72, in.uv.y) * (1.0 - smoothstep(0.88, 0.97, in.uv.y));
    col = col * (1.0 - 0.4 * g.misc.z * lyric_band);
    return vec4<f32>(col * amt * g.misc.x * (1.0 - 0.4 * g.mood.z), 1.0);
}
