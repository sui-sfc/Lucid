//! スキャン都市の 3D ジオメトリ生成・高さ地図・視錐台カリング・レイキャスト・電車。

use super::math::{Rng, add, clip_point, dot, hash_u32, hash01, len, norm, scale, sub};
use super::{
    CityPoint, CityProfile, CitySeg, CityUniform, CityVert, FAR, LAYER_BUILDING, LAYER_RAIL, LAYER_ROAD, Landmark, LyricWall, MAX_TILES, ProjCam,
    SPEC_BANDS, Street, WORLD,
};

/// 点群の上限 (壁面・屋上・路面)。GPU の負担を抑える
pub const MAX_POINTS: usize = 130_000;
pub const AGENTS: usize = 6000;

const HMAP: usize = (2.0 * WORLD) as usize;
const ROOF_RES: usize = 2 * HMAP;

/// カメラに映る区画 (区画の番号 x, z) を近い順に `out` へ詰める (ヒープ再確保なし)。
/// 霞で消えきる距離より遠い区画と、視野の外の区画は描かない。
pub fn visible_tiles_into(u: &CityUniform, max_height: f32, out: &mut Vec<(i32, i32)>) {
    out.clear();
    let span = 2.0 * WORLD;
    let eye = [u.cam[0], u.cam[1], u.cam[2]];
    // fog(): exp(-k²·1.6), k = (距離 - 40) / look.w。k = 2 で 0.2% (見えない)
    let reach = (40.0 + 2.0 * u.look[3].max(1.0)).min(FAR);
    let (cx, cz) = ((eye[0] / span).round() as i32, (eye[2] / span).round() as i32);
    let r = (reach / span).ceil() as i32 + 1;
    let m = &u.view_proj;
    let top = max_height.max(1.0) * 1.2 + 5.0;
    let mut ranked: Vec<(f32, (i32, i32))> = Vec::with_capacity(((2 * r + 1) * (2 * r + 1)) as usize);
    for dx in -r..=r {
        for dz in -r..=r {
            let (tx, tz) = (cx + dx, cz + dz);
            let (x0, x1) = (tx as f32 * span - WORLD, tx as f32 * span + WORLD);
            let (z0, z1) = (tz as f32 * span - WORLD, tz as f32 * span + WORLD);
            // カメラから区画までのいちばん近い水平距離
            let nx = eye[0].clamp(x0, x1) - eye[0];
            let nz = eye[2].clamp(z0, z1) - eye[2];
            let near = (nx * nx + nz * nz).sqrt();
            if near > reach {
                continue;
            }
            if near > 1.0 {
                // 視錐台: 8 隅がすべて同じ面の外側なら映らない (スタック配列のみ)
                let corners = [
                    clip_point(m, [x0, 0.0, z0]),
                    clip_point(m, [x0, top, z0]),
                    clip_point(m, [x0, 0.0, z1]),
                    clip_point(m, [x0, top, z1]),
                    clip_point(m, [x1, 0.0, z0]),
                    clip_point(m, [x1, top, z0]),
                    clip_point(m, [x1, 0.0, z1]),
                    clip_point(m, [x1, top, z1]),
                ];
                let all_left = corners.iter().all(|c| c[0] < -c[3]);
                let all_right = corners.iter().all(|c| c[0] > c[3]);
                let all_bottom = corners.iter().all(|c| c[1] < -c[3]);
                let all_top = corners.iter().all(|c| c[1] > c[3]);
                let all_near = corners.iter().all(|c| c[2] < 0.0);
                if all_left || all_right || all_bottom || all_top || all_near {
                    continue;
                }
            }
            ranked.push((near, (tx, tz)));
        }
    }
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    ranked.truncate(MAX_TILES);
    out.extend(ranked.into_iter().map(|t| t.1));
}

/// カメラに映る区画 (区画の番号 x, z) を近い順に返す。
#[cfg(any(test, feature = "test-hooks"))]
pub fn visible_tiles(u: &CityUniform, max_height: f32) -> Vec<(i32, i32)> {
    let mut out = Vec::with_capacity(MAX_TILES);
    visible_tiles_into(u, max_height, &mut out);
    out
}

pub struct CityGeometry {
    pub seed: u32,
    /// 街の作り (確認・テスト用に残す)
    #[allow(dead_code)]
    pub profile: CityProfile,
    pub segs: Vec<CitySeg>,
    pub points: Vec<CityPoint>,
    pub faces: Vec<CityVert>,
    pub streets: Vec<Street>,
    pub landmarks: Vec<Landmark>,
    /// 高さ地図 (HMAP×HMAP、1 マス = 1 単位、区画の繰り返しで端がつながる)。
    /// 建物の屋上の高さを少し外側まで広げてならしたもの。カメラがビルを突き抜けないように使う
    hmap: Vec<f32>,
    /// いちばん高い建物の屋上
    pub max_height: f32,
    /// 地面に建つ建物の箱 (x0, x1, z0, z1, 屋上の高さ)。歌詞を刻む壁を選ぶのに使う
    pub walls: Vec<[f32; 5]>,
    /// 屋上の高さ (ならさない。0.5 単位のマス)。歌詞を街に投影するときに使う
    roofs: Vec<f32>,
    /// 線路 2 本の形 (中心, うねりの大きさ, 周波数, 位相)。電車を走らせるのに使う
    rails: [[f32; 4]; 2],
}

/// 線路の中心線 (x を -WORLD..WORLD で動かしたときの z、またはその逆)。
fn rail_curve(i: usize, s: f32, p: [f32; 4]) -> [f32; 2] {
    let w = p[0] + p[1] * (s * p[2] + p[3]).sin();
    if i == 0 { [s, w] } else { [w, s] }
}

