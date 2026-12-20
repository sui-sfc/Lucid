// スキャン都市 (Scene Layer: scan_city) の 3D 線画パス。
//
// 1. 建物の面: 背後を暗く塗りつぶして深度を書く (線画のビルが透けない黒になる)
// 2. 線: 建物の稜線・階の線・道路・線路・地図の格子を画面上で一定の太さの帯にして描く (加算)
// 3. 点: 走査の前線が通った直後だけ壁面・屋上・路面に現れる光の粒と、通りを行き来する人と車 (加算)
//
// 走査の距離は「起点からの水平距離 + 高さ × 2.5」。前線は壁を下から登り、屋上を渡っていく。
// 時間・カメラ・前線の半径はすべて Visual Score の再生位置から CPU 側 (city.rs) で決まる。

struct CityU {
    view_proj: mat4x4<f32>,
    // カメラ位置, 線の太さの倍率
    cam: vec4<f32>,
    // 起点 x, z, 前線の半径, 帯の幅
    scan: vec4<f32>,
    // 最初の走査の半径 (組み上がり), 層ごとの遅れ, 時間, 2 コマごとの種
    reveal: vec4<f32>,
    // 小節頭のピン: 起点 x, z, 半径, 強さ
    ping: vec4<f32>,
    // 見せる量, キック, サーモ表示, 霞の距離
    look: vec4<f32>,
    // 投影: 強さ, 中心 x, z, 半分の大きさ
    art: vec4<f32>,
    col_line: vec4<f32>,
    col_scan: vec4<f32>,
    // 画面の幅, 高さ, 点の大きさ (px), 走査の進み
    res: vec4<f32>,
    // 走査の形 (0 同心円 / 1 光の壁 / 2 昇る水平面), 描き方 (0 線画 / 1 透視 / 2 点群 / 3 等高線), 壁の向き (rad), 山場の派手さ
    style: vec4<f32>,
    // ひとつ前の光 (伸びきるまで残す): 起点 x, z, 半径, 帯の幅
    scan2: vec4<f32>,
    // ひとつ前の光の向き, 有効 (0/1), 1 秒あたりの拍数, 光の余韻の長さ
    scan2b: vec4<f32>,
    // スペアナの帯域ごとの強さ (16 帯域)
    spec: array<vec4<f32>, 4>,
    // 壁の歌詞: 現れた量 (左から), 濃さ
    lyric: vec4<f32>,
    // 停電: 暗さ, 明かりが戻る前線 (カメラからの距離)
    power: vec4<f32>,
    // 飛行ルート: 向き x, z, 郊外の始まり, 夜明け
    route: vec4<f32>,
    inv_view_proj: mat4x4<f32>,
    // 区画を敷く中心 (xy は CPU だけが使う), z = 今の光の強さ
    focus: vec4<f32>,
    // 歌詞をカメラに合わせて動かす量 (ワールド xyz), 大きさの倍率
    lyric_move: vec4<f32>,
    // 歌詞の大きさを変えるときの中心 (ワールド xyz)
    lyric_pivot: vec4<f32>,
    // 演出イベント連動: [snare, build, drop, mod_pulse]
    fx_audio: vec4<f32>,
    // 音楽特徴連動: [vocal, tension, 0, 0]
    fx_music: vec4<f32>,
};

@group(0) @binding(0) var<uniform> c: CityU;
@group(0) @binding(1) var art_tex: texture_2d<f32>;
@group(0) @binding(2) var art_smp: sampler;
// 街の繰り返し: この描画で敷く区画のずれ (x, z)
@group(1) @binding(0) var<uniform> tile: vec4<f32>;

// 郊外 (飛行ルートの先) では建物が低くなる
fn suburb(xz: vec2<f32>) -> f32 {
    let s = dot(xz, c.route.xy) - (c.route.z - 60.0);
    return 1.0 - 0.85 * smoothstep(0.0, 100.0, s);
}

fn tiled(p: vec3<f32>) -> vec3<f32> {
    let w = p + vec3<f32>(tile.x, 0.0, tile.y);
    return vec3<f32>(w.x, w.y * suburb(w.xz), w.z);
}

