//! LLM が描いた自由図形を、なめらかな 3D ワイヤーにする。

use super::*;

/// LLM が生成した自由図形 (`CustomGeom`) を、自動正規化 + スプライン補間 + 3D 立体化モディファイアで
/// 破綻のない美しい 3D ワイヤーフレームへ変換する。
pub(super) fn build_custom(geom: &CustomGeom, env: &ShapeEnv) -> Vec<Vec<V3>> {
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
pub(super) fn smooth_catmull_rom(pts: &[V3], subdiv: usize) -> Vec<V3> {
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
