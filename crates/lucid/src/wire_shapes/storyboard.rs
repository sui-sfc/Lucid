//! 絵コンテ (`WirePrim` の並び) を線にする。

use super::*;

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

pub(super) fn ease(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3)
}

/// 部品 1 つ分の線 (原点中心・半径 1 前後)。
pub(super) fn prim(shape: Prim, rng: &mut Rng, env: &ShapeEnv, ph: f32) -> Vec<Vec<V3>> {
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