/// 線路のうねりの周波数。街の繰り返し (2×WORLD) で端がつながるよう、周期を区画の 1/1 か 1/2 にする
fn rail_freq(rng: &mut Rng) -> f32 {
    let n = if rng.next() < 0.5 { 1.0 } else { 2.0 };
    n * std::f32::consts::PI / WORLD
}

/// 建物の箱 (x0, x1, z0, z1, 屋上の高さ) から高さ地図を作る
fn build_hmap(boxes: &[[f32; 5]]) -> Vec<f32> {
    let n = HMAP;
    let mut m = vec![0.0f32; n * n];
    let margin = 1.3;
    for b in boxes {
        let (i0, i1) = (((b[0] - margin + WORLD).floor()) as i64, ((b[1] + margin + WORLD).ceil()) as i64);
        let (j0, j1) = (((b[2] - margin + WORLD).floor()) as i64, ((b[3] + margin + WORLD).ceil()) as i64);
        for i in i0..i1 {
            for j in j0..j1 {
                let k = (i.rem_euclid(n as i64) as usize) * n + j.rem_euclid(n as i64) as usize;
                m[k] = m[k].max(b[4]);
            }
        }
    }
    // 3×3 でならす (屋上の縁で高さが急に跳ねないように)
    let mut out = vec![0.0f32; n * n];
    for i in 0..n {
        for j in 0..n {
            let mut sum = 0.0;
            for di in [n - 1, 0, 1] {
                for dj in [n - 1, 0, 1] {
                    sum += m[((i + di) % n) * n + (j + dj) % n];
                }
            }
            out[i * n + j] = sum / 9.0;
        }
    }
    out
}

/// 屋上の高さの地図 (ならさない)
fn build_roofs(boxes: &[[f32; 5]]) -> Vec<f32> {
    let n = ROOF_RES as i64;
    let k = ROOF_RES as f32 / (2.0 * WORLD);
    let mut m = vec![0.0f32; ROOF_RES * ROOF_RES];
    for b in boxes {
        let (i0, i1) = (((b[0] + WORLD) * k).ceil() as i64, ((b[1] + WORLD) * k).floor() as i64);
        let (j0, j1) = (((b[2] + WORLD) * k).ceil() as i64, ((b[3] + WORLD) * k).floor() as i64);
        for i in i0..=i1 {
            for j in j0..=j1 {
                let idx = (i.rem_euclid(n) * n + j.rem_euclid(n)) as usize;
                m[idx] = m[idx].max(b[4]);
            }
        }
    }
    m
}

