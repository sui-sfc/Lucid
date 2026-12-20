// 背景 (HDR 出力): 2 層パララックス・ネオン都市 EQ スカイライン、3D パースペクティブ無限グリッド、
// ホログラム六角網、上部方位コンパス、左右エッジの縦型 EQ ピラー & ワープスピードライン、
// 中央照準スペクトルリング、オーロラ流体を 3 モード (0=CyberWire, 1=CyberGrid, 2=Aurora) で描き分ける。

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

// Scene Layer と共有する uniform のうち、リングの指定だけを読む (並びは scene.wgsl の SceneU と同じ)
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
    // 型 a, 型 b, 混ぜ具合, リングの強さ
    ring: vec4<f32>,
};
@group(1) @binding(0) var<uniform> su: SceneU;

// 鏡像スペクトルリング (型 0) をこのシェーダーで描く割合。他の型は ring.wgsl が描く
fn spectrum_ring_weight() -> f32 {
    let wa = select(0.0, 1.0 - su.ring.z, su.ring.x < 0.5);
    let wb = select(0.0, su.ring.z, su.ring.y < 0.5);
    return su.ring.w * (wa + wb);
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

fn hue_rotate(c: vec3<f32>, a: f32) -> vec3<f32> {
    let k = vec3<f32>(0.57735);
    let cs = cos(a);
    return max(c * cs + cross(k, c) * sin(a) + k * dot(k, c) * (1.0 - cs), vec3<f32>(0.0));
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

fn hex_edge(p0: vec2<f32>) -> f32 {
    let s = vec2<f32>(1.0, 1.7320508);
    let h = s * 0.5;
    let a = p0 - s * floor(p0 / s + 0.5);
    let b = (p0 - h) - s * floor((p0 - h) / s + 0.5);
    let gv = select(b, a, dot(a, a) < dot(b, b));
    let q = abs(gv);
    let d = max(dot(q, normalize(s)), q.x);
    return 0.5 - d;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let res = g.res_time.xy;
    let aspect = res.x / max(res.y, 1.0);
    let p = vec2<f32>((in.uv.x - 0.5) * aspect * 2.0, (0.5 - in.uv.y) * 2.0);
    let t = g.res_time.z;

    let energy = g.energy.x;
    let low = g.energy.y;
    let mid = g.energy.z;
    let high = g.energy.w;
    let bright = g.feel.x;
    let onset = g.feel.y;
    let build = g.feel.z;
    let drop = g.feel.w;
    let brk = g.mood.z;
    let arousal = g.mood.y;
    let beat_pulse = g.beat.y;
    let down_pulse = g.beat.w;

    let noisiness = g.cyber.x;
    let vocal = g.cyber.z;
    let tension = g.cyber.w;
    let pitch = g.pulse.x;
    let mod_pulse = g.pulse.y;
    let snare = g.pulse.z;
    let kick = g.pulse.w;
    let novelty = g.extra.x;
    let sub_bass = g.extra.z;
    let scene_p = g.extra.w; // 情景レイヤーの出現度 (0..1)

    let mode = g.fx.x; // 0 = CyberWire, 1 = CyberGrid, 2 = Aurora
    let hue = g.mood.w;
    let bg = g.col_bg.rgb;
    let main = hue_rotate(g.col_main.rgb, hue);
    let accent = hue_rotate(g.col_accent.rgb, hue * 1.35);

    let r = length(p);
    let ang = atan2(p.y, p.x);

    var col = vec3<f32>(0.0);

    if (mode > 1.5) {
        // ───────────────────────── Aurora モード (拡張 HDR 版) ─────────────────────────
        let zoom = 1.0 - 0.035 * beat_pulse - 0.05 * down_pulse + 0.25 * build;
        var q = p * zoom;
        q = q + normalize(p + 1e-4) * (0.15 * build * sin(r * 8.0 - t * 6.0));
        let oct = 4 + i32(round(bright * 2.0));
        let w1 = vec2<f32>(fbm(q * 1.2 + vec2<f32>(0.0, t * 0.07), oct), fbm(q * 1.2 + vec2<f32>(5.2, -t * 0.05), oct));
        let warp = 2.2 + 1.8 * energy + 1.5 * arousal;
        let w2 = vec2<f32>(
            fbm(q * 1.4 + warp * w1 + vec2<f32>(1.7, 9.2) + t * 0.11, oct),
            fbm(q * 1.4 + warp * w1 + vec2<f32>(8.3, 2.8) - t * 0.09, oct));
        let f = fbm(q * 1.1 + warp * w2, oct);

        // カーテン状のコントラストを締め、暗部を深く保つことで中間色の濁りを抑える
        let ribbon = smoothstep(0.42, 0.94, f) * (0.36 + 1.12 * energy + 0.52 * low) * (1.0 - 0.55 * scene_p);
        let curtain_edge = pow(clamp(1.0 - abs(f - 0.68) * 3.8, 0.0, 1.0), 2.5) * (0.25 + 0.75 * energy) * (1.0 - 0.55 * scene_p);
        col = bg * (0.38 + 0.42 * energy) * (1.0 - 0.9 * scene_p);
        col = col + main * (ribbon * (0.90 + 0.60 * beat_pulse) + curtain_edge * 0.45);
        col = col + accent * pow(clamp(w2.x * f * 1.55, 0.0, 1.0), 3.2) * (0.65 + 1.45 * high + 1.25 * onset);

        let a01 = fract(ang / 6.2831853 + 0.25);
        let mirrored = 1.0 - abs(a01 * 2.0 - 1.0);
        let sp = sample_spec(mirrored);
        let ring_r = 0.30 + 0.05 * low + 0.12 * build;
        let ring = ring_r + 0.18 * sp * (0.6 + energy);
        let d_ring = abs(r - ring);
        col = col + mix(main, accent, sp) * (0.016 / (d_ring + 0.005)) * (0.4 + 0.7 * sp) * (1.0 - 0.65 * brk) * 0.48 * spectrum_ring_weight();
        col = col * mix(1.0, 0.75, smoothstep(ring_r, 0.0, r) * 0.5);
    } else {
        // ───────────────────────── Cyberpunk 空間 (CyberWire / CyberGrid) ─────────────────────────
        let grid_mode = clamp(mode, 0.0, 1.0); // 0 = CyberWire, 1 = CyberGrid
        let horizon = -0.18 + 0.035 * sin(t * 0.4) + 0.03 * (pitch - 0.5);
        let dy = p.y - horizon;

        // 1. ディープ・ミッドナイト空 + 地平線ネオン大気
        let sky_grad = smoothstep(-0.28, 1.15, dy);
        col = mix(bg * 1.7 + main * 0.09, bg * 0.22, sky_grad);

        let h_glow = exp(-abs(dy) * (5.8 - 2.0 * energy - 1.4 * kick));
        col = col + mix(main, accent, 0.45 + 0.3 * tension) * h_glow * (0.42 + 0.58 * energy + 0.45 * beat_pulse + 0.55 * mod_pulse);

        // 上空のプラズマ雲 + ホログラム六角網 + サイバーサン
        if (dy > -0.05) {
            let cloud_p = vec2<f32>(p.x * 1.1, dy * 1.8) + vec2<f32>(t * 0.06, -t * 0.03);
            let n1 = fbm(cloud_p, 4);
            let n2 = fbm(cloud_p * 1.7 + vec2<f32>(n1 * 2.2, t * 0.08), 3);
            let nebula = smoothstep(0.40, 0.92, n2) * smoothstep(-0.05, 0.42, dy);
            col = col + mix(main, accent, n1) * nebula * (0.30 + 0.68 * vocal + 0.45 * energy);

            // ホログラフィック六角メッシュ (緊張度・ボーカル・構造変化で浮かび上がる)
            let hex_scale = 5.6 + 1.4 * tension;
            let he = hex_edge(vec2<f32>(p.x, dy) * hex_scale + vec2<f32>(0.0, -t * 0.16));
            let hex_line = smoothstep(0.036, 0.0, he);
            let hex_pulse = 0.5 + 0.5 * sin(length(p) * 5.0 - t * 3.5);
            let hex_mask = smoothstep(-0.02, 0.26, dy) * smoothstep(1.7, 0.2, length(p));
            col = col + accent * hex_line * hex_mask * (0.09 + 0.32 * vocal + 0.26 * tension + 0.22 * novelty) * (0.5 + 0.5 * hex_pulse);

            // アウトラン / サイバー・サン
            let sun_c = vec2<f32>(0.0, horizon + 0.35);
            let sun_p = p - sun_c;
            let sun_r = length(sun_p);
            let sun_rad = 0.29 + 0.035 * kick + 0.04 * beat_pulse;
            let sun_disc = smoothstep(sun_rad + 0.012, sun_rad - 0.012, sun_r);
            let slit_y = (sun_p.y + sun_rad) / (2.0 * sun_rad);
            let slits = step(0.18 + 0.55 * (1.0 - slit_y), fract(slit_y * 9.0 - t * 0.35));
            let sun_cut = select(1.0, slits, slit_y < 0.62);
            let sun_col = mix(accent, main, clamp(slit_y, 0.0, 1.0)) * (1.25 + 0.85 * energy);
            let sun_weight = mix(0.26, 1.0, grid_mode);
            col = col + sun_col * sun_disc * sun_cut * sun_weight;
            col = col + accent * exp(-abs(sun_r - sun_rad) * 14.0) * (0.32 + 0.55 * vocal) * sun_weight;
        }

        // 2. パララックス 2 層メガシティ・スカイライン
        // 都市は「雨の都市」の情景か、情景を使わないときだけ (それ以外の情景では消す)
        let city_k = su.atmo.z;
        if (dy > 0.0 && dy < 0.72 && city_k > 0.002) {
            // 遠景: 霧に霞む巨大メガストラクチャー + 点滅ビーコン
            let far_n = 26.0;
            let far_u = fract(in.uv.x + t * 0.004);
            let far_id = floor(far_u * far_n);
            let far_fx = fract(far_u * far_n);
            let far_h = 0.10 + 0.34 * pow(hash2(vec2<f32>(far_id, 9.7)), 1.6);
            let in_far = step(0.18, far_fx) * step(far_fx, 0.82) * step(dy, far_h);
            col = mix(col, bg * 0.55 + main * 0.05, in_far * 0.52 * city_k);
            // 遠景ビルの屋上ビーコン (点滅するサイバー航空灯)
            let beacon_pos = vec2<f32>((far_fx - 0.5) * 0.8, (dy - far_h - 0.012) * 12.0);
            let beacon_blink = 0.35 + 0.65 * pow(0.5 + 0.5 * sin(t * 3.5 + far_id * 2.1), 4.0);
            let beacon = exp(-dot(beacon_pos, beacon_pos) * 55.0) * beacon_blink * step(0.55, hash2(vec2<f32>(far_id, 4.2)));
            col = col + accent * beacon * 1.1 * city_k;

            // 前景: 64 バンド FFT 連動のネオン EQ タワー群 (ビルごとの高さばらつきで都会的なシルエットに)
            let cols_n = 52.0;
            let cell_x = floor(in.uv.x * cols_n);
            let frac_x = fract(in.uv.x * cols_n);
            let sym_u = abs(in.uv.x * 2.0 - 1.0);
            let sp = sample_spec(sym_u * 0.86);
            let bldg_rnd = hash2(vec2<f32>(cell_x, 3.1));
            let base_h = 0.03 + 0.13 * bldg_rnd * bldg_rnd;
            let bldg_h = base_h + sp * (0.14 + 0.18 * bldg_rnd) * (0.55 + 0.65 * energy + 0.25 * kick);
            let in_bldg = step(0.12, frac_x) * step(frac_x, 0.88) * step(dy, bldg_h);
            col = mix(col, bg * 0.30, in_bldg * 0.84 * city_k);
            let cap = smoothstep(0.012, 0.0, abs(dy - bldg_h)) * step(0.10, frac_x) * step(frac_x, 0.90);
            col = col + mix(main, accent, sym_u) * cap * (0.95 + 1.45 * sp) * city_k;
            let win_x = step(0.28, fract(frac_x * 4.0)) * step(fract(frac_x * 4.0), 0.72);
            let win_y = step(0.35, fract(dy * 46.0)) * step(fract(dy * 46.0), 0.72);
            let win_on = step(0.46 - 0.3 * energy, hash2(vec2<f32>(cell_x * 3.0 + floor(frac_x * 4.0), floor(dy * 46.0))));
            col = col + mix(main, accent, win_on) * in_bldg * win_x * win_y * win_on * (0.30 + 0.58 * high) * city_k;
        }

        // 3. 3D パースペクティブ無限サイバーグリッド (奥行き補正で手前までカミソリのように鮮明)
        if (dy < -0.002) {
            let depth = 0.55 / (-dy + 0.015);
            let ripple = 0.06 * (low + 0.4 * sub_bass) * sin(depth * 1.4 - t * 4.2);
            let gx = p.x * depth * 0.85;
            let gz = depth * 1.45 + t * (2.6 + 2.5 * energy + 2.8 * build) + ripple;

            let fx = abs(fract(gx + 0.5) - 0.5);
            let fz = abs(fract(gz + 0.5) - 0.5);
            // スクリーン空間で一定の細さを保つ (手前で中央線が太く滲むのを防ぐ)
            let wx = clamp(0.0045 * depth, 0.003, 0.06);
            let wz = clamp(0.0065 * depth * depth * 0.18 + 0.006, 0.005, 0.08);
            let lx = smoothstep(wx * 2.2, wx * 0.35, fx);
            let lz = smoothstep(wz * 2.2, wz * 0.35, fz);
            let grid = max(lx, lz);
            let mx = smoothstep(wx * 0.75, wx * 0.12, abs(fract(gx * 0.25 + 0.5) - 0.5));
            let mz = smoothstep(wz * 0.75, wz * 0.12, abs(fract(gz * 0.25 + 0.5) - 0.5));
            let major = max(mx, mz);

            let wave_z = exp(-abs(fract(depth * 0.14 - t * 0.95) - 0.5) * 14.0) * (0.35 + 1.2 * kick + 0.6 * beat_pulse);
            let fog = exp(-depth * 0.105);
            let grid_col = mix(main, accent, clamp(major * 0.7 + wave_z * 0.5, 0.0, 1.0));
            col = col + grid_col * (grid * (0.45 + 0.65 * energy) + major * 0.55 + grid * wave_z * 1.3) * fog;

            // 中央サイバー・ハイウェイの双線レール (奥行き補正付き)
            let rail = smoothstep(wx * 2.6, wx * 0.4, abs(abs(gx) - 1.5));
            col = col + accent * rail * (0.45 + 0.65 * kick) * fog;

            // 濡れた路面風の地平線反射
            let refl_noise = noise(vec2<f32>(p.x * 12.0, depth * 2.0 + t * 1.2));
            col = col + mix(main, accent, 0.5) * exp(-abs(dy) * 9.0) * (0.18 + 0.25 * refl_noise) * (0.5 + energy);
        }

        // 4. ピッチ連動のネオン地平線レーザー / オシロスコープ帯
        let osc_s = sample_spec(abs(in.uv.x * 2.0 - 1.0));
        let osc_y = horizon + (osc_s - 0.2) * 0.075 * sin(p.x * 14.0 + t * 7.2) * (0.3 + mid);
        let d_hor = abs(p.y - osc_y);
        col = col + mix(main, vec3<f32>(1.0), 0.45) * (0.0036 / (d_hor + 0.0018)) * (0.72 + 0.9 * energy + 0.8 * kick);

        // 情景レイヤーが出ている間は、空・街・床 (具体物と重なる部分) を引っ込め、
        // リング・アーク・ワープ線などの抽象的な幾何学だけを情景の上に残す
        col = col * (1.0 - 0.88 * scene_p);

        // 5. 中央サイバー HUD レティクル + 放射スペクトルリング
        let hud_c = vec2<f32>(0.0, 0.14);
        let hp = p - hud_c;
        let hr = length(hp);
        let hang = atan2(hp.y, hp.x);
        let a01 = fract(hang / 6.2831853 + 0.25);
        let mirrored = 1.0 - abs(a01 * 2.0 - 1.0);
        let sp_ring = sample_spec(mirrored);

        let arc_r1 = 0.44 + 0.025 * beat_pulse - 0.06 * build;
        // 小節内の位相は毎小節 0 に戻って弧が飛ぶので、累積した加速角 (atmo.w) を使う
        let arc_mask1 = step(0.24, fract((hang + t * 0.45 + su.atmo.w) / 1.5707963));
        let arc1 = smoothstep(0.0045, 0.001, abs(hr - arc_r1)) * arc_mask1;
        // 中央のリングを「なし」にしたら、この弧も一緒に消す
        col = col + main * arc1 * (0.38 + 0.55 * vocal + 0.45 * beat_pulse + 0.35 * novelty) * su.ring.w;

        let ring_r = 0.52 + 0.03 * low - 0.08 * build;
        let bar_h = 0.016 + sp_ring * mix(0.11, 0.25, grid_mode) * (0.52 + energy);
        let seg_tick = smoothstep(0.32, 0.18, abs(fract(a01 * 64.0) - 0.5));
        let in_bar = step(ring_r, hr) * step(hr, ring_r + bar_h) * seg_tick;
        let tip_glow = smoothstep(0.012, 0.0, abs(hr - (ring_r + bar_h))) * seg_tick;
        let ring_col = mix(main, accent, sp_ring);
        col = col + ring_col * (in_bar * 0.58 + tip_glow * 1.45) * (0.38 + 0.78 * sp_ring) * (1.0 - 0.6 * brk) * spectrum_ring_weight();

        // 6. 上部ホログラム方位コンパス目盛り (コード色相と時間で滑らかにスクロール)
        if (in.uv.y < 0.055 && abs(in.uv.x - 0.5) < 0.28) {
            let cx = (in.uv.x - 0.5) * 48.0 + t * 1.4 + hue * 3.0;
            let tick = smoothstep(0.12, 0.02, abs(fract(cx) - 0.5));
            let major_t = step(0.85, fract(cx * 0.2));
            let h_bar = select(0.022, 0.034, major_t > 0.5);
            let in_tick = step(0.014, in.uv.y) * step(in.uv.y, h_bar);
            let fade_x = 1.0 - smoothstep(0.16, 0.28, abs(in.uv.x - 0.5));
            col = col + mix(main, accent, major_t) * tick * in_tick * fade_x * (0.45 + 0.35 * beat_pulse);
        }

        // 7. 左右エッジの縦型セグメント EQ ピラー
        let edge_x = min(in.uv.x, 1.0 - in.uv.x);
        if (edge_x > 0.012 && edge_x < 0.028 && in.uv.y > 0.16 && in.uv.y < 0.84) {
            let vy = 1.0 - (in.uv.y - 0.16) / 0.68;
            let side_sp = sample_spec(vy * 0.75) * (0.65 + 0.55 * energy);
            let seg = step(0.28, fract(vy * 28.0));
            let lit = step(vy, side_sp);
            let side_col = mix(main, accent, vy);
            col = col + side_col * seg * (0.12 + 0.95 * lit) * mix(0.45, 0.95, grid_mode);
        }

        // 8. 高揚時 (BuildUp / Climax / 構造変化) のワープスピードライン & レーザー掃射
        let warp_act = max(build, max(clamp(energy - 0.52, 0.0, 1.0) * 1.35, novelty * 0.7));
        if (warp_act > 0.06) {
            let la = sin(ang * 12.0 + t * 2.2) * sin(ang * 4.0 - t * 1.3);
            let beam = pow(max(0.0, la), 20.0) * smoothstep(1.9, 0.35, r);
            col = col + mix(main, accent, 0.5 + 0.5 * sin(t * 2.0)) * beam * warp_act * (0.35 + 0.55 * high);
            let spd_ray = pow(max(0.0, sin(ang * 44.0 + floor(t * 14.0) * 0.37)), 32.0);
            let edge_mask = smoothstep(0.72, 1.5, r);
            col = col + mix(main, vec3<f32>(1.0), 0.35) * spd_ray * edge_mask * warp_act * 0.75;
        }
    }

    // ── 溜め (BuildUp): 中心のワイヤーを遮らない外周からの収束レーザー ──
    if (build > 0.01) {
        let rays = pow(max(0.0, sin(ang * 24.0 + t * 4.2)), 24.0) * smoothstep(1.8, 0.38, r) * smoothstep(0.18, 0.52, r);
        col = col + accent * rays * build * 0.85;
    }

    // ── ドロップ & 転調 (Modulation): 二重 HDR 衝撃波 ──
    if (drop > 0.01) {
        let wave_r = (1.0 - drop) * 2.3;
        let shock = exp(-abs(r - wave_r) * 20.0) * drop;
        let shock2 = exp(-abs(r - wave_r * 0.78) * 26.0) * drop;
        col = col + (accent + vec3<f32>(0.5)) * shock * 2.4 + main * shock2 * 1.5 + vec3<f32>(drop * drop * 0.45);
    }
    if (mod_pulse > 0.01) {
        let mw_r = (1.0 - mod_pulse) * 2.5;
        let mshock = exp(-abs(r - mw_r) * 16.0) * mod_pulse;
        col = col + mix(accent, vec3<f32>(1.0, 0.9, 1.0), 0.4) * mshock * 2.5;
    }

    if (snare > 0.15) {
        let scan_y = fract(t * 7.3) * 2.0 - 1.0;
        let flash_line = exp(-abs(p.y - scan_y) * 90.0) * snare * (0.3 + 0.7 * noisiness);
        col = col + accent * flash_line * 0.95;
    }

    let lyric_band = smoothstep(0.60, 0.72, in.uv.y) * (1.0 - smoothstep(0.88, 0.97, in.uv.y));
    col = col * (1.0 - 0.35 * g.misc.z * lyric_band);

    col = col * (1.0 - 0.42 * brk);
    let wire_dim = select(1.0, mix(1.0, 0.42, g.misc.w), mode < 0.5);
    col = col * g.misc.x * wire_dim;
    return vec4<f32>(max(col, vec3<f32>(0.0)), 1.0);
}
