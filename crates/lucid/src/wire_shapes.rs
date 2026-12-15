//! ワイヤーの形を作る。どの形も原点中心・半径 1 前後の 3D の折れ線の集まりとして返す。
//!
//! 時間で動く形 (雨が落ちる・波がうねる・炎が揺れる) は、毎フレーム `t` を受け取って作り直す。
//! 点の数は数百〜千程度なので、毎フレーム作っても負荷は小さい。

use lucid_core::score::WireShape;
use lucid_core::sketch::{CustomGeom, Motion, Prim, Symmetry, WirePrim};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, Default)]
pub struct V3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

pub const fn v3(x: f32, y: f32, z: f32) -> V3 {
    V3 { x, y, z }
}

impl V3 {
    pub fn add(self, o: V3) -> V3 {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
    pub fn sub(self, o: V3) -> V3 {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
    pub fn scale(self, k: f32) -> V3 {
        v3(self.x * k, self.y * k, self.z * k)
    }
    pub fn len(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }
    pub fn norm(self) -> V3 {
        let l = self.len();
        if l < 1e-6 { v3(0.0, 1.0, 0.0) } else { self.scale(1.0 / l) }
    }
    pub fn rot_y(self, a: f32) -> V3 {
        let (s, c) = a.sin_cos();
        v3(c * self.x + s * self.z, self.y, -s * self.x + c * self.z)
    }
    pub fn rot_x(self, a: f32) -> V3 {
        let (s, c) = a.sin_cos();
        v3(self.x, c * self.y - s * self.z, s * self.y + c * self.z)
    }
    pub fn rot_z(self, a: f32) -> V3 {
        let (s, c) = a.sin_cos();
        v3(c * self.x - s * self.y, s * self.x + c * self.y, self.z)
    }
}

/// 1 本の折れ線。`u` は色のグラデーション位置 (0..1)。
pub struct Poly {
    pub pts: Vec<V3>,
    pub u: f32,
}

/// 形を作るときに使う、音の今の状態。
pub struct ShapeEnv<'a> {
    pub t: f32,
    pub energy: f32,
    pub low: f32,
    pub beat: f32,
    pub spectrum: &'a [f32; 64],
}

/// 再現性のある乱数 (同じ歌詞なら同じ形にするため)。
pub struct Rng(u32);
impl Rng {
    pub fn new(seed: u32) -> Self {
        Rng(seed | 1)
    }
    pub fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
}

fn circle(center: V3, r: f32, n: usize, plane: u8) -> Vec<V3> {
    (0..=n)
        .map(|i| {
            let a = TAU * i as f32 / n as f32;
            let (c, s) = (a.cos() * r, a.sin() * r);
            center.add(match plane {
                0 => v3(c, s, 0.0), // XY
                1 => v3(c, 0.0, s), // XZ
                _ => v3(0.0, c, s), // YZ
            })
        })
        .collect()
}

fn line(a: V3, b: V3) -> Vec<V3> {
    vec![a, b]
}

pub fn generate(shape: WireShape, seed: u32, env: &ShapeEnv) -> Vec<Poly> {
    let mut rng = Rng::new(seed);
    let t = env.t;
    let mut out: Vec<Vec<V3>> = Vec::new();
    match shape {
        WireShape::Rain => {
            for _ in 0..70 {
                let (x, z, ph, sp) = (rng.range(-1.7, 1.7), rng.range(-1.0, 1.0), rng.f(), rng.range(0.7, 1.3));
                let y = 1.4 - ((ph + t * 0.55 * sp) % 1.0) * 2.8;
                out.push(line(v3(x, y, z), v3(x - 0.02, y - 0.16 * sp, z)));
            }
            for _ in 0..5 {
                let (x, z, ph) = (rng.range(-1.2, 1.2), rng.range(-0.8, 0.8), rng.f());
                let k = (ph + t * 0.45) % 1.0;
                out.push(circle(v3(x, -1.15, z), 0.05 + 0.45 * k, 28, 1));
            }
        }
        WireShape::Snowflake => {
            for arm in 0..6 {
                let a = TAU * arm as f32 / 6.0 + t * 0.1;
                let dir = v3(a.cos(), a.sin(), 0.0);
                out.push(line(v3(0.0, 0.0, 0.0), dir));
                for (pos, len) in [(0.35, 0.28), (0.6, 0.22), (0.82, 0.12)] {
                    let base = dir.scale(pos);
                    for side in [-1.0f32, 1.0] {
                        let b = a + side * PI / 3.0;
                        out.push(line(base, base.add(v3(b.cos() * len, b.sin() * len, 0.0))));
                    }
                }
            }
            out.push(circle(v3(0.0, 0.0, 0.0), 0.18, 6, 0));
            for i in 0..10 {
                let (x, ph) = (rng.range(-1.7, 1.7), rng.f());
                let y = 1.3 - ((ph + t * 0.08) % 1.0) * 2.6;
                let mut c = circle(v3(x + 0.1 * (t + i as f32).sin(), y, rng.range(-0.6, 0.6)), 0.05, 6, 0);
                c.iter_mut().for_each(|p| *p = p.rot_y(t + i as f32));
                out.push(c);
            }
        }
        WireShape::Star => {
            let star = |z: f32| -> Vec<V3> {
                (0..=10)
                    .map(|i| {
                        let a = PI / 2.0 + TAU * i as f32 / 10.0;
                        let r = if i % 2 == 0 { 1.0 } else { 0.42 };
                        v3(a.cos() * r, a.sin() * r, z)
                    })
                    .collect()
            };
            let (front, back) = (star(0.18), star(-0.18));
            for i in (0..10).step_by(2) {
                out.push(line(front[i], back[i]));
                out.push(line(front[i], v3(0.0, 0.0, 0.55)));
                out.push(line(back[i], v3(0.0, 0.0, -0.55)));
            }
            out.push(front);
            out.push(back);
            for _ in 0..8 {
                let c = v3(rng.range(-1.6, 1.6), rng.range(-1.0, 1.0), rng.range(-0.8, 0.8));
                let s = 0.05 + 0.04 * (t * 3.0 + c.x * 7.0).sin().abs();
                out.push(line(c.add(v3(-s, 0.0, 0.0)), c.add(v3(s, 0.0, 0.0))));
                out.push(line(c.add(v3(0.0, -s, 0.0)), c.add(v3(0.0, s, 0.0))));
            }
        }
        WireShape::Moon => {
            let r = 0.8;
            for i in 1..7 {
                let lat = -PI / 2.0 + PI * i as f32 / 7.0;
                out.push(circle(v3(0.0, r * lat.sin(), 0.0), r * lat.cos(), 40, 1));
            }
            for i in 0..10 {
                let mut c = circle(v3(0.0, 0.0, 0.0), r, 40, 0);
                let a = PI * i as f32 / 10.0;
                c.iter_mut().for_each(|p| *p = p.rot_y(a));
                out.push(c);
            }
            let mut ring = circle(v3(0.0, 0.0, 0.0), 1.35, 64, 1);
            ring.iter_mut().for_each(|p| *p = p.rot_x(0.35));
            out.push(ring);
        }
        WireShape::Sun | WireShape::Burst => {
            let r = if shape == WireShape::Sun { 0.62 } else { 0.72 + 0.12 * env.beat };
            out.extend(icosphere_edges(r));
            let rays = if shape == WireShape::Sun { 36 } else { 22 };
            for i in 0..rays {
                // 黄金角で球面に散らす
                let k = (i as f32 + 0.5) / rays as f32;
                let (phi, th) = ((1.0 - 2.0 * k).acos(), PI * (1.0 + 5f32.sqrt()) * i as f32);
                let d = v3(phi.sin() * th.cos(), phi.cos(), phi.sin() * th.sin());
                let band = env.spectrum[(i * 64 / rays).min(63)];
                let len = if shape == WireShape::Sun { 0.25 + 0.6 * band } else { 0.3 + 0.9 * band * (0.5 + env.energy) };
                out.push(line(d.scale(r + 0.08), d.scale(r + 0.08 + len)));
            }
        }
        WireShape::Waves => {
            let (nx, nz) = (26, 12);
            let h = |x: f32, z: f32| -0.25 + (0.16 + 0.12 * env.low) * (x * 2.4 + t * 1.5).sin() * (z * 1.8 + t * 0.9).cos() + 0.05 * (x * 6.0 - t * 3.0).sin();
            for j in 0..=nz {
                let z = -1.2 + 2.4 * j as f32 / nz as f32;
                out.push((0..=nx).map(|i| { let x = -1.7 + 3.4 * i as f32 / nx as f32; v3(x, h(x, z), z) }).collect());
            }
            for i in (0..=nx).step_by(2) {
                let x = -1.7 + 3.4 * i as f32 / nx as f32;
                out.push((0..=nz).map(|j| { let z = -1.2 + 2.4 * j as f32 / nz as f32; v3(x, h(x, z), z) }).collect());
            }
        }
        WireShape::Flame => {
            let n = 16;
            for i in 0..n {
                let a = TAU * i as f32 / n as f32;
                let r0 = 0.5 + 0.1 * rng.f();
                let h = 1.2 + 0.6 * env.energy + 0.3 * rng.f();
                let k = 16;
                out.push(
                    (0..=k)
                        .map(|j| {
                            let f = j as f32 / k as f32;
                            let r = r0 * (1.0 - f).powf(0.8);
                            let sway = 0.18 * f * (t * 4.0 + i as f32 * 1.7 + f * 6.0).sin();
                            v3(r * a.cos() + sway, -0.9 + h * f, r * a.sin() + 0.5 * sway)
                        })
                        .collect(),
                );
            }
            for j in 0..4 {
                let y = -0.9 + 0.25 * j as f32;
                out.push(circle(v3(0.0, y, 0.0), 0.5 * (1.0 - 0.18 * j as f32), 32, 1));
            }
        }
        WireShape::Flower => {
            for (layer, (k, rad, rot)) in [(5.0f32, 1.0f32, 0.0f32), (5.0, 0.72, 0.31), (8.0, 0.45, 0.0)].into_iter().enumerate() {
                let n = 220;
                out.push(
                    (0..=n)
                        .map(|i| {
                            let a = TAU * i as f32 / n as f32;
                            let r = rad * (k * a / 2.0).cos().abs().powf(0.6);
                            let z = 0.35 * (r / rad).powi(2) - 0.1 * layer as f32;
                            v3(r * (a + rot).cos(), r * (a + rot).sin(), z)
                        })
                        .collect(),
                );
            }
            out.push(circle(v3(0.0, 0.0, -0.05), 0.12, 16, 0));
            out.push((0..=20).map(|i| { let f = i as f32 / 20.0; v3(0.15 * (f * 3.0).sin(), -f * 1.4, -0.3 - 0.3 * f) }).collect());
        }
        WireShape::Wind => {
            for i in 0..11 {
                let base = -0.9 + 1.8 * i as f32 / 10.0;
                let ph = rng.f() * TAU;
                out.push(
                    (0..=48)
                        .map(|j| {
                            let x = -1.8 + 3.6 * j as f32 / 48.0;
                            v3(x, base + 0.22 * (x * 1.6 + t * 1.3 + ph).sin(), 0.45 * (x * 0.8 + ph).sin())
                        })
                        .collect(),
                );
            }
        }
        WireShape::Heart => {
            let curve = |s: f32| v3(16.0 * s.sin().powi(3) / 17.0, (13.0 * s.cos() - 5.0 * (2.0 * s).cos() - 2.0 * (3.0 * s).cos() - (4.0 * s).cos()) / 17.0 + 0.1, 0.0);
            let layers = [-0.3f32, -0.15, 0.0, 0.15, 0.3];
            for z in layers {
                let k = (1.0 - (z / 0.36).powi(2)).max(0.0).sqrt();
                out.push((0..=80).map(|i| { let p = curve(TAU * i as f32 / 80.0); v3(p.x * k, p.y * k, z) }).collect());
            }
            for i in (0..80).step_by(8) {
                let p = curve(TAU * i as f32 / 80.0);
                out.push(layers.iter().map(|&z| { let k = (1.0 - (z / 0.36).powi(2)).max(0.0).sqrt(); v3(p.x * k, p.y * k, z) }).collect());
            }
        }
        WireShape::Tear => {
            // 雫: 下が丸く上が尖った回転体
            let prof = |s: f32| (0.55 * s.sin() * (s / 2.0).sin().powf(1.5), -0.75 * s.cos());
            for m in 0..12 {
                let a = TAU * m as f32 / 12.0;
                out.push((0..=30).map(|i| { let (r, y) = prof(PI * i as f32 / 30.0); v3(r * a.cos(), -y + 0.1, r * a.sin()) }).collect());
            }
            for i in [6, 12, 18, 24] {
                let (r, y) = prof(PI * i as f32 / 30.0);
                out.push(circle(v3(0.0, -y + 0.1, 0.0), r, 36, 1));
            }
        }
        WireShape::Constellation => {
            let pts: Vec<V3> = (0..34)
                .map(|_| {
                    let (u, v) = (rng.range(-1.0, 1.0), rng.f() * TAU);
                    let s = (1.0 - u * u).sqrt();
                    v3(s * v.cos(), u, s * v.sin()).scale(rng.range(0.9, 1.4))
                })
                .collect();
            let mut seen = std::collections::HashSet::new();
            for (i, p) in pts.iter().enumerate() {
                let mut d: Vec<(f32, usize)> = pts.iter().enumerate().filter(|(j, _)| *j != i).map(|(j, q)| (v3(p.x - q.x, p.y - q.y, p.z - q.z).len(), j)).collect();
                d.sort_by(|a, b| a.0.total_cmp(&b.0));
                for &(_, j) in d.iter().take(2) {
                    if seen.insert((i.min(j), i.max(j))) {
                        out.push(line(*p, pts[j]));
                    }
                }
                let s = 0.03 + 0.03 * (t * 2.0 + i as f32).sin().abs();
                out.push(line(p.add(v3(-s, 0.0, 0.0)), p.add(v3(s, 0.0, 0.0))));
                out.push(line(p.add(v3(0.0, -s, 0.0)), p.add(v3(0.0, s, 0.0))));
            }
        }
        WireShape::City => {
            for row in 0..2 {
                let z = if row == 0 { 0.3 } else { -0.5 };
                let mut x = -1.7;
                while x < 1.6 {
                    let w = rng.range(0.16, 0.32);
                    let h = rng.range(0.3, 1.3) * if row == 0 { 0.8 } else { 1.2 };
                    let d = 0.25;
                    out.extend(box_edges(v3(x, -0.9, z), v3(x + w, -0.9 + h, z + d)));
                    // 窓の明かり (高音で瞬く)
                    let floors = (h / 0.16) as usize;
                    for f in 1..floors {
                        if rng.f() < 0.35 + 0.4 * env.energy {
                            let y = -0.9 + f as f32 * 0.16;
                            out.push(line(v3(x + 0.04, y, z + d), v3(x + w - 0.04, y, z + d)));
                        }
                    }
                    x += w + rng.range(0.03, 0.1);
                }
            }
        }
        WireShape::Knot => {
            for strand in 0..3 {
                let off = strand as f32 * 0.025;
                out.push(
                    (0..=300)
                        .map(|i| {
                            let s = TAU * i as f32 / 300.0 + off;
                            let r = 0.62 + 0.28 * (3.0 * s).cos();
                            v3(r * (2.0 * s).cos(), r * (2.0 * s).sin(), 0.32 * (3.0 * s).sin())
                        })
                        .collect(),
                );
            }
        }
        WireShape::Curtain => {
            for i in 0..20 {
                let x0 = -1.5 + 3.0 * i as f32 / 19.0;
                let len = rng.range(1.2, 2.0);
                out.push(
                    (0..=20)
                        .map(|j| {
                            let f = j as f32 / 20.0;
                            let y = 1.0 - len * f;
                            v3(x0 + 0.06 * f * (t * 0.8 + i as f32 + f * 3.0).sin(), y, 0.15 * (x0 * 2.0).sin())
                        })
                        .collect(),
                );
            }
            out.push((0..=40).map(|i| v3(-1.6 + 3.2 * i as f32 / 40.0, 1.0, 0.15 * ((-1.6 + 3.2 * i as f32 / 40.0) * 2.0).sin())).collect());
        }
        WireShape::Spikes => {
            for _ in 0..44 {
                let (u, v) = (rng.range(-1.0, 1.0), rng.f() * TAU);
                let s = (1.0 - u * u).sqrt();
                let d = v3(s * v.cos(), u, s * v.sin());
                let len = rng.range(0.5, 1.25) * (0.8 + 0.4 * env.energy);
                let mid = d.scale(len * 0.5).add(v3(rng.range(-0.08, 0.08), rng.range(-0.08, 0.08), 0.0));
                out.push(vec![d.scale(0.15), mid, d.scale(len)]);
            }
            out.push((0..=24).map(|i| { let a = TAU * i as f32 / 24.0; let r = if i % 2 == 0 { 0.5 } else { 0.32 }; v3(a.cos() * r, a.sin() * r, 0.0) }).collect());
        }
        WireShape::Cage => {
            let g = [-0.7f32, -0.233, 0.233, 0.7];
            for &a in &g {
                for &b in &g {
                    out.push(line(v3(-0.7, a, b), v3(0.7, a, b)));
                    out.push(line(v3(a, -0.7, b), v3(a, 0.7, b)));
                    out.push(line(v3(a, b, -0.7), v3(a, b, 0.7)));
                }
            }
        }
        WireShape::Torus => {
            let (rr, r) = (0.8, 0.3);
            for i in 0..20 {
                let a = TAU * i as f32 / 20.0;
                let mut ring = circle(v3(0.0, 0.0, 0.0), r, 20, 0);
                ring.iter_mut().for_each(|p| *p = v3(p.x + rr, p.y, p.z).rot_y(-a));
                out.push(ring);
            }
            for j in 0..6 {
                let b = TAU * j as f32 / 6.0;
                out.push(circle(v3(0.0, r * b.sin(), 0.0), rr + r * b.cos(), 60, 1));
            }
        }
        WireShape::Helix => {
            let n = 120;
            let pt = |i: usize, ph: f32| {
                let f = i as f32 / n as f32;
                let a = f * TAU * 3.5 + ph + t * 0.6;
                v3(0.45 * a.cos(), -1.1 + 2.2 * f, 0.45 * a.sin())
            };
            out.push((0..=n).map(|i| pt(i, 0.0)).collect());
            out.push((0..=n).map(|i| pt(i, PI)).collect());
            for i in (0..=n).step_by(6) {
                out.push(line(pt(i, 0.0), pt(i, PI)));
            }
        }
        WireShape::Tunnel => {
            let n = 14;
            for i in 0..n {
                let z = ((i as f32 / n as f32 + t * 0.22) % 1.0) * 4.5 - 3.5;
                let mut ring = circle(v3(0.0, 0.0, z), 1.0, 8, 0);
                ring.iter_mut().for_each(|p| *p = p.rot_z(z * 0.3));
                out.push(ring);
            }
            for k in 0..8 {
                let a = TAU * k as f32 / 8.0;
                out.push(line(v3(a.cos(), a.sin(), -3.5).rot_z(-1.05), v3(a.cos(), a.sin(), 1.0).rot_z(0.3)));
            }
        }
        WireShape::Blade => {
            // 交差する二振りのサイバーブレード + 弧を描く斬撃波 + 稲妻アーク
            for side in [-1.0f32, 1.0] {
                let tilt = side * 0.62;
                let blade_pts: Vec<V3> = vec![
                    v3(0.0, -0.85, 0.0),
                    v3(0.07, -0.35, 0.04),
                    v3(0.09, 0.55, 0.03),
                    v3(0.0, 1.25, 0.0),
                    v3(-0.06, 0.55, -0.03),
                    v3(-0.05, -0.35, -0.04),
                    v3(0.0, -0.85, 0.0),
                ]
                .into_iter()
                .map(|p| p.rot_z(tilt).rot_y(side * 0.25))
                .collect();
                out.push(blade_pts);
                // 鍔 (ガード) と中心のエネルギーライン
                let guard = line(v3(-0.26, -0.36, 0.0).rot_z(tilt), v3(0.26, -0.36, 0.0).rot_z(tilt));
                out.push(guard);
                out.push(line(v3(0.0, -0.35, 0.0).rot_z(tilt), v3(0.0, 1.15, 0.0).rot_z(tilt)));
            }
            // 弧状のプラズマ斬撃波 (スペクトルで膨らむ)
            for layer in 0..3 {
                let r = 1.05 + 0.16 * layer as f32 + 0.12 * env.beat;
                let arc: Vec<V3> = (0..=40)
                    .map(|i| {
                        let a = -0.75 + 2.35 * i as f32 / 40.0 + t * 0.9;
                        v3(r * a.cos(), r * a.sin() * 0.72, 0.25 * (a * 2.0).sin())
                    })
                    .collect();
                out.push(arc);
            }
            // 走る稲妻の亀裂
            for b in 0..4 {
                let a0 = TAU * b as f32 / 4.0 + t * 0.5;
                let mut bolt = Vec::with_capacity(9);
                for j in 0..=8 {
                    let f = j as f32 / 8.0;
                    let r = 0.2 + 1.15 * f;
                    let zig = if j == 0 || j == 8 { 0.0 } else { (if j % 2 == 0 { 1.0 } else { -1.0 }) * 0.12 * (0.6 + env.energy) };
                    let a = a0 + zig;
                    bolt.push(v3(r * a.cos(), r * a.sin(), rng.range(-0.2, 0.2)));
                }
                out.push(bolt);
            }
        }
        WireShape::Cyber => {
            // 電脳データコア (二重八面体) + 3 軸ホログラムデータリング + 垂直データバス柱
            let oct = |r: f32, spin: f32| -> Vec<Vec<V3>> {
                let pts = [
                    v3(0.0, r, 0.0), v3(0.0, -r, 0.0),
                    v3(r, 0.0, 0.0), v3(0.0, 0.0, r), v3(-r, 0.0, 0.0), v3(0.0, 0.0, -r),
                ]
                .map(|p| p.rot_y(spin));
                let mut e = vec![vec![pts[2], pts[3], pts[4], pts[5], pts[2]]];
                for i in 2..6 {
                    e.push(line(pts[0], pts[i]));
                    e.push(line(pts[1], pts[i]));
                }
                e
            };
            out.extend(oct(0.55 + 0.1 * env.beat, t * 0.8));
            out.extend(oct(0.32, -t * 1.4));
            // 3 枚の傾いたセグメントリング
            for (k, (rad, rx, rz, dir)) in [(0.92f32, 0.35f32, 0.2f32, 1.0f32), (1.15, -0.5, 0.45, -0.7), (1.32, 0.8, -0.3, 0.45)].into_iter().enumerate() {
                for seg in 0..4 {
                    let a0 = TAU * seg as f32 / 4.0 + t * dir + k as f32;
                    let arc: Vec<V3> = (0..=14)
                        .map(|i| {
                            let a = a0 + 1.15 * i as f32 / 14.0;
                            v3(rad * a.cos(), 0.0, rad * a.sin()).rot_x(rx).rot_z(rz)
                        })
                        .collect();
                    out.push(arc);
                }
            }
            // 周囲の垂直データバス・ノード
            for i in 0..12 {
                let a = TAU * i as f32 / 12.0;
                let sp = env.spectrum[(i * 5).min(63)];
                let h = 0.25 + 0.75 * sp;
                let r = 1.25;
                out.push(line(v3(r * a.cos(), -h, r * a.sin()), v3(r * a.cos(), h, r * a.sin())));
            }
        }
        WireShape::Clockwork => {
            // 運命の時計盤・アストロラーベ (噛み合う歯車 + 回転リング + 時計の針)
            let gear = |center: V3, r_in: f32, r_out: f32, teeth: usize, spin: f32, z: f32| -> Vec<V3> {
                let mut pts = Vec::with_capacity(teeth * 4 + 1);
                for i in 0..=teeth {
                    let a0 = TAU * i as f32 / teeth as f32 + spin;
                    let da = TAU / teeth as f32;
                    for (off, r) in [(0.0, r_in), (0.18, r_out), (0.52, r_out), (0.7, r_in)] {
                        if i == teeth && off > 0.0 {
                            break;
                        }
                        let a = a0 + da * off;
                        pts.push(center.add(v3(r * a.cos(), r * a.sin(), z)));
                    }
                }
                pts
            };
            // 外周の文字盤リング + 12 時刻の目盛り
            out.push(circle(v3(0.0, 0.0, 0.0), 1.18, 60, 0));
            out.push(circle(v3(0.0, 0.0, 0.0), 1.02, 60, 0));
            for i in 0..12 {
                let a = TAU * i as f32 / 12.0;
                out.push(line(v3(0.95 * a.cos(), 0.95 * a.sin(), 0.0), v3(1.18 * a.cos(), 1.18 * a.sin(), 0.0)));
            }
            // 噛み合う 3 つの歯車
            out.push(gear(v3(0.0, 0.0, 0.05), 0.56, 0.68, 16, t * 0.4, 0.05));
            out.push(gear(v3(0.68, 0.42, -0.1), 0.26, 0.34, 10, -t * 0.64, -0.1));
            out.push(gear(v3(-0.66, -0.45, -0.1), 0.30, 0.38, 12, -t * 0.53, -0.1));
            // 針 (時針・分針・高速秒針)
            let h_a = PI / 2.0 - t * 0.15;
            let m_a = PI / 2.0 - t * 0.85;
            let s_a = PI / 2.0 - t * 2.4;
            out.push(line(v3(0.0, 0.0, 0.12), v3(0.55 * h_a.cos(), 0.55 * h_a.sin(), 0.12)));
            out.push(line(v3(0.0, 0.0, 0.15), v3(0.88 * m_a.cos(), 0.88 * m_a.sin(), 0.15)));
            out.push(line(v3(-0.2 * s_a.cos(), -0.2 * s_a.sin(), 0.18), v3(0.98 * s_a.cos(), 0.98 * s_a.sin(), 0.18)));
            // 傾いた次元リング
            let mut dim_ring = circle(v3(0.0, 0.0, 0.0), 1.32, 48, 1);
            dim_ring.iter_mut().for_each(|p| *p = p.rot_x(0.45).rot_y(t * 0.3));
            out.push(dim_ring);
        }
        WireShape::Prism => {
            // 浮遊する多面体プリズム結晶 + 周囲を周回する硝子の破片 + 屈折光線
            let sides = 6usize;
            let (r, h) = (0.55 + 0.06 * env.beat, 1.05);
            let top = v3(0.0, h, 0.0);
            let bot = v3(0.0, -h, 0.0);
            let ring_hi: Vec<V3> = (0..=sides)
                .map(|i| { let a = TAU * i as f32 / sides as f32; v3(r * a.cos(), 0.25, r * a.sin()) })
                .collect();
            let ring_lo: Vec<V3> = (0..=sides)
                .map(|i| { let a = TAU * i as f32 / sides as f32 + PI / sides as f32; v3(r * 0.85 * a.cos(), -0.25, r * 0.85 * a.sin()) })
                .collect();
            for i in 0..sides {
                out.push(line(top, ring_hi[i]));
                out.push(line(ring_hi[i], ring_lo[i]));
                out.push(line(ring_hi[(i + 1) % sides], ring_lo[i]));
                out.push(line(ring_lo[i], bot));
            }
            out.push(ring_hi);
            out.push(ring_lo);
            // 周囲に浮かぶ鏡の破片 (三角形シャード)
            for i in 0..10 {
                let a = TAU * i as f32 / 10.0 + t * 0.35;
                let dist = rng.range(0.95, 1.45);
                let c = v3(dist * a.cos(), rng.range(-0.6, 0.6) + 0.12 * (t + i as f32).sin(), dist * a.sin());
                let s = rng.range(0.12, 0.24);
                let tri = vec![v3(0.0, s, 0.0), v3(-s * 0.7, -s * 0.6, 0.0), v3(s * 0.7, -s * 0.4, 0.0), v3(0.0, s, 0.0)]
                    .into_iter()
                    .map(|q| q.rot_y(t * 1.1 + i as f32).rot_x(0.4 * i as f32).add(c))
                    .collect();
                out.push(tri);
            }
        }
    }
    let n = out.len().max(1) as f32;
    out.into_iter().enumerate().map(|(i, pts)| Poly { pts, u: i as f32 / n }).collect()
}

fn box_edges(a: V3, b: V3) -> Vec<Vec<V3>> {
    let c = |x: bool, y: bool, z: bool| v3(if x { b.x } else { a.x }, if y { b.y } else { a.y }, if z { b.z } else { a.z });
    vec![
        vec![c(false, false, false), c(true, false, false), c(true, false, true), c(false, false, true), c(false, false, false)],
        vec![c(false, true, false), c(true, true, false), c(true, true, true), c(false, true, true), c(false, true, false)],
        line(c(false, false, false), c(false, true, false)),
        line(c(true, false, false), c(true, true, false)),
        line(c(true, false, true), c(true, true, true)),
        line(c(false, false, true), c(false, true, true)),
    ]
}

/// 正二十面体を 1 回分割した球の辺。
fn icosphere_edges(r: f32) -> Vec<Vec<V3>> {
    let p = (1.0 + 5f32.sqrt()) / 2.0;
    let v = [
        v3(-1.0, p, 0.0), v3(1.0, p, 0.0), v3(-1.0, -p, 0.0), v3(1.0, -p, 0.0),
        v3(0.0, -1.0, p), v3(0.0, 1.0, p), v3(0.0, -1.0, -p), v3(0.0, 1.0, -p),
        v3(p, 0.0, -1.0), v3(p, 0.0, 1.0), v3(-p, 0.0, -1.0), v3(-p, 0.0, 1.0),
    ];
    let f: [[usize; 3]; 20] = [
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
        [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
    ];
    let mut edges = Vec::new();
    for tri in f {
        let (a, b, c) = (v[tri[0]].norm(), v[tri[1]].norm(), v[tri[2]].norm());
        let (ab, bc, ca) = (a.add(b).norm(), b.add(c).norm(), c.add(a).norm());
        // 各三角形を 4 つに割り、外周と内側の三角形を描く (共有辺の重複は見た目に影響しない)
        edges.push(vec![a, ab, b, bc, c, ca, a].into_iter().map(|p| p.scale(r)).collect());
        edges.push(vec![ab, bc, ca, ab].into_iter().map(|p| p.scale(r)).collect());
    }
    edges
}

// ───────────────────────── 絵コンテ (LLM が選んだ部品) の組み立て ─────────────────────────

/// 絵コンテ ([`WirePrim`] の並び) を線にする。部品は並び順に描かれるので、描き進みにつれて
/// 「主役 → 背景」の順に絵ができあがっていく。`life` は場面の経過 (0..1)。
pub fn compose(sketch: &[WirePrim], seed: u32, env: &ShapeEnv, life: f32) -> Vec<Poly> {
    let t = env.t;
    let mut out: Vec<Vec<V3>> = Vec::new();
    for (pi, p) in sketch.iter().enumerate() {
        let mut rng = Rng::new(seed.wrapping_add(pi as u32 * 7919));
        // 画面の -1..1 を 3D 空間に写す (カメラから見てほぼ画面いっぱい)
        let center = v3(p.x * 1.9, p.y * 1.05, 0.0);
        let n = p.count.max(1) as usize;
        // 散らすときは 1 つずつを小さくする
        let each = p.size * if n == 1 { 1.0 } else { (1.3 / (n as f32).sqrt()).min(0.6) };
        let spread = p.size * 1.2 + 0.05 * n as f32;
        // 建物・山・木などは地面に立つものとして、横一列に並べて傾けない
        let grounded = matches!(p.shape, Prim::Cube | Prim::Pyramid | Prim::Cylinder | Prim::Mountain | Prim::Tree | Prim::Grid);
        for k in 0..n {
            let ph = rng.f();
            let mut pos = match n {
                1 => v3(0.0, 0.0, 0.0),
                _ if grounded => {
                    let x = -spread + 2.0 * spread * (k as f32 + 0.5) / n as f32 + rng.range(-0.05, 0.05) * spread;
                    v3(x, 0.0, rng.range(-0.3, 0.3))
                }
                _ => v3(rng.range(-spread, spread), rng.range(-0.45, 0.45) * spread, rng.range(-0.4, 0.4)),
            };
            let mut scale = each;
            if grounded && n > 1 {
                scale *= rng.range(0.7, 1.15); // 高さを不揃いにして街並みらしく
            }
            let custom_sym = (p.shape == Prim::Custom).then(|| p.custom.as_ref().map(|c| c.symmetry)).flatten();
            let mut spin = if grounded {
                v3(0.12, 0.35 + 0.3 * ph, 0.0)
            } else {
                match custom_sym {
                    Some(Symmetry::None | Symmetry::MirrorX | Symmetry::Extrude) => {
                        // 正面シルエットが命の自由図形 (翼・傘・鍵・鳥居等) は正面基準で見やすく配置
                        v3(0.06, 0.14 * (ph - 0.5), 0.0)
                    }
                    Some(Symmetry::Radial) => {
                        // 魔法陣・観覧車などの放射図形は正面に向けて Z 軸回転させる (真横になって潰れないように)
                        v3(0.10, 0.14 * (ph - 0.5), 0.0)
                    }
                    Some(Symmetry::Lathe) => v3(0.24, ph * TAU, 0.08),
                    None => v3(0.15, ph * TAU, 0.0),
                }
            }; // (x, y, z) 回転
            match p.motion {
                Motion::None => {}
                Motion::Rotate => {
                    if custom_sym == Some(Symmetry::Radial) {
                        spin.z += t * 0.65;
                    } else {
                        spin.y += t * 0.7;
                    }
                }
                Motion::Pulse => scale *= 1.0 + 0.18 * env.beat + 0.05 * (t * 2.0 + ph * TAU).sin(),
                Motion::Fall | Motion::Rise => {
                    let dir = if p.motion == Motion::Fall { -1.0 } else { 1.0 };
                    let span = 0.6 + 0.5 * spread;
                    let f = (ph + t * 0.18) % 1.0;
                    pos.y = dir * (f - 0.5) * 2.0 * span;
                    spin.z += 0.3 * (t + ph * 5.0).sin();
                }
                Motion::Drift => {
                    pos.x += 0.35 * (t * 0.3 + ph * TAU).sin();
                    pos.y += 0.12 * (t * 0.45 + ph * 4.0).sin();
                }
                Motion::Sway => spin.z += 0.24 * (t * 1.2 + ph * TAU).sin(),
                Motion::Orbit => {
                    let a = TAU * k as f32 / n as f32 + t * 0.6;
                    let r = if n == 1 { 0.5 * p.size } else { spread * 0.7 };
                    pos = v3(r * a.cos(), 0.25 * r * a.sin(), r * a.sin());
                }
                Motion::Scatter => {
                    let f = (ph + t * 0.25) % 1.0;
                    let dir = if pos.len() < 1e-3 { v3(ph - 0.5, 0.5, 0.0).norm() } else { pos.norm() };
                    pos = pos.add(dir.scale(f * 0.8));
                    scale *= 1.0 - 0.5 * f;
                    spin.z += f * 2.0;
                }
                Motion::Bloom => scale *= 0.25 + 0.75 * ease(life * 2.5 - 0.1 * k as f32),
            }
            // 下に行きすぎると歌詞の文字と重なるので、部品の中心の高さに下限を付ける
            let floor = -0.62 + 0.5 * scale;
            let at = pos.add(center);
            let at = v3(at.x, at.y.max(floor), at.z);
            let place = |q: V3| q.scale(scale).rot_x(spin.x).rot_y(spin.y).rot_z(spin.z).add(at);
            let polys = match (p.shape, &p.custom) {
                (Prim::Custom, Some(geom)) => build_custom(geom, env),
                _ => prim(p.shape, &mut rng, env, ph),
            };
            for poly in polys {
                out.push(poly.into_iter().map(place).collect());
            }
        }
    }
    let n = out.len().max(1) as f32;
    out.into_iter().enumerate().map(|(i, pts)| Poly { pts, u: i as f32 / n }).collect()
}

fn ease(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3)
}

/// 部品 1 つ分の線 (原点中心・半径 1 前後)。
fn prim(shape: Prim, rng: &mut Rng, env: &ShapeEnv, ph: f32) -> Vec<Vec<V3>> {
    let t = env.t;
    let o = v3(0.0, 0.0, 0.0);
    let mut out: Vec<Vec<V3>> = Vec::new();
    match shape {
        Prim::Sphere => {
            for i in 1..5 {
                let lat = -PI / 2.0 + PI * i as f32 / 5.0;
                out.push(circle(v3(0.0, lat.sin(), 0.0), lat.cos(), 28, 1));
            }
            for i in 0..5 {
                let mut c = circle(o, 1.0, 28, 0);
                c.iter_mut().for_each(|p| *p = p.rot_y(PI * i as f32 / 5.0));
                out.push(c);
            }
        }
        Prim::Ring => {
            out.push(circle(o, 1.0, 48, 1));
            out.push(circle(o, 0.82, 48, 1));
            for i in 0..12 {
                let a = TAU * i as f32 / 12.0;
                out.push(line(v3(0.82 * a.cos(), 0.0, 0.82 * a.sin()), v3(a.cos(), 0.0, a.sin())));
            }
        }
        Prim::Spiral => {
            for arm in 0..2 {
                let off = PI * arm as f32;
                out.push(
                    (0..=90)
                        .map(|i| {
                            let f = i as f32 / 90.0;
                            let a = f * TAU * 2.2 + off + t * 0.4;
                            v3(f * a.cos(), 0.15 * (f * 9.0).sin(), f * a.sin())
                        })
                        .collect(),
                );
            }
        }
        Prim::Wave => {
            for j in 0..3 {
                let z = -0.3 + 0.3 * j as f32;
                out.push(
                    (0..=48)
                        .map(|i| {
                            let x = -1.0 + 2.0 * i as f32 / 48.0;
                            v3(x, (0.2 + 0.1 * env.low) * (x * 4.0 + t * 1.8 + j as f32).sin(), z)
                        })
                        .collect(),
                );
            }
        }
        Prim::Star => {
            let pts: Vec<V3> = (0..=10)
                .map(|i| {
                    let a = PI / 2.0 + TAU * i as f32 / 10.0;
                    let r = if i % 2 == 0 { 1.0 } else { 0.42 };
                    v3(a.cos() * r, a.sin() * r, 0.0)
                })
                .collect();
            for i in (0..10).step_by(2) {
                out.push(line(pts[i], v3(0.0, 0.0, 0.35)));
            }
            out.push(pts);
        }
        Prim::Heart => {
            let curve = |s: f32, k: f32, z: f32| {
                v3(k * 16.0 * s.sin().powi(3) / 17.0, k * ((13.0 * s.cos() - 5.0 * (2.0 * s).cos() - 2.0 * (3.0 * s).cos() - (4.0 * s).cos()) / 17.0 + 0.1), z)
            };
            for (k, z) in [(1.0, 0.0), (0.8, 0.18), (0.8, -0.18)] {
                out.push((0..=60).map(|i| curve(TAU * i as f32 / 60.0, k, z)).collect());
            }
        }
        Prim::Cube => out.extend(box_edges(v3(-0.6, -0.6, -0.6), v3(0.6, 0.6, 0.6))),
        Prim::Pyramid => {
            let b = [v3(-0.7, -0.6, -0.7), v3(0.7, -0.6, -0.7), v3(0.7, -0.6, 0.7), v3(-0.7, -0.6, 0.7)];
            out.push(vec![b[0], b[1], b[2], b[3], b[0]]);
            for c in b {
                out.push(line(c, v3(0.0, 0.9, 0.0)));
            }
        }
        Prim::Cylinder => {
            out.push(circle(v3(0.0, -0.9, 0.0), 0.45, 32, 1));
            out.push(circle(v3(0.0, 0.9, 0.0), 0.45, 32, 1));
            for i in 0..8 {
                let a = TAU * i as f32 / 8.0;
                out.push(line(v3(0.45 * a.cos(), -0.9, 0.45 * a.sin()), v3(0.45 * a.cos(), 0.9, 0.45 * a.sin())));
            }
        }
        Prim::Rays => {
            out.push(circle(o, 0.22, 20, 0));
            for i in 0..16 {
                let a = TAU * i as f32 / 16.0;
                let band = env.spectrum[(i * 4).min(63)];
                let len = 0.45 + 0.55 * band;
                out.push(line(v3(0.3 * a.cos(), 0.3 * a.sin(), 0.0), v3((0.3 + len) * a.cos(), (0.3 + len) * a.sin(), 0.0)));
            }
        }
        Prim::Grid => {
            for i in 0..=6 {
                let f = -1.0 + 2.0 * i as f32 / 6.0;
                out.push(line(v3(f, 0.0, -1.0), v3(f, 0.0, 1.0)));
                out.push(line(v3(-1.0, 0.0, f), v3(1.0, 0.0, f)));
            }
        }
        Prim::Flower => {
            out.push(
                (0..=150)
                    .map(|i| {
                        let a = TAU * i as f32 / 150.0;
                        let r = (2.5 * a).cos().abs().powf(0.6);
                        v3(r * a.cos(), r * a.sin(), 0.25 * r * r)
                    })
                    .collect(),
            );
            out.push(circle(o, 0.14, 14, 0));
            out.push((0..=12).map(|i| v3(0.1 * (i as f32 * 0.4).sin(), -0.15 - 0.09 * i as f32, -0.1)).collect());
        }
        Prim::Drop => {
            let prof = |s: f32| (0.55 * s.sin() * (s / 2.0).sin().powf(1.5), -0.8 * s.cos());
            for m in 0..6 {
                let a = TAU * m as f32 / 6.0;
                out.push((0..=20).map(|i| { let (r, y) = prof(PI * i as f32 / 20.0); v3(r * a.cos(), -y, r * a.sin()) }).collect());
            }
            let (r, y) = prof(PI * 0.7);
            out.push(circle(v3(0.0, -y, 0.0), r, 24, 1));
        }
        Prim::Moon => {
            // 三日月: 外側の弧と、ずらした内側の弧
            let outer: Vec<V3> = (0..=40).map(|i| { let a = -PI / 2.0 + PI * i as f32 / 40.0; v3(a.cos(), a.sin(), 0.0) }).collect();
            let inner: Vec<V3> = (0..=40).map(|i| { let a = PI / 2.0 - PI * i as f32 / 40.0; v3(0.45 * a.cos() - 0.05, a.sin(), 0.0) }).collect();
            let mut c = outer;
            c.extend(inner);
            out.push(c.iter().map(|p| v3(p.x, p.y, 0.12)).collect());
            out.push(c.iter().map(|p| v3(p.x, p.y, -0.12)).collect());
        }
        Prim::Rain => {
            for _ in 0..12 {
                let (x, z, p0) = (rng.range(-1.0, 1.0), rng.range(-0.5, 0.5), rng.f());
                let y = 1.0 - ((p0 + t * 0.6) % 1.0) * 2.0;
                out.push(line(v3(x, y, z), v3(x - 0.015, y - 0.2, z)));
            }
        }
        Prim::Sparkles => {
            for i in 0..6 {
                let c = v3(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-0.4, 0.4));
                let s = 0.06 + 0.07 * (t * 3.0 + i as f32 * 1.3 + ph * 9.0).sin().abs();
                out.push(line(c.add(v3(-s, 0.0, 0.0)), c.add(v3(s, 0.0, 0.0))));
                out.push(line(c.add(v3(0.0, -s, 0.0)), c.add(v3(0.0, s, 0.0))));
            }
        }
        Prim::Mountain => {
            for (z, h) in [(0.0f32, 1.0f32), (-0.4, 0.7)] {
                let mut pts = vec![v3(-1.0, -0.5, z)];
                let peaks = 3;
                for i in 0..peaks {
                    let x0 = -1.0 + 2.0 * i as f32 / peaks as f32;
                    let w = 2.0 / peaks as f32;
                    let peak = v3(x0 + w * rng.range(0.35, 0.65), -0.5 + h * rng.range(0.35, 0.7), z);
                    // 尾根を少しでこぼこさせる
                    let prev = *pts.last().unwrap();
                    pts.push(v3((prev.x + peak.x) / 2.0, (prev.y + peak.y) / 2.0 + rng.range(-0.04, 0.06), z));
                    pts.push(peak);
                    pts.push(v3(x0 + w, -0.5 + h * rng.range(0.05, 0.25), z));
                }
                if let Some(l) = pts.last_mut() {
                    l.y = -0.5;
                }
                out.push(pts);
            }
        }
        Prim::Tree => {
            fn branch(out: &mut Vec<Vec<V3>>, a: V3, dir: V3, len: f32, depth: u32, sway: f32, rng: &mut Rng) {
                let b = a.add(dir.scale(len));
                out.push(line(a, b));
                if depth == 0 {
                    return;
                }
                for side in [-1.0f32, 1.0] {
                    let d = dir.rot_z(side * rng.range(0.35, 0.6) + sway).rot_y(rng.range(0.0, TAU)).norm();
                    branch(out, b, d, len * 0.68, depth - 1, sway, rng);
                }
            }
            branch(&mut out, v3(0.0, -1.0, 0.0), v3(0.0, 1.0, 0.0), 0.6, 4, 0.05 * (t * 1.1 + ph * 6.0).sin(), rng);
        }
        Prim::Bird => {
            let flap = 0.35 * (t * 5.0 + ph * TAU).sin();
            let wing = |s: f32| -> Vec<V3> { (0..=8).map(|i| { let f = i as f32 / 8.0; v3(s * f, flap * f + 0.18 * (f * PI).sin(), -0.1 * f) }).collect() };
            let mut l = wing(-1.0);
            l.reverse();
            l.extend(wing(1.0).into_iter().skip(1));
            out.push(l);
            out.push(line(v3(0.0, 0.0, 0.15), v3(0.0, -0.05, -0.25)));
        }
        Prim::Knot => {
            out.push(
                (0..=160)
                    .map(|i| {
                        let s = TAU * i as f32 / 160.0;
                        v3((s.sin() + 2.0 * (2.0 * s).sin()) / 3.0, (s.cos() - 2.0 * (2.0 * s).cos()) / 3.0, -(3.0 * s).sin() / 3.0)
                    })
                    .collect(),
            );
        }
        Prim::Blade => {
            out.push(vec![
                v3(0.0, -0.9, 0.0), v3(0.08, -0.35, 0.03), v3(0.10, 0.5, 0.02),
                v3(0.0, 1.0, 0.0), v3(-0.07, 0.5, -0.02), v3(-0.06, -0.35, -0.03), v3(0.0, -0.9, 0.0),
            ]);
            out.push(line(v3(-0.28, -0.35, 0.0), v3(0.28, -0.35, 0.0)));
            out.push(line(v3(0.0, -0.35, 0.0), v3(0.0, 0.95, 0.0)));
        }
        Prim::Circuit => {
            out.push(circle(o, 0.9, 6, 0));
            out.push(circle(o, 0.52, 6, 0));
            for i in 0..6 {
                let a = TAU * i as f32 / 6.0;
                out.push(line(v3(0.52 * a.cos(), 0.52 * a.sin(), 0.0), v3(0.9 * a.cos(), 0.9 * a.sin(), 0.0)));
                out.push(line(v3(0.9 * a.cos(), 0.9 * a.sin(), 0.0), v3(1.15 * a.cos(), 1.15 * a.sin(), 0.0)));
            }
        }
        Prim::Gear => {
            let teeth = 10usize;
            let mut pts = Vec::with_capacity(teeth * 4 + 1);
            for i in 0..=teeth {
                let a0 = TAU * i as f32 / teeth as f32;
                let da = TAU / teeth as f32;
                for (off, r) in [(0.0, 0.68f32), (0.18, 0.95), (0.52, 0.95), (0.7, 0.68)] {
                    if i == teeth && off > 0.0 {
                        break;
                    }
                    let a = a0 + da * off;
                    pts.push(v3(r * a.cos(), r * a.sin(), 0.0));
                }
            }
            out.push(pts);
            out.push(circle(o, 0.32, 20, 0));
        }
        Prim::Prism => {
            let top = v3(0.0, 1.0, 0.0);
            let bot = v3(0.0, -1.0, 0.0);
            let ring = circle(o, 0.65, 6, 1);
            for p in ring.iter().take(6) {
                out.push(line(top, *p));
                out.push(line(*p, bot));
            }
            out.push(ring);
        }
        Prim::Custom => {
            // CustomGeom が欠落した場合の安全なフォールバック
            out.push(circle(o, 0.75, 24, 0));
        }
    }
    out
}