// 停電の明るさの倍率 (1 = ふだん)。点灯の前線より遠い所から明かりが戻る
fn power_mult(p: vec3<f32>) -> f32 {
    let d = length(p.xz - c.cam.xz);
    let lit = smoothstep(c.power.y - 8.0, c.power.y + 8.0, d);
    return mix(1.0, 0.04, c.power.x * (1.0 - lit));
}

// 点灯の前線の光 (明かりが戻る境目が一瞬光る)
fn power_rim(p: vec3<f32>) -> f32 {
    let d = length(p.xz - c.cam.xz);
    return c.power.x * exp(-abs(d - c.power.y) * 0.25) * step(c.power.y, 999.0);
}

const HEIGHT_W: f32 = 2.5;

fn hash1(x: f32) -> f32 {
    return fract(sin(x * 127.1 + 311.7) * 43758.5453);
}

fn dist_from(p: vec3<f32>, o: vec2<f32>, heading: f32) -> f32 {
    if (c.style.x > 2.5) {
        // 大通りの格子に沿った直交走査 (チェビシェフ距離 + 高さ)
        let d = abs(p.xz - o);
        return max(d.x, d.y) + 1.4 * max(p.y, 0.0);
    } else if (c.style.x > 1.5) {
        // 地面から昇る水平面 (少しだけ起点から波打たせる)
        return max(p.y, 0.0) * 4.0 + length(p.xz - o) * 0.06;
    } else if (c.style.x > 0.5) {
        // 街を横切る光の壁 (上ほど少し遅れて、斜めの壁に)
        let dir = vec2<f32>(cos(heading), sin(heading));
        return dot(p.xz - o, dir) + 80.0 + 0.8 * max(p.y, 0.0);
    }
    return length(p.xz - o) + HEIGHT_W * max(p.y, 0.0);
}

fn scan_dist(p: vec3<f32>) -> f32 {
    return dist_from(p, c.scan.xy, c.style.z);
}

// 今の光とひとつ前の光 (伸びきるまで残る) を合わせた明るさ
fn scan_light_at(p: vec3<f32>) -> vec3<f32> {
    var a = scan_light(scan_dist(p));
    if (c.scan2b.y > 0.001) {
        let x = c.scan2.z - dist_from(p, c.scan2.xy, c.scan2b.x);
        let band = max(c.scan2.w, 0.5);
        var f = exp(-(x * x) / (band * band));
        if (x < 0.0) {
            f = exp(-(x * x) / (band * band * 0.04));
        }
        let fresh = select(0.0, exp(-x / max(c.scan2b.w, 10.0)), x > 0.0);
        // 広がりきった光は薄くなって消える
        a.x = max(a.x, f * c.scan2b.y);
        a.y = max(a.y, fresh * c.scan2b.y);
    }
    return a;
}

fn spec_level(band: f32) -> f32 {
    let i = u32(clamp(band, 0.0, 15.0));
    let v = c.spec[i / 4u][i % 4u];
    return clamp(pow(max(v, 0.0), 0.8) * 1.15, 0.0, 1.0);
}

// スペアナ: 建物が下から光で満ちる量 (x = 満ちた部分 0/1 のなめらかな値, y = 水位の縁の光)
fn spec_fill(y: f32, top: f32, band: f32) -> vec2<f32> {
    if (c.style.y < 3.5 || top <= 0.0) {
        return vec2<f32>(0.0);
    }
    let lvl = spec_level(band) * top;
    let inside = 1.0 - smoothstep(lvl - 0.15, lvl + 0.15, y);
    let rim = exp(-abs(y - lvl) * 4.0) * step(0.02, spec_level(band));
    return vec2<f32>(inside, rim);
}

// 等高線の縞 (描き方が等高線のときだけ 0..1)
fn contour(p: vec3<f32>) -> f32 {
    if (c.style.y < 2.5) {
        return 0.0;
    }
    // 縞は 1 拍で 1 階ぶん昇る (BPM に合わせる)
    let f = fract(p.y * 0.5 - c.reveal.z * 0.5 * max(c.scan2b.z, 0.5));
    return smoothstep(0.88, 0.97, f) * (1.0 - smoothstep(0.97, 1.0, f));
}