impl CityGeometry {
    /// (x, z) の建物の高さ (周りに少し余裕を持たせ、なめらかにしたもの)
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        if self.hmap.is_empty() {
            return 0.0;
        }
        let n = HMAP as i64;
        let fx = x + WORLD - 0.5;
        let fz = z + WORLD - 0.5;
        let (ix, iz) = (fx.floor(), fz.floor());
        let (tx, tz) = (fx - ix, fz - iz);
        let at = |i: i64, j: i64| self.hmap[(i.rem_euclid(n) * n + j.rem_euclid(n)) as usize];
        let (i, j) = (ix as i64, iz as i64);
        let a = at(i, j) + (at(i + 1, j) - at(i, j)) * tx;
        let b = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * tx;
        a + (b - a) * tz
    }

    #[inline]
    pub fn roof_at(&self, x: f32, z: f32) -> f32 {
        if self.roofs.is_empty() {
            return 0.0;
        }
        let n = ROOF_RES as i64;
        let k = ROOF_RES as f32 / (2.0 * WORLD);
        let (i, j) = (((x + WORLD) * k).round() as i64, ((z + WORLD) * k).round() as i64);
        self.roofs[(i.rem_euclid(n) * n + j.rem_euclid(n)) as usize]
    }

    /// `o` から向き `d` (長さ 1) へ進んで、最初に建物か地面に当たるまでの距離 (`max` までに当たらなければ None)
    pub fn ray_hit(&self, o: [f32; 3], d: [f32; 3], max: f32) -> Option<f32> {
        // 建物の最高高度より上から上向きに飛ぶ光線は絶対に当たらない
        if o[1] > self.max_height + 0.5 && d[1] >= 0.0 {
            return None;
        }
        let mut t = 0.3f32;
        while t < max {
            let p = add(o, scale(d, t));
            if p[1] <= 0.0 {
                return Some(if d[1] < -1e-4 { (-o[1] / d[1]).clamp(0.0, t) } else { t });
            }
            if p[1] > self.max_height + 0.5 && d[1] >= 0.0 {
                return None;
            }
            if self.roof_at(p[0], p[2]) > p[1] {
                return Some(t);
            }
            // 近くは細かく、遠くは粗く (屋上の地図は 0.5 単位)
            t += 0.25 + t * 0.008;
        }
        None
    }

    /// 光線 `o + d t` が最初に当たる所を細かく求め直した距離と、その面の向き (屋上・路面は上、壁は x か z の向き)
    fn hit_face(&self, o: [f32; 3], d: [f32; 3], max: f32) -> Option<(f32, [f32; 3])> {
        let t1 = self.ray_hit(o, d, max)?;
        let inside = |t: f32| {
            let p = add(o, scale(d, t));
            p[1] <= 0.0 || self.roof_at(p[0], p[2]) > p[1]
        };
        // 当たる直前の外側から二分して、面の位置を 1 cm ほどまで詰める
        let (mut a, mut b) = ((t1 - 0.3 - t1 * 0.008).max(0.0), t1);
        if inside(a) {
            a = 0.0;
        }
        for _ in 0..14 {
            let m = (a + b) * 0.5;
            if inside(m) { b = m } else { a = m }
        }
        let h = add(o, scale(d, a));
        if h[1] < 0.05 {
            return Some((a, [0.0, 1.0, 0.0]));
        }
        let q = add(o, scale(d, b + 0.02));
        // 屋上か: 少し下がっても同じ高さの屋根の中なら、上から当たっている
        let roof = self.roof_at(q[0], q[2]);
        if (h[1] - roof).abs() < 0.12 && d[1] < 0.0 {
            return Some((a, [0.0, 1.0, 0.0]));
        }
        // 壁: x と z のどちらの向きに建物から抜けているか
        let sx = if d[0] > 0.0 { -1.0 } else { 1.0 };
        let sz = if d[2] > 0.0 { -1.0 } else { 1.0 };
        let out_x = self.roof_at(q[0] + sx * 0.6, q[2]) <= h[1];
        let out_z = self.roof_at(q[0], q[2] + sz * 0.6) <= h[1];
        let n = match (out_x, out_z) {
            (true, false) => [sx, 0.0, 0.0],
            (false, true) => [0.0, 0.0, sz],
            _ if d[0].abs() > d[2].abs() => [sx, 0.0, 0.0],
            _ => [0.0, 0.0, sz],
        };
        Some((a, n))
    }

    /// 刻み継ぐ 1 語を置く 1 枚の平面 (面の上の点, 法線)。字が複数の壁や段差にまたがって割れないよう、
    /// 語の真ん中の光が当たる壁・屋上・路面の平面に語全体を刻む (面からはみ出す所はその平面のまま宙に出る)。
    /// その面が斜めすぎるか、ほかのビルに隠れるときは、壁の手前にカメラへ向けた平面を立てる
    pub fn relay_plane(&self, cam: &ProjCam, panel: &LyricWall) -> ([f32; 3], [f32; 3]) {
        let far = if panel.vertical { 90.0 } else { 40.0 };
        let c = panel.center();
        let dir_c = norm(sub(c, cam.eye));
        let mut probes = [[0.0f32; 3]; 21];
        for i in 0..7 {
            let u = 0.12 + 0.76 * i as f32 / 6.0;
            for j in 0..3 {
                let v = 0.2 + 0.3 * j as f32;
                probes[i * 3 + j] = add(panel.origin, add(scale(panel.right, panel.width * u), scale(panel.up, panel.height * v)));
            }
        }
        let seen = |o: [f32; 3], n: [f32; 3]| -> f32 {
            let mut ok = 0;
            for &p in &probes {
                let d = norm(sub(p, cam.eye));
                let dn = dot(d, n);
                if dn.abs() < 1e-3 {
                    continue;
                }
                let t = dot(sub(o, cam.eye), n) / dn;
                if !(0.8..160.0).contains(&t) {
                    continue;
                }
                if self.ray_hit(cam.eye, d, t - 0.35).is_none() {
                    ok += 1;
                }
            }
            ok as f32 / probes.len() as f32
        };
        let hit = self.hit_face(cam.eye, dir_c, 160.0);
        let dist = hit.map_or(far, |h| h.0).clamp(6.0, far);
        if let Some((t, n)) = hit {
            let facing = -dot(dir_c, n);
            // 縦書きは立った面 (壁) だけ。屋上や路面に寝かせない
            if facing > 0.35 && !(panel.vertical && n[1].abs() > 0.5) {
                let o = add(add(cam.eye, scale(dir_c, t)), scale(n, 0.12));
                if seen(o, n) >= 0.85 {
                    return (o, n);
                }
            }
        }
        // 壁の手前にカメラへ向けた平面を立てる。手前のビルに隠れるなら、隠れない所まで手前に寄せる。
        // 縦書きは看板のように垂直に立てる (カメラが見下ろしていても傾けない)
        let facing_n = if panel.vertical {
            let h = [-dir_c[0], 0.0, -dir_c[2]];
            if len(h) > 0.2 { norm(h) } else { scale(dir_c, -1.0) }
        } else {
            scale(dir_c, -1.0)
        };
        let mut best = (-1.0f32, ([0.0f32; 3], [0.0f32; 3]));
        for k in [1.0f32, 0.75, 0.55, 0.4, 0.28] {
            let d = ((dist - 0.6) * k).max(5.0);
            let plane = (add(cam.eye, scale(dir_c, d)), facing_n);
            let v = seen(plane.0, plane.1);
            if v >= 0.9 {
                return plane;
            }
            if v > best.0 + 0.05 {
                best = (v, plane);
            }
        }
        best.1
    }

    /// 歌詞の点 `p` (カメラ `cam` の前の仮の面の上) を、平面 (o, n) へ `cam` から映した位置と、点の間隔の倍率 (地面より下に出ることもある)
    pub fn project_on_plane(cam: &ProjCam, plane: ([f32; 3], [f32; 3]), p: [f32; 3]) -> Option<([f32; 3], f32)> {
        let (o, n) = plane;
        let d = sub(p, cam.eye);
        let l = len(d).max(1e-3);
        let dir = scale(d, 1.0 / l);
        let dn = dot(dir, n);
        if dn.abs() < 0.05 {
            return None;
        }
        let t = dot(sub(o, cam.eye), n) / dn;
        if !(0.5..200.0).contains(&t) {
            return None;
        }
        Some((add(cam.eye, scale(dir, t)), t / l))
    }

    /// 時刻 `t` に線路を走っている電車の線画を `out` へ詰める (再利用バッファ向け)。
    /// 線路 2 本に 1 編成ずつ、途切れず走り続ける。車両は 1 両ごとに区画の中へ折り返して置く
    /// (区画をはみ出した所に置くと、元の区画が視野外で描かれないときに電車が消えるため)。
    pub fn train_segs_into(&self, t: f64, out: &mut Vec<CitySeg>) {
        const SPEED: f64 = 20.0;
        const CARS: usize = 7;
        const CAR_LEN: f32 = 3.6;
        const GAP: f32 = 0.5;
        out.clear();
        if t < 0.0 || self.walls.is_empty() {
            return;
        }
        let span = 2.0 * WORLD;
        let (hw, y0, y1) = (0.62f32, 0.12f32, 1.25f32);
        for ri in 0..2 {
            let rp = self.rails[ri];
            let dir = if hash01(self.seed ^ 0x51DE, ri as u32) < 0.5 { 1.0f32 } else { -1.0 };
            let s0 = hash01(self.seed ^ 0xC0DE, ri as u32) as f64 * span as f64;
            // 長い再生でも精度が落ちないよう、先頭の位置は f64 で 1 区画の中へ折り返す
            let head = ((s0 + dir as f64 * SPEED * t).rem_euclid(span as f64)) as f32 - WORLD;
            for car in 0..CARS {
                let sa = head - dir * (car as f32 * (CAR_LEN + GAP));
                let sb = sa - dir * CAR_LEN;
                // 車両の中央が区画に入るよう、両端を同じだけずらす (線路の形は区画の周期でつながる)
                let shift = (((sa + sb) * 0.5) / span).round() * span;
                let at = |sv: f32| -> [f32; 2] { rail_curve(ri, sv - shift, rp) };
                let (a, b) = (at(sa), at(sb));
                let (dx, dz) = (a[0] - b[0], a[1] - b[1]);
                let l = (dx * dx + dz * dz).sqrt().max(1e-4);
                let (nx, nz) = (-dz / l * hw, dx / l * hw);
                let corner = |p: [f32; 2], side: f32, y: f32| [p[0] + nx * side, y, p[1] + nz * side];
                let mut edge = |p: [f32; 3], q: [f32; 3]| {
                    out.push(CitySeg { a: [p[0], p[1], p[2], LAYER_RAIL], b: [q[0], q[1], q[2], 5.0], c: [0.0; 4] })
                };
                for y in [y0, y1] {
                    for side in [-1.0f32, 1.0] {
                        edge(corner(a, side, y), corner(b, side, y));
                    }
                    edge(corner(a, -1.0, y), corner(a, 1.0, y));
                    edge(corner(b, -1.0, y), corner(b, 1.0, y));
                }
                for side in [-1.0f32, 1.0] {
                    edge(corner(a, side, y0), corner(a, side, y1));
                    edge(corner(b, side, y0), corner(b, side, y1));
                    // 窓の並び
                    let ym = y0 + (y1 - y0) * 0.62;
                    edge(corner(a, side, ym), corner(b, side, ym));
                }
            }
        }
    }

    /// 時刻 `t` に線路を走っている電車の線画 (区画の座標。区画ごとに敷き直して描く)。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn train_segs(&self, t: f64) -> Vec<CitySeg> {
        let mut out = Vec::with_capacity(2 * 98);
        self.train_segs_into(t, &mut out);
        out
    }

    /// 曲の種から街を組み立てる。同じ種なら毎回同じ街。
    pub fn generate(seed: u32, prof: &CityProfile) -> Self {
        let mut rng = Rng(hash_u32(seed) | 1);
        let mut segs: Vec<CitySeg> = Vec::with_capacity(48_000);
        let mut points: Vec<CityPoint> = Vec::with_capacity(MAX_POINTS + AGENTS);
        let mut faces: Vec<CityVert> = Vec::with_capacity(40_000);
        let mut streets: Vec<Street> = Vec::new();
        let seg = |segs: &mut Vec<CitySeg>, a: [f32; 3], b: [f32; 3], layer: f32, kind: f32| {
            segs.push(CitySeg { a: [a[0], a[1], a[2], layer], b: [b[0], b[1], b[2], kind], c: [0.0; 4] });
        };

        // ── 街路の格子 (間隔に揺らぎ。何本かに 1 本は大通り) ──
        let grid = |rng: &mut Rng| {
            let mut v = vec![-WORLD];
            let mut x = -WORLD;
            loop {
                x += rng.range(8.5, 15.0) * prof.block;
                if x > WORLD - 6.0 {
                    break;
                }
                v.push(x);
            }
            v.push(WORLD);
            v
        };
        let xs = grid(&mut rng);
        let zs = grid(&mut rng);
        let mut wide_x: Vec<f32> = xs.iter().enumerate().map(|(i, _)| if i % 3 == 1 || rng.next() < prof.avenues { 3.0 } else { 1.6 }).collect();
        let mut wide_z: Vec<f32> = zs.iter().enumerate().map(|(i, _)| if i % 3 == 2 || rng.next() < prof.avenues { 3.0 } else { 1.6 }).collect();
        // 街は 2×WORLD ごとに繰り返して敷き詰める (無限に続いて見えるように)。
        // 端の通りは隣の区画の最初の通りと同じものなので、幅をそろえて 1 本だけ描く
        let (lx, lz) = (wide_x.len() - 1, wide_z.len() - 1);
        wide_x[lx] = wide_x[0];
        wide_z[lz] = wide_z[0];
        for (i, &x) in xs.iter().enumerate().take(lx) {
            streets.push(Street { a: [x, -WORLD], b: [x, WORLD], width: wide_x[i] });
        }
        for (i, &z) in zs.iter().enumerate().take(lz) {
            streets.push(Street { a: [-WORLD, z], b: [WORLD, z], width: wide_z[i] });
        }

        // ── 線路 2 本 (ゆるい曲線、複線) ──
        let rail_params: [[f32; 4]; 2] = [
            [rng.range(-0.4, 0.4) * WORLD, rng.range(4.0, 12.0) * prof.rail_swing, rail_freq(&mut rng), rng.range(0.0, std::f32::consts::TAU)],
            [rng.range(-0.4, 0.4) * WORLD, rng.range(4.0, 12.0) * prof.rail_swing, rail_freq(&mut rng), rng.range(0.0, std::f32::consts::TAU)],
        ];
        // 建物を置かない帯 (線路と高架の中心線を細かく刻んだ点, 中心線から空ける幅)
        let mut keep_clear: Vec<([f32; 2], f32)> = Vec::new();
        let mut clear_line = |p: [f32; 2], q: [f32; 2], half: f32| {
            let n = ((q[0] - p[0]).hypot(q[1] - p[1]) / 0.4).ceil().max(1.0) as usize;
            for i in 0..=n {
                let u = i as f32 / n as f32;
                keep_clear.push(([p[0] + (q[0] - p[0]) * u, p[1] + (q[1] - p[1]) * u], half));
            }
        };
        for (ri, rp) in rail_params.iter().enumerate() {
            let n = 96;
            let mut prev: Option<[f32; 2]> = None;
            for k in 0..=n {
                let s = -WORLD + 2.0 * WORLD * k as f32 / n as f32;
                let c = rail_curve(ri, s, *rp);
                if let Some(p) = prev {
                    // 複線 (±0.7) と電車の車幅 (0.62) にすき間を足した分
                    clear_line(p, c, 1.6);
                    let (dx, dz) = (c[0] - p[0], c[1] - p[1]);
                    let l = (dx * dx + dz * dz).sqrt().max(1e-4);
                    let (nx, nz) = (-dz / l, dx / l);
                    for off in [-0.55f32, -0.25, 0.25, 0.55] {
                        seg(&mut segs, [p[0] + nx * off, 0.05, p[1] + nz * off], [c[0] + nx * off, 0.05, c[1] + nz * off], LAYER_RAIL, 3.0);
                    }
                    // 枕木の代わりに細かい横線
                    if k % 2 == 0 {
                        seg(&mut segs, [c[0] - nx * 0.7, 0.04, c[1] - nz * 0.7], [c[0] + nx * 0.7, 0.04, c[1] + nz * 0.7], LAYER_RAIL, 3.0);
                    }
                }
                prev = Some(c);
            }
        }

        // ── 道路 (縁石の 2 本線) と地図の格子 ──
        for st in &streets {
            let (dx, dz) = (st.b[0] - st.a[0], st.b[1] - st.a[1]);
            let l = (dx * dx + dz * dz).sqrt().max(1e-4);
            let (nx, nz) = (-dz / l, dx / l);
            let n = (l / 6.0).ceil() as usize;
            for k in 0..n {
                let (u0, u1) = (k as f32 / n as f32, (k + 1) as f32 / n as f32);
                let p0 = [st.a[0] + dx * u0, st.a[1] + dz * u0];
                let p1 = [st.a[0] + dx * u1, st.a[1] + dz * u1];
                for side in [-1.0f32, 1.0] {
                    let o = side * st.width * 0.5;
                    seg(&mut segs, [p0[0] + nx * o, 0.02, p0[1] + nz * o], [p1[0] + nx * o, 0.02, p1[1] + nz * o], LAYER_ROAD, 2.0);
                }
                // 大通りの中央の破線
                if st.width > 2.5 && k % 2 == 0 {
                    seg(&mut segs, [p0[0], 0.02, p0[1]], [(p0[0] + p1[0]) * 0.5, 0.02, (p0[1] + p1[1]) * 0.5], LAYER_ROAD, 2.0);
                }
            }
        }
        // 大通りの交差点に横断歩道 (ゼブラライン) を敷く
        for (ix, &x) in xs.iter().enumerate().take(lx) {
            if wide_x[ix] < 2.5 {
                continue;
            }
            for (iz, &z) in zs.iter().enumerate().take(lz) {
                if wide_z[iz] < 2.5 {
                    continue;
                }
                let hx = wide_x[ix] * 0.5;
                let hz = wide_z[iz] * 0.5;
                for s in -2..=2 {
                    let off = s as f32 * 0.42;
                    // 南北横断歩道
                    for side in [-1.0f32, 1.0] {
                        let zz = z + side * (hz + 0.45);
                        seg(&mut segs, [x + off, 0.03, zz - 0.35], [x + off, 0.03, zz + 0.35], LAYER_ROAD, 2.0);
                    }
                    // 東西横断歩道
                    for side in [-1.0f32, 1.0] {
                        let xx = x + side * (hx + 0.45);
                        seg(&mut segs, [xx - 0.35, 0.03, z + off], [xx + 0.35, 0.03, z + off], LAYER_ROAD, 2.0);
                    }
                }
            }
        }
        // 街区を斜めに貫く高架ハイウェイ (平行 2 車線 + 橋脚)。区画の継ぎ目で隣の区画の道路につながる
        {
            let n = 64usize;
            let deck_y = 1.65f32;
            let amp = rng.range(5.0, 11.0);
            let phase = rng.range(0.0, std::f32::consts::TAU);
            let mut prev: Option<[f32; 2]> = None;
            for k in 0..=n {
                let cur = highway_point(k as f32 / n as f32, amp, phase);
                if let Some(p0) = prev {
                    // 2 車線 (±0.75) と橋脚にすき間を足した分
                    clear_line(p0, cur, 1.5);
                    let (dx, dz) = (cur[0] - p0[0], cur[1] - p0[1]);
                    let l = (dx * dx + dz * dz).sqrt().max(1e-4);
                    let (nx, nz) = (-dz / l, dx / l);
                    for off in [-0.75f32, 0.0, 0.75] {
                        seg(&mut segs, [p0[0] + nx * off, deck_y, p0[1] + nz * off], [cur[0] + nx * off, deck_y, cur[1] + nz * off], LAYER_RAIL, 3.0);
                    }
                    if k % 6 == 0 {
                        for side in [-0.65f32, 0.65] {
                            seg(&mut segs, [cur[0] + nx * side, 0.0, cur[1] + nz * side], [cur[0] + nx * side, deck_y, cur[1] + nz * side], LAYER_RAIL, 2.0);
                        }
                    }
                }
                prev = Some(cur);
            }
        }
        // 地図の格子 (区画の繰り返しで切れ目なくつながる間隔)
        for k in 0..6 {
            let g = -WORLD + 2.0 * WORLD * k as f32 / 6.0;
            seg(&mut segs, [g, 0.0, -WORLD], [g, 0.0, WORLD], LAYER_ROAD, 4.0);
            seg(&mut segs, [-WORLD, 0.0, g], [WORLD, 0.0, g], LAYER_ROAD, 4.0);
        }

        // ── 建物 ──
        // 高層が集まる中心 (曲のセクションごとに 1 か所。山場ほど高い)。
        // 区画の繰り返しの境目をまたいでも途切れないよう、距離は周期で測る
        let centers: Vec<([f32; 2], f32, f32)> = prof
            .clusters
            .iter()
            .map(|&(k, spread)| ([rng.range(-0.8, 0.8) * WORLD, rng.range(-0.8, 0.8) * WORLD], rng.range(10.0, 18.0) * spread, k))
            .collect();
        let wrap = |d: f32| d - (d / (2.0 * WORLD)).round() * 2.0 * WORLD;
        // 箱 (x0, x1, z0, z1) が線路・高架の帯にかかるか (区画の繰り返しで隣から来る分も見る)
        let on_track = |x0: f32, x1: f32, z0: f32, z1: f32| {
            let (cx, cz, hx, hz) = ((x0 + x1) * 0.5, (z0 + z1) * 0.5, (x1 - x0) * 0.5, (z1 - z0) * 0.5);
            keep_clear.iter().any(|&(q, m)| wrap(q[0] - cx).abs() < hx + m && wrap(q[1] - cz).abs() < hz + m)
        };
        let density = |p: [f32; 2]| {
            centers
                .iter()
                .map(|(c, r, k)| k * (-(wrap(p[0] - c[0]).powi(2) + wrap(p[1] - c[1]).powi(2)) / (2.0 * r * r)).exp())
                .fold(0.0f32, f32::max)
                .min(1.6)
        };
        struct Bld {
            x0: f32,
            x1: f32,
            z0: f32,
            z1: f32,
            y0: f32,
            y1: f32,
            id: u32,
        }
        let mut blds: Vec<Bld> = Vec::new();
        let mut id = 0u32;
        for i in 0..xs.len() - 1 {
            for j in 0..zs.len() - 1 {
                let bx0 = xs[i] + wide_x[i] * 0.5 + 0.4;
                let bx1 = xs[i + 1] - wide_x[i + 1] * 0.5 - 0.4;
                let bz0 = zs[j] + wide_z[j] * 0.5 + 0.4;
                let bz1 = zs[j + 1] - wide_z[j + 1] * 0.5 - 0.4;
                if bx1 - bx0 < 2.0 || bz1 - bz0 < 2.0 {
                    continue;
                }
                // 公園・広場 (建物を置かない)
                if rng.next() < prof.parks {
                    continue;
                }
                let nx = ((bx1 - bx0) / (rng.range(3.5, 7.0) * prof.lot)).round().max(1.0) as usize;
                let nz = ((bz1 - bz0) / (rng.range(3.5, 7.0) * prof.lot)).round().max(1.0) as usize;
                for a in 0..nx {
                    for b in 0..nz {
                        let lx0 = bx0 + (bx1 - bx0) * a as f32 / nx as f32;
                        let lx1 = bx0 + (bx1 - bx0) * (a + 1) as f32 / nx as f32;
                        let lz0 = bz0 + (bz1 - bz0) * b as f32 / nz as f32;
                        let lz1 = bz0 + (bz1 - bz0) * (b + 1) as f32 / nz as f32;
                        let ins = rng.range(0.18, 0.55);
                        let (x0, x1, z0, z1) = (lx0 + ins, lx1 - ins, lz0 + ins, lz1 - ins);
                        if x1 - x0 < 0.8 || z1 - z0 < 0.8 {
                            continue;
                        }
                        if on_track(x0, x1, z0, z1) {
                            continue;
                        }
                        let c = [(x0 + x1) * 0.5, (z0 + z1) * 0.5];
                        let d = density(c);
                        let r = rng.next();
                        let mut h = (0.6 + 2.2 * rng.next() + d * 30.0 * r.powf(1.6) + if r > 0.985 { 12.0 } else { 0.0 }) * prof.height;
                        if let Some(cl) = &prof.clearing {
                            match cl.limit(x0, x1, z0, z1) {
                                None => continue,
                                Some(cap) => h = h.min(cap * (0.5 + 0.5 * hash01(id, 91))),
                            }
                        }
                        blds.push(Bld { x0, x1, z0, z1, y0: 0.0, y1: h, id });
                        // 高い建物は上に細い塔を載せる
                        if h > 9.0 && rng.next() < 0.2 + 0.6 * prof.spire {
                            let k = rng.range(0.15, 0.32);
                            let (w, dd) = ((x1 - x0) * k, (z1 - z0) * k);
                            blds.push(Bld {
                                x0: x0 + w,
                                x1: x1 - w,
                                z0: z0 + dd,
                                z1: z1 - dd,
                                y0: h,
                                y1: h + h * rng.range(0.1, 0.25 + 0.35 * prof.spire),
                                id,
                            });
                        }
                        id += 1;
                    }
                }
            }
        }

        // スペアナの帯域: 高い建物ほど高い音。並べ替えはせず、高さの順位に少し揺らぎを足して割り当てる
        let mut top_of: std::collections::HashMap<u32, f32> = std::collections::HashMap::with_capacity(id as usize);
        for b in &blds {
            let e = top_of.entry(b.id).or_insert(0.0);
            *e = e.max(b.y1);
        }
        let mut tops: Vec<f32> = top_of.values().copied().collect();
        tops.sort_by(f32::total_cmp);
        let band_of = |id: u32| -> (f32, f32) {
            let top = top_of.get(&id).copied().unwrap_or(1.0);
            let q = tops.partition_point(|&x| x < top) as f32 / tops.len().max(1) as f32;
            let band = (q * (SPEC_BANDS as f32 - 1.0) + (hash01(id, 41) - 0.5) * 3.0).round().clamp(0.0, SPEC_BANDS as f32 - 1.0);
            (top, band)
        };

        // 建物の稜線・階の線・面
        let floor = 1.1f32;
        for bd in &blds {
            let (top, band) = band_of(bd.id);
            let seg_from = segs.len();
            let (x0, x1, z0, z1, y0, y1) = (bd.x0, bd.x1, bd.z0, bd.z1, bd.y0, bd.y1);
            let c = [[x0, z0], [x1, z0], [x1, z1], [x0, z1]];
            for k in 0..4 {
                let (p, q) = (c[k], c[(k + 1) % 4]);
                seg(&mut segs, [p[0], y0, p[1]], [q[0], y0, q[1]], LAYER_BUILDING, 0.0);
                seg(&mut segs, [p[0], y1, p[1]], [q[0], y1, q[1]], LAYER_BUILDING, 0.0);
                seg(&mut segs, [p[0], y0, p[1]], [p[0], y1, p[1]], LAYER_BUILDING, 0.0);
            }
            let h = y1 - y0;
            let n_floor = ((h / floor).floor() as usize).min(18);
            if n_floor >= 2 {
                let step = h / (n_floor as f32);
                for f in 1..n_floor {
                    let y = y0 + step * f as f32;
                    for k in 0..4 {
                        let (p, q) = (c[k], c[(k + 1) % 4]);
                        seg(&mut segs, [p[0], y, p[1]], [q[0], y, q[1]], LAYER_BUILDING, 1.0);
                    }
                }
            }
            for s in &mut segs[seg_from..] {
                s.c = [top, band, 0.0, 0.0];
            }
            let r = hash01(bd.id, 7);
            let mut quad = |a: [f32; 3], b: [f32; 3], cc: [f32; 3], d: [f32; 3]| {
                for v in [a, b, cc, a, cc, d] {
                    faces.push(CityVert { p: [v[0], v[1], v[2], r], b: [top, band, 0.0, 0.0] });
                }
            };
            quad([x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]);
            quad([x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]);
            quad([x1, y0, z1], [x0, y0, z1], [x0, y1, z1], [x1, y1, z1]);
            quad([x0, y0, z1], [x0, y0, z0], [x0, y1, z0], [x0, y1, z1]);
            quad([x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]);
        }

        // 壁面・屋上の点 (走査が通った直後に光の粒として見せる)。上限に収まるよう間隔を決める
        let area: f32 = blds.iter().map(|b| 2.0 * ((b.x1 - b.x0) + (b.z1 - b.z0)) * (b.y1 - b.y0) + (b.x1 - b.x0) * (b.z1 - b.z0)).sum();
        let street_len: f32 = streets.iter().map(|s| ((s.b[0] - s.a[0]).powi(2) + (s.b[1] - s.a[1]).powi(2)).sqrt() * s.width).sum();
        let sp = ((area + street_len) / (MAX_POINTS as f32 * 0.92)).sqrt().max(0.32);
        for bd in &blds {
            let faces4 = [
                ([bd.x0, bd.z0], [bd.x1, bd.z0], [0.0, -1.0]),
                ([bd.x1, bd.z0], [bd.x1, bd.z1], [1.0, 0.0]),
                ([bd.x1, bd.z1], [bd.x0, bd.z1], [0.0, 1.0]),
                ([bd.x0, bd.z1], [bd.x0, bd.z0], [-1.0, 0.0]),
            ];
            let h = bd.y1 - bd.y0;
            for (a, b, n) in faces4 {
                let w = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
                let (nc, nr) = ((w / sp).ceil() as usize, (h / sp).ceil() as usize);
                for ci in 0..nc {
                    for ri in 0..nr {
                        if points.len() >= MAX_POINTS {
                            break;
                        }
                        let u = (ci as f32 + rng.range(0.2, 0.8)) / nc as f32;
                        let y = bd.y0 + (ri as f32 + rng.range(0.2, 0.8)) / nr as f32 * h;
                        let x = a[0] + (b[0] - a[0]) * u + n[0] * 0.03;
                        let z = a[1] + (b[1] - a[1]) * u + n[1] * 0.03;
                        points.push(CityPoint { p: [x, y, z, 0.0], v: [n[0], n[1], rng.next(), LAYER_BUILDING] });
                    }
                }
            }
            let (nc, nr) = (((bd.x1 - bd.x0) / sp).ceil() as usize, ((bd.z1 - bd.z0) / sp).ceil() as usize);
            for ci in 0..nc {
                for ri in 0..nr {
                    if points.len() >= MAX_POINTS {
                        break;
                    }
                    let x = bd.x0 + (ci as f32 + rng.range(0.2, 0.8)) / nc as f32 * (bd.x1 - bd.x0);
                    let z = bd.z0 + (ri as f32 + rng.range(0.2, 0.8)) / nr as f32 * (bd.z1 - bd.z0);
                    points.push(CityPoint { p: [x, bd.y1 + 0.02, z, 1.0], v: [0.0, 0.0, rng.next(), LAYER_BUILDING] });
                }
            }
        }
        // 路面の点
        for st in &streets {
            let (dx, dz) = (st.b[0] - st.a[0], st.b[1] - st.a[1]);
            let l = (dx * dx + dz * dz).sqrt().max(1e-4);
            let (nx, nz) = (-dz / l, dx / l);
            let n = (l * st.width / (sp * sp)) as usize;
            for _ in 0..n {
                if points.len() >= MAX_POINTS {
                    break;
                }
                let u = rng.next();
                let o = (rng.next() - 0.5) * st.width;
                points.push(CityPoint {
                    p: [st.a[0] + dx * u + nx * o, 0.03, st.a[1] + dz * u + nz * o, 4.0],
                    v: [0.0, 0.0, rng.next(), LAYER_ROAD],
                });
            }
        }

        // 人と車 (道路に沿って行き来する)
        for _ in 0..AGENTS {
            let st = streets[(rng.next() * streets.len() as f32) as usize % streets.len()];
            let car = rng.next() < prof.cars;
            let (dx, dz) = (st.b[0] - st.a[0], st.b[1] - st.a[1]);
            let l = (dx * dx + dz * dz).sqrt().max(1e-4);
            let (nx, nz) = (-dz / l, dx / l);
            // 人は歩道 (縁の近く)、車は車道
            let o = if car {
                (rng.next() - 0.5) * st.width * 0.7
            } else {
                (if rng.next() < 0.5 { -0.5 } else { 0.5 }) * st.width * rng.range(0.8, 1.15)
            };
            let u0 = rng.next();
            let span = rng.range(0.08, 0.35);
            let u1 = (u0 + span * if rng.next() < 0.5 { -1.0 } else { 1.0 }).clamp(0.0, 1.0);
            let a = [st.a[0] + dx * u0 + nx * o, st.a[1] + dz * u0 + nz * o];
            let b = [st.a[0] + dx * u1 + nx * o, st.a[1] + dz * u1 + nz * o];
            let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt().max(0.5);
            let speed = if car { rng.range(2.5, 5.5) } else { rng.range(0.25, 0.6) } * prof.pace / len;
            points.push(CityPoint { p: [a[0], 0.12, a[1], if car { 3.0 } else { 2.0 }], v: [b[0], b[1], speed, rng.next()] });
        }

        // 目印: 高い建物の屋上 (top_of から O(1) で屋上の高さを引く)
        let mut tall: Vec<&Bld> = blds.iter().filter(|b| b.y0 == 0.0).collect();
        tall.sort_by(|a, b| b.y1.total_cmp(&a.y1));
        let mut landmarks: Vec<Landmark> = Vec::new();
        for b in tall {
            let c = [(b.x0 + b.x1) * 0.5, (b.z0 + b.z1) * 0.5];
            // 近すぎる目印は省く (起点がばらけるように)
            if landmarks.iter().any(|l| (l.pos[0] - c[0]).powi(2) + (l.pos[2] - c[1]).powi(2) < 18.0 * 18.0) {
                continue;
            }
            let top = top_of.get(&b.id).copied().unwrap_or(b.y1);
            landmarks.push(Landmark { pos: [c[0], top, c[1]] });
            if landmarks.len() >= 12 {
                break;
            }
        }
        if landmarks.is_empty() {
            landmarks.push(Landmark { pos: [0.0, 4.0, 0.0] });
        }

        let boxes: Vec<[f32; 5]> = blds.iter().map(|b| [b.x0, b.x1, b.z0, b.z1, b.y1]).collect();
        let hmap = build_hmap(&boxes);
        let max_height = tops.last().copied().unwrap_or(10.0);
        let walls: Vec<[f32; 5]> = blds.iter().filter(|b| b.y0 == 0.0).map(|b| [b.x0, b.x1, b.z0, b.z1, b.y1]).collect();
        let roofs = build_roofs(&boxes);
        Self { seed, profile: prof.clone(), segs, points, faces, streets, landmarks, hmap, max_height, walls, roofs, rails: rail_params }
    }
}