/// LLM が生成した自由図形 (`CustomGeom`) を、自動正規化 + スプライン補間 + 3D 立体化モディファイアで
/// 破綻のない美しい 3D ワイヤーフレームへ変換する。
fn build_custom(geom: &CustomGeom, env: &ShapeEnv) -> Vec<Vec<V3>> {
    if geom.paths.is_empty() {
        return Vec::new();
    }

    // 1) バウンディングボックスから自動正規化 (対称軸を崩さずに半径 ~0.94 へフィット)
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    let mut min_z = f32::MAX;
    let mut max_z = f32::MIN;
    let mut has_z = false;
    for path in &geom.paths {
        for p in path {
            min_x = min_x.min(p[0]);
            max_x = max_x.max(p[0]);
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
            min_z = min_z.min(p[2]);
            max_z = max_z.max(p[2]);
            if p[2].abs() > 1e-3 {
                has_z = true;
            }
        }
    }
    let (cx, cy, cz, radius) = match geom.symmetry {
        Symmetry::MirrorX | Symmetry::Lathe => {
            let mx = min_x.abs().max(max_x.abs());
            let cy = 0.5 * (min_y + max_y);
            let hy = 0.5 * (max_y - min_y);
            let cz = 0.5 * (min_z + max_z);
            let hz = 0.5 * (max_z - min_z);
            (0.0, cy, cz, mx.max(hy).max(hz).max(0.15))
        }
        Symmetry::Radial => {
            let mut r = 0.15f32;
            for path in &geom.paths {
                for p in path {
                    r = r.max((p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt());
                }
            }
            (0.0, 0.0, 0.0, r)
        }
        Symmetry::None | Symmetry::Extrude => {
            let cx = 0.5 * (min_x + max_x);
            let cy = 0.5 * (min_y + max_y);
            let cz = 0.5 * (min_z + max_z);
            let r = (0.5 * (max_x - min_x)).max(0.5 * (max_y - min_y)).max(0.5 * (max_z - min_z)).max(0.15);
            (cx, cy, cz, r)
        }
    };
    let norm_scale = 0.94 / radius;

    let base_paths: Vec<Vec<V3>> = geom
        .paths
        .iter()
        .filter_map(|path| {
            let pts: Vec<V3> = path
                .iter()
                .map(|p| v3((p[0] - cx) * norm_scale, (p[1] - cy) * norm_scale, (p[2] - cz) * norm_scale))
                .collect();
            if pts.len() < 2 {
                return None;
            }
            Some(if geom.smooth && pts.len() >= 3 { smooth_catmull_rom(&pts, 6) } else { pts })
        })
        .collect();

    // 2) 立体化・対称化モディファイア適用
    let mut out: Vec<Vec<V3>> = Vec::new();
    match geom.symmetry {
        Symmetry::None => {
            for pts in base_paths {
                if has_z {
                    out.push(pts);
                } else {
                    out.push(pts.into_iter().map(|p| v3(p.x, p.y, 0.08 * (p.x * 1.8).sin())).collect());
                }
            }
        }
        Symmetry::MirrorX => {
            // 左右対称ミラー + 2D 入力時は外端が少し後ろへ反る優美な翼カーブ (拍でわずかに羽ばたく)
            let flap = 0.08 * env.beat + 0.04 * (env.t * 2.2).sin();
            for pts in base_paths {
                let curved: Vec<V3> = pts
                    .into_iter()
                    .map(|p| {
                        let z = if has_z { p.z } else { -(0.14 + flap) * p.x * p.x };
                        v3(p.x, p.y, z)
                    })
                    .collect();
                let mirrored: Vec<V3> = curved.iter().map(|p| v3(-p.x, p.y, p.z)).collect();
                out.push(curved);
                out.push(mirrored);
            }
        }
        Symmetry::Lathe => {
            // Y 軸回転体 3D メッシュ: 6 本の子午線 + 代表高さの水平円リング
            const SPOKES: usize = 6;
            for pts in &base_paths {
                for s in 0..SPOKES {
                    let a = TAU * s as f32 / SPOKES as f32;
                    let (ca, sa) = (a.cos(), a.sin());
                    out.push(
                        pts.iter()
                            .map(|p| {
                                let r = (p.x * p.x + p.z * p.z).sqrt();
                                v3(r * ca, p.y, r * sa)
                            })
                            .collect(),
                    );
                }
                // 水平リングを最大 4 箇所に添えて回転体の立体感を強調
                let n = pts.len();
                let ring_indices: Vec<usize> = if n <= 4 {
                    (0..n).collect()
                } else {
                    vec![0, n / 3, (2 * n) / 3, n - 1]
                };
                for idx in ring_indices {
                    let p = pts[idx];
                    let r = (p.x * p.x + p.z * p.z).sqrt();
                    if r > 0.06 {
                        out.push(circle(v3(0.0, p.y, 0.0), r, 24, 1));
                    }
                }
            }
        }
        Symmetry::Radial => {
            // Z 軸 6 回放射対称 (魔法陣・観覧車・花火・結晶)
            const ARMS: usize = 6;
            for pts in &base_paths {
                for k in 0..ARMS {
                    let a = TAU * k as f32 / ARMS as f32;
                    let z_off = 0.04 * (k as f32 * 1.1).sin();
                    out.push(pts.iter().map(|p| p.rot_z(a).add(v3(0.0, 0.0, z_off))).collect());
                }
            }
        }
        Symmetry::Extrude => {
            // 前面・背面の 2 層 + 頂点を結ぶ厚み辺でネオンサインのような 3D 造形に
            let dz = 0.14;
            for pts in base_paths {
                let front: Vec<V3> = pts.iter().map(|p| v3(p.x, p.y, p.z + dz)).collect();
                let back: Vec<V3> = pts.iter().map(|p| v3(p.x, p.y, p.z - dz)).collect();
                let step = (pts.len() / 5).max(1);
                for i in (0..pts.len()).step_by(step) {
                    out.push(line(front[i], back[i]));
                }
                if let (Some(&f_last), Some(&b_last)) = (front.last(), back.last()) {
                    out.push(line(f_last, b_last));
                }
                out.push(front);
                out.push(back);
            }
        }
    }
    out
}

/// Catmull-Rom スプライン補間: LLM の少ない制御点から滑らかな曲線を生成する。
fn smooth_catmull_rom(pts: &[V3], subdiv: usize) -> Vec<V3> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let closed = pts[0].sub(pts[n - 1]).len() < 0.08;
    let get = |i: isize| -> V3 {
        if closed {
            let m = (n - 1).max(1) as isize;
            pts[i.rem_euclid(m) as usize]
        } else {
            pts[i.clamp(0, (n - 1) as isize) as usize]
        }
    };
    let segs = n - 1;
    let mut out = Vec::with_capacity(segs * subdiv + 1);
    for i in 0..segs {
        let p0 = get(i as isize - 1);
        let p1 = get(i as isize);
        let p2 = get(i as isize + 1);
        let p3 = get(i as isize + 2);
        for s in 0..subdiv {
            let t = s as f32 / subdiv as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            let eval = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * ((2.0 * b) + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3)
            };
            out.push(v3(
                eval(p0.x, p1.x, p2.x, p3.x),
                eval(p0.y, p1.y, p2.y, p3.y),
                eval(p0.z, p1.z, p2.z, p3.z),
            ));
        }
    }
    out.push(*pts.last().unwrap());
    out
}