// 最初の走査で層ごとに組み上がる (0..1)
fn revealed(d: f32, layer: f32) -> f32 {
    return smoothstep(0.0, 6.0, c.reveal.x - c.reveal.y * layer - d);
}

// 前線の光 (x = 前線, y = 通った直後の余韻, z = まだ通っていない所の暗さ)
fn scan_light(d: f32) -> vec3<f32> {
    let x = c.scan.z - d;
    let band = max(c.scan.w, 0.5);
    var front = 0.0;
    if (x < 0.0) {
        front = exp(-(x * x) / (band * band * 0.04));
    } else {
        front = exp(-(x * x) / (band * band));
    }
    let fresh = select(0.0, exp(-x / max(c.scan2b.w, 10.0)), x > 0.0);
    let old = select(1.0, 0.55, x < 0.0 && c.res.w < 0.999);
    // focus.z: 今の光の強さ (広がりきると薄くなって消える)
    return vec3<f32>(front * c.focus.z, fresh * c.focus.z, old);
}

fn ping_light(p: vec3<f32>) -> f32 {
    let d = length(p.xz - c.ping.xy) + HEIGHT_W * max(p.y, 0.0);
    return exp(-abs(d - c.ping.z) * 0.9) * c.ping.w;
}

// 遠くは闇に溶かす (街の切れ目や繰り返しを見せない)
fn fog(p: vec3<f32>) -> f32 {
    let dist = length(p - c.cam.xyz);
    let k = max(dist - 40.0, 0.0) / max(c.look.w, 1.0);
    return exp(-k * k * 1.6);
}

fn art_at(p: vec3<f32>) -> vec4<f32> {
    let uv = (p.xz - c.art.yz) / (2.0 * c.art.w) + vec2<f32>(0.5);
    let inside = step(0.0, uv.x) * step(uv.x, 1.0) * step(0.0, uv.y) * step(uv.y, 1.0);
    let col = textureSampleLevel(art_tex, art_smp, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
    return vec4<f32>(col, inside * c.art.x);
}

// サーモ表示の色 (0 冷 .. 1 熱)
fn heat(v: f32) -> vec3<f32> {
    let x = clamp(v, 0.0, 1.0);
    let a = vec3<f32>(0.02, 0.02, 0.18);
    let b = vec3<f32>(0.45, 0.05, 0.55);
    let cc = vec3<f32>(1.0, 0.35, 0.05);
    let d = vec3<f32>(1.0, 0.95, 0.55);
    if (x < 0.33) {
        return mix(a, b, x / 0.33);
    } else if (x < 0.66) {
        return mix(b, cc, (x - 0.33) / 0.33);
    }
    return mix(cc, d, (x - 0.66) / 0.34);
}

fn to_px(clip: vec4<f32>) -> vec2<f32> {
    return (clip.xy / clip.w * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5)) * c.res.xy;
}

fn from_px(px: vec2<f32>, clip: vec4<f32>) -> vec4<f32> {
    let ndc = (px / c.res.xy - vec2<f32>(0.5)) * vec2<f32>(2.0, -2.0);
    return vec4<f32>(ndc * clip.w, clip.z, clip.w);
}

// 線や点を面より少しカメラ側へ寄せる (面に埋もれないように)
fn pull(p: vec3<f32>) -> vec3<f32> {
    let v = c.cam.xyz - p;
    let l = length(v);
    return p + v / max(l, 1e-3) * min(0.04 + 0.004 * l, l * 0.5);
}

// ───────────────────────── 1. 建物の面 ─────────────────────────

struct FaceOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) rnd: f32,
    @location(2) bld: vec2<f32>,
};

@vertex
fn vs_face(@location(0) p: vec4<f32>, @location(1) b: vec4<f32>) -> FaceOut {
    var o: FaceOut;
    o.bld = b.xy;
    let w = tiled(p.xyz);
    o.pos = c.view_proj * vec4<f32>(w, 1.0);
    o.world = w;
    o.rnd = p.w;
    return o;
}