/// 高架ハイウェイの中心線上の点 (u = 0..1 で区画の端から端まで)。
/// 区画は 2×WORLD ごとに繰り返すので、傾きを 1 (x も z も 2×WORLD 進む) にし、うねりも 1 周期にして、
/// 端 (u = 1) が斜め隣の区画の始まり (u = 0) とぴったり重なるようにする (継ぎ目で道路が途切れない)。
fn highway_point(u: f32, amp: f32, phase: f32) -> [f32; 2] {
    let s = -WORLD + 2.0 * WORLD * u;
    let curve = (u * std::f32::consts::TAU + phase).sin() * amp;
    [s, s + curve]
}

#[cfg(test)]
mod highway_tests {
    use super::*;

    #[test]
    fn highway_joins_the_next_tile() {
        let span = 2.0 * WORLD;
        for (amp, phase) in [(5.0f32, 0.0f32), (11.0, 1.3), (8.0, 4.9)] {
            let a = highway_point(1.0, amp, phase);
            let b = highway_point(0.0, amp, phase);
            assert!((a[0] - (b[0] + span)).abs() < 1e-3 && (a[1] - (b[1] + span)).abs() < 1e-3, "{a:?} vs {b:?}");
            // 継ぎ目で向きも変わらない (折れ曲がらない)
            let da = [a[0] - highway_point(0.99, amp, phase)[0], a[1] - highway_point(0.99, amp, phase)[1]];
            let db = [highway_point(0.01, amp, phase)[0] - b[0], highway_point(0.01, amp, phase)[1] - b[1]];
            assert!((da[0] - db[0]).abs() < 0.05 && (da[1] - db[1]).abs() < 0.05, "{da:?} vs {db:?}");
        }
    }
}