@fragment
fn fs_face(in: FaceOut) -> @location(0) vec4<f32> {
    // 透視: 面を描かない (背後の線もすべて見える)
    if (c.style.y > 0.5 && c.style.y < 1.5) {
        discard;
    }
    let d = scan_dist(in.world);
    let rv = revealed(d, 2.0);
    if (rv < 0.01) {
        discard;
    }
    let sl = scan_light_at(in.world);
    // ほぼ黒。走査の直後だけ面がうっすら光る
    let dist_cam = length(in.world - c.cam.xyz);
    let fg_fade = fog(in.world);
    var col = c.col_line.rgb * (0.006 + 0.03 * sl.y + (0.05 + 0.12 * c.style.w) * sl.x + 0.35 * contour(in.world) * sl.z + 0.02 * c.style.w) * fg_fade;
    // 近景〜中景の建築ディテール: ワールド座標ベースのプロシージャル窓グリッド (頂点追加なし)
    let detail_fade = (1.0 - smoothstep(45.0, 160.0, dist_cam)) * fg_fade;
    if (detail_fade > 0.01 && in.world.y > 0.35 && in.world.y < in.bld.x - 0.18) {
        let cell_h = floor(in.world.y * 1.45);
        let cell_u = floor((in.world.x + in.world.z) * 1.25);
        let f_y = fract(in.world.y * 1.45);
        let f_u = fract((in.world.x + in.world.z) * 1.25);
        let in_win = step(0.22, f_y) * step(f_y, 0.72) * step(0.18, f_u) * step(f_u, 0.82);
        let lit_rnd = hash1(cell_u * 13.7 + cell_h * 41.3 + in.rnd * 197.0);
        let win_on = step(0.76, lit_rnd) * in_win;
        let win_col = mix(c.col_line.rgb, vec3<f32>(1.0, 0.90, 0.72), hash1(lit_rnd * 53.1) * 0.55);
        col = col + win_col * win_on * (0.045 + 0.09 * sl.y + 0.06 * sl.x) * detail_fade;
    }
    // 高層ビル屋上縁の航空障害灯 (赤い点滅ビーコン)
    if (in.bld.x > 10.0 && in.world.y > in.bld.x - 0.25 && detail_fade > 0.01) {
        let blink = pow(0.5 + 0.5 * sin(c.reveal.z * 2.8 + in.rnd * 25.0), 6.0);
        let edge_hash = hash1(floor(in.world.x * 2.0) * 19.1 + floor(in.world.z * 2.0) * 37.3 + in.rnd * 11.0);
        if (edge_hash > 0.965) {
            col = col + vec3<f32>(1.0, 0.16, 0.12) * (0.28 + 0.95 * blink) * detail_fade;
        }
    }
    // 路面付近の濡れたアスファルト風の走査光バウンス
    if (in.world.y < 0.08 && detail_fade > 0.01) {
        let puddle = hash1(floor(in.world.x * 1.8) * 17.3 + floor(in.world.z * 1.8) * 29.7);
        let wet = smoothstep(0.45, 0.95, puddle);
        col = col + c.col_scan.rgb * (0.018 + 0.065 * sl.x + 0.03 * sl.y) * wet * detail_fade;
    }
    col = mix(col, heat(0.08 + 0.12 * in.rnd) * 0.08, c.look.z);
    // スペアナ: 満ちた所の面をほのかに光らせる (下ほど明るい)
    let sf = spec_fill(in.world.y, in.bld.x, in.bld.y);
    col = col + c.col_scan.rgb * (sf.x * (0.02 + 0.025 * (1.0 - in.world.y / max(in.bld.x, 0.1))) + sf.y * 0.06) * fog(in.world);
    let a = art_at(in.world);
    col = mix(col, a.rgb * 0.22, a.w * 0.5);
    let k = c.look.x * rv * fog(in.world);
    // rgb は加算ぶん、a は背後を暗くする量
    // 停電: 面の光も落とす (前線が通る所だけ見える)
    col = col * max(power_mult(in.world), 0.4 * sl.x) + c.col_scan.rgb * power_rim(in.world) * 0.08;
    return vec4<f32>(col * k, 0.9 * k);
}

// ───────────────────────── 2. 線 ─────────────────────────

struct LineOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) across: f32,
    @location(2) half_w: f32,
    @location(3) kind_layer: vec2<f32>,
    @location(4) bld: vec2<f32>,
};

@vertex
fn vs_line(@builtin(vertex_index) vid: u32, @location(0) a: vec4<f32>, @location(1) b: vec4<f32>, @location(2) bi: vec4<f32>) -> LineOut {
    var o: LineOut;
    o.bld = bi.xy;
    let kind = b.w;
    let layer = a.w;
    let pa = pull(tiled(a.xyz));
    let pb = pull(tiled(b.xyz));
    var ca = c.view_proj * vec4<f32>(pa, 1.0);
    var cb = c.view_proj * vec4<f32>(pb, 1.0);
    let near = 0.3;
    // カメラの後ろへ回り込む端は手前で切る
    if (ca.w < near && cb.w < near) {
        o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }
    var wa = pa;
    var wb = pb;
    if (ca.w < near) {
        let k = (near - ca.w) / (cb.w - ca.w);
        ca = mix(ca, cb, k);
        wa = mix(pa, pb, k);
    } else if (cb.w < near) {
        let k = (near - cb.w) / (ca.w - cb.w);
        cb = mix(cb, ca, k);
        wb = mix(pb, pa, k);
    }
    let sa = to_px(ca);
    let sb = to_px(cb);
    var dir = sb - sa;
    let len = length(dir);
    dir = select(vec2<f32>(1.0, 0.0), dir / max(len, 1e-4), len > 1e-4);
    let nrm = vec2<f32>(-dir.y, dir.x);
    // 種類ごとの太さ: 稜線, 階の線, 道路, 線路, 地図の格子, 電車
    var wpx = 0.75;
    if (kind < 0.5) {
        wpx = 0.85;
    } else if (kind < 1.5) {
        wpx = 0.5;
    } else if (kind < 2.5) {
        wpx = 0.6;
    } else if (kind < 3.5) {
        wpx = 0.7;
    } else if (kind < 4.5) {
        wpx = 0.45;
    } else {
        // 電車
        wpx = 0.7;
    }
    let raw_hw = wpx * c.cam.w + 0.6;
    // サブピクセル細線のシマーを抑える下限クランプ (過膨張ぶんは fs_line のカバレッジで減衰)
    let hw = max(raw_hw, 0.85);
    var corner = array<vec2<f32>, 6>(
        vec2<f32>(0.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let q = corner[vid];
    let ext = dir * (hw * (q.x * 2.0 - 1.0));
    let px = mix(sa, sb, q.x) + nrm * q.y * (hw + 1.0) + ext;
    let clip = mix(ca, cb, q.x);
    o.pos = from_px(px, clip);
    o.world = mix(wa, wb, q.x);
    o.across = q.y * (hw + 1.0);
    o.half_w = hw;
    o.kind_layer = vec2<f32>(kind, layer);
    return o;
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    let aa = clamp(in.half_w - abs(in.across) + 0.5, 0.0, 1.0);
    if (aa < 0.01) {
        discard;
    }
    let kind = in.kind_layer.x;
    let layer = in.kind_layer.y;
    let d = scan_dist(in.world);
    let rv = revealed(d, layer);
    if (rv < 0.01) {
        discard;
    }
    let sl = scan_light_at(in.world);
    let snare = c.fx_audio.x;
    let build = c.fx_audio.y;
    let drop_p = c.fx_audio.z;
    let mod_p = c.fx_audio.w;
    let vocal = c.fx_music.x;
    let tension = c.fx_music.y;

    var base = 0.3;
    if (kind < 0.5) {
        base = 0.42;
    } else if (kind < 1.5) {
        base = 0.16;
    } else if (kind < 2.5) {
        base = 0.22;
    } else if (kind < 3.5) {
        base = 0.4;
    } else if (kind < 4.5) {
        base = 0.07;
    } else {
        base = 0.4;
    }
    var line_col = c.col_line.rgb;
    // サーモ表示では建物を沈んだ青紫に
    line_col = mix(line_col, vec3<f32>(0.22, 0.25, 0.75), c.look.z * 0.8);
    var col = line_col * c.col_line.w * base * (sl.z + 0.9 * sl.y);
    if (c.style.y > 1.5 && c.style.y < 2.5) {
        // 点群: 線は沈めて輪郭だけ
        col = col * 0.3;
    } else if (c.style.y > 0.5 && c.style.y < 1.5) {
        // 透視: 重なった線が多いので少し控えめに
        col = col * 0.75;
    }
    col = col + line_col * c.col_line.w * contour(in.world) * 1.6 * sl.z;
    if (kind > 4.5) {
        // 電車は走査の光が無くても車内の明かりで見える
        col = col + mix(line_col, vec3<f32>(1.0, 0.9, 0.7), 0.5) * 0.22;
    }
    // 山場・溜め・緊張度: 音量とキックで線全体が明るく脈打つ
    col = col * (1.0 + 0.9 * c.style.w + 0.25 * build + 0.18 * tension);
    // スネア: 建物の稜線と屋上に鋭い白銀ストロボを一瞬走らせる
    if (kind < 0.5 && snare > 0.05) {
        let top_h = smoothstep(in.bld.x * 0.65, max(in.bld.x, 0.5), in.world.y);
        col = col + vec3<f32>(0.92, 0.97, 1.0) * snare * (0.25 + 0.85 * top_h) * base;
    }
    // 転調 / ドロップ: 街全体を一瞬白金〜走査色でフラッシュさせる
    if (mod_p > 0.02 || drop_p > 0.02) {
        let burst = mod_p * 0.85 + drop_p * 0.65;
        col = col + mix(c.col_scan.rgb, vec3<f32>(1.0, 0.96, 0.88), 0.55) * burst * base;
    }
    // スペアナ: その建物の帯域の強さまで線が光で満ち、水位の縁が白く光る
    let sf = spec_fill(in.world.y, in.bld.x, in.bld.y);
    col = col * (1.0 - 0.6 * step(3.5, c.style.y)) + c.col_scan.rgb * c.col_scan.w * sf.x * (0.9 + 1.4 * base) + vec3<f32>(1.0, 0.95, 0.85) * sf.y * 1.6 * base;
    // 前線: 橙の帯と白熱した芯
    let front = sl.x * (1.0 + 0.6 * c.look.y + 0.8 * c.style.w);
    col = col + c.col_scan.rgb * c.col_scan.w * front * (1.2 + 1.4 * base);
    col = col + vec3<f32>(1.0, 0.92, 0.8) * pow(sl.x, 6.0) * 1.2 * base;
    // 小節頭のピン
    col = col + c.col_scan.rgb * ping_light(in.world) * 0.9 * base;
    // アルバムアートの投影
    let a = art_at(in.world);
    col = mix(col, a.rgb * (0.6 + 1.6 * base), a.w * 0.55);
    // 停電: 明かりを落とし、走査の前線が通る所だけ輪郭を見せる。点灯の境目は白く光る
    col = col * max(power_mult(in.world), 0.35 * sl.x) + (c.col_scan.rgb + vec3<f32>(0.6)) * power_rim(in.world) * base * 2.0;
    // 遠方の消失点付近は線分が密集して加算白飛びしやすいため、距離でなだらかに圧縮する
    let cam_dist = length(in.world - c.cam.xyz);
    let crowd_atten = mix(1.0, 0.56, smoothstep(55.0, 210.0, cam_dist));
    return vec4<f32>(col * aa * rv * c.look.x * fog(in.world) * crowd_atten, 0.0);
}

// ───────────────────────── 3. 点 ─────────────────────────

struct PointOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) col: vec3<f32>,
};

@vertex
fn vs_point(@builtin(vertex_index) vid: u32, @location(0) p: vec4<f32>, @location(1) v: vec4<f32>) -> PointOut {
    var o: PointOut;
    o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    let kind = p.w;
    var world = tiled(p.xyz);
    var size = c.res.z;
    var col = vec3<f32>(0.0);
    let t = c.reveal.z;
    if (kind > 4.5) {
        // 壁の歌詞: 左から現れ、現れた直後は白く、そのあと走査光の色で静かに瞬く
        let u = v.x;
        // カメラに合わせて動き、近づいても大きくなりすぎないよう縮む
        let s = max(c.lyric_move.w, 0.05);
        world = tiled(c.lyric_pivot.xyz + (p.xyz - c.lyric_pivot.xyz) * s + c.lyric_move.xyz);
        var edge = c.lyric.x - u;
        var fade = 1.0;
        if (c.lyric.z > 0.5) {
            // 刻み継ぎ: 語ごとに v.x の時刻に白く焼き付き、v.w の時刻に消える
            edge = c.lyric.w - v.x;
            // 現れるのも消えるのも 0.3 秒かけてなめらかに (刻み直しが重なって入れ替わる)
            fade = smoothstep(0.0, 0.3, edge) * smoothstep(0.0, 0.3, v.w - c.lyric.w);
            edge = edge * 0.25;
        }
        if (edge < 0.0 || c.lyric.y < 0.01 || fade < 0.01) {
            return o;
        }
        let fresh = select(exp(-edge * 12.0), 0.0, v.z > 1.5);
        let tw = 0.75 + 0.25 * sin(t * 6.0 + v.z * 40.0);
        // 字の色は走査光 (背後で光っている色) の反対の色相を白に寄せたもの (背景の光に溶けず読める)
        let sc = c.col_scan.rgb / max(max(c.col_scan.r, max(c.col_scan.g, c.col_scan.b)), 1e-3);
        let comp = vec3<f32>(1.0) - sc;
        let ink = mix(comp / max(max(comp.r, max(comp.g, comp.b)), 1e-3), vec3<f32>(1.0), 0.32);
        col = mix(ink * 2.35 * tw, vec3<f32>(1.0, 0.98, 0.92) * 2.85, fresh) * c.lyric.y * fade;
        // 点の大きさは点の間隔 (ワールド) を画面に映した大きさに合わせる (字がつぶれず、すき間も空かない)
        let cl0 = c.view_proj * vec4<f32>(world, 1.0);
        let cl1 = c.view_proj * vec4<f32>(world + vec3<f32>(0.0, v.y * 3.0 * s, 0.0), 1.0);
        if (cl0.w > 0.3 && cl1.w > 0.3) {
            size = clamp(length(to_px(cl1) - to_px(cl0)) * 0.45, 0.7, 6.0);
        }
    } else if (kind > 1.5 && kind < 3.5) {
        // 人と車: 道路に沿って行き来する
        let ph = fract(v.w + t * v.z);
        let k = 1.0 - abs(ph * 2.0 - 1.0);
        world = tiled(vec3<f32>(mix(p.x, v.x, k), p.y, mix(p.z, v.y, k)));
        let d = scan_dist(world);
        let rv = revealed(d, 3.0);
        if (rv < 0.01) {
            return o;
        }
        let car = kind > 2.5;
        let warm = hash1(v.w * 91.0);
        let normal_col = select(vec3<f32>(0.85, 0.92, 1.0) * 0.55, c.col_scan.rgb * 0.7, car);
        let thermal_col = heat(select(0.72 + 0.28 * warm, 0.55 + 0.3 * warm, car)) * 1.3;
        col = mix(normal_col, thermal_col, c.look.z) * rv * (0.6 + 0.8 * scan_light(d).y + 0.3 * c.look.y);
        size = size * select(0.8, 1.25, car) * (1.0 + 0.6 * c.look.z);
    } else {
        // 壁面・屋上・路面: 前線が通った直後だけ、2 コマごとに入れ替わる光の粒
        let d = scan_dist(world);
        let layer = v.w;
        let x = c.scan.z - d;
        let noise_w = max(c.scan.w, 0.5) * 3.5;
        var amt = 0.0;
        if (x > 0.0 && x < noise_w) {
            amt = (1.0 - x / noise_w) * c.focus.z;
        }
        // 点群: 走査が通った所は粒を残す
        if (c.style.y > 1.5 && c.style.y < 2.5 && x >= noise_w) {
            amt = 0.3 * exp(-(x - noise_w) / 120.0) + 0.12;
        }
        // 最初の組み上がりの前線でも粒を出す
        let xr = c.reveal.x - c.reveal.y * layer - d;
        if (xr > 0.0 && xr < noise_w) {
            amt = max(amt, 0.8 * (1.0 - xr / noise_w));
        }
        let keep = hash1(v.z * 733.0 + c.reveal.w * 1.37);
        if (amt < 0.01 || keep > (0.12 + 0.33 * amt) * (1.0 + 0.8 * c.style.w)) {
            return o;
        }
        let hot = mix(c.col_scan.rgb * 1.6, vec3<f32>(1.0, 0.95, 0.85) * 1.8, hash1(v.z * 17.0 + c.reveal.w));
        col = hot * amt * (0.5 + 0.5 * c.look.y);
        size = size * (0.4 + 0.35 * amt) * (1.0 + 0.5 * c.style.w);
    }
    let clip = c.view_proj * vec4<f32>(pull(world), 1.0);
    if (clip.w < 0.3) {
        return o;
    }
    var corner = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let q = corner[vid];
    let px = to_px(clip) + q * (size + 1.0);
    o.pos = from_px(px, clip);
    o.local = q * (size + 1.0) / max(size, 0.5);
    let a = art_at(world);
    // 停電中は粒も消す (歌詞は残す)
    let pm = select(power_mult(world), 1.0, kind > 4.5);
    o.col = mix(col, a.rgb * 1.5 * length(col), a.w * 0.5) * fog(world) * c.look.x * pm;
    return o;
}

@fragment
fn fs_point(in: PointOut) -> @location(0) vec4<f32> {
    let r = length(in.local);
    let a = clamp(1.4 - r, 0.0, 1.0);
    if (a < 0.01) {
        discard;
    }
    return vec4<f32>(in.col * a, 0.0);
}

// ───────────────────────── 4. 夜明けの空 ─────────────────────────

struct SkyOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) vid: u32) -> SkyOut {
    var o: SkyOut;
    let uv = vec2<f32>(f32((vid << 1u) & 2u), f32(vid & 2u));
    let ndc = uv * 2.0 - vec2<f32>(1.0);
    o.pos = vec4<f32>(ndc, 1.0, 1.0);
    o.ndc = ndc;
    return o;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    // 画面の点から視線の向きを出す
    let far = c.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let near = c.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let dir = normalize(far.xyz / far.w - near.xyz / near.w);
    let e = dir.y;
    // 飛行ルートの向きの地平線に日が昇る
    let sun_dir = normalize(vec3<f32>(c.route.x, 0.0, c.route.y));
    let toward = max(dot(dir, sun_dir), 0.0);
    let horizon = exp(-max(e, 0.0) * 7.0) * step(-0.08, e);
    // 通常時間帯も地平線に極薄の都市光害グラデーションを敷き、黒いビル群のシルエットを浮かび上がらせる
    let night_haze = exp(-max(e, 0.0) * 11.0) * smoothstep(-0.06, 0.04, e);
    let night_power = 1.0 - c.power.x * 0.85;
    let night_col = (c.col_line.rgb * 0.045 + vec3<f32>(0.012, 0.018, 0.038)) * night_haze * night_power;
    var dawn_col = vec3<f32>(0.05, 0.06, 0.16) * smoothstep(-0.05, 0.6, e);
    dawn_col = dawn_col + vec3<f32>(0.95, 0.42, 0.28) * horizon * (0.25 + 0.75 * pow(toward, 2.0));
    dawn_col = dawn_col + vec3<f32>(1.0, 0.8, 0.55) * pow(toward, 40.0) * horizon * 1.5;
    let total = night_col + dawn_col * c.route.w * 0.6;
    return vec4<f32>(total * c.look.x, 0.0);
}
