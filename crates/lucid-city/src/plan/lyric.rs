//! `CityPlan` の歌詞配置: 刻む面の選び方 (見えるかの判定) と刻んだ歌詞の動き。

use super::*;

/// 歌詞の板の上の、見えるかを調べる点 (板の中の割合。横 12 × 縦 3。細いビルが文字の前に立っていても見逃さない間隔)
pub(super) const PROBE_COLS: usize = 12;
pub(super) const LYRIC_PROBES: [[f32; 2]; PROBE_COLS * 3] = {
    let mut v = [[0.0f32; 2]; PROBE_COLS * 3];
    let mut i = 0;
    while i < PROBE_COLS * 3 {
        let (c, r) = (i % PROBE_COLS, i / PROBE_COLS);
        v[i] = [0.06 + 0.88 * c as f32 / (PROBE_COLS - 1) as f32, 0.2 + 0.3 * r as f32];
        i += 1;
    }
    v
};

/// あるカメラから見た 1 枚の板の見え方
pub(super) struct ViewCheck {
    pub(super) eye: [f32; 3],
    pub(super) vp: [[f32; 4]; 4],
    pub(super) w: f32,
    pub(super) h: f32,
}

impl CityPlan {
    /// 板の上の調べる点 (投影の板は真下の屋上の高さ)
    pub(super) fn lyric_probes(&self, geo: &CityGeometry, wall: &LyricWall) -> [[f32; 3]; PROBE_COLS * 3] {
        LYRIC_PROBES.map(|q| {
            let mut p = add(wall.origin, add(scale(wall.right, wall.width * q[0]), scale(wall.up, wall.height * q[1])));
            if wall.drape {
                p[1] = geo.roof_at(p[0], p[2]) * self.suburb_scale(p[0], p[2]) + 0.12;
            }
            p
        })
    }

    /// 目から点まで、手前の建物にさえぎられていないか
    pub(super) fn unblocked(&self, geo: &CityGeometry, eye: [f32; 3], p: [f32; 3], skip: f32) -> bool {
        let d = sub(p, eye);
        let l = len(d);
        if l < 1.5 {
            return true;
        }
        // 両端が最高建築高度より上なら絶対にさえぎられない
        if eye[1] > geo.max_height + 0.2 && p[1] > geo.max_height + 0.2 {
            return true;
        }
        let n = (l / 0.4).clamp(8.0, 256.0) as usize;
        for k in 1..n {
            let u = k as f32 / n as f32;
            if l * (1.0 - u) < skip {
                break;
            }
            let q = add(eye, scale(d, u));
            if q[1] <= geo.max_height + 0.2 && geo.roof_at(q[0], q[2]) * self.suburb_scale(q[0], q[2]) > q[1] + 0.1 {
                return false;
            }
        }
        true
    }

    /// 1 つのカメラから見た読みやすさ (0..1)。文字の板がほぼ全部、画面の中に隠れずに見えていなければ 0
    pub(super) fn lyric_score(&self, geo: &CityGeometry, wall: &LyricWall, probes: &[[f32; 3]; PROBE_COLS * 3], v: &ViewCheck) -> f32 {
        let on_wall = wall.is_wall();
        if !wall.project && !on_wall && probes.iter().any(|p| geo.roof_at(p[0], p[2]) * self.suburb_scale(p[0], p[2]) > p[1] - 0.3) {
            return 0.0;
        }
        let skip = if on_wall { 1.2 } else { 0.3 };
        let mut seen = 0;
        for p in probes {
            let Some(s) = project(&v.vp, *p, v.w, v.h) else { continue };
            if s[0] < v.w * 0.04 || s[0] > v.w * 0.96 || s[1] < v.h * 0.06 || s[1] > v.h * 0.94 {
                continue;
            }
            let ok = if wall.project {
                let d = sub(*p, v.eye);
                geo.ray_hit(v.eye, scale(d, 1.0 / len(d).max(1e-3)), 160.0).is_some()
            } else {
                self.unblocked(geo, v.eye, *p, skip)
            };
            if ok {
                seen += 1;
            }
        }
        if seen + 1 < LYRIC_PROBES.len() {
            return 0.0;
        }
        let at = |x: f32, y: f32| add(wall.origin, add(scale(wall.right, wall.width * x), scale(wall.up, wall.height * y)));
        let (Some(l), Some(r), Some(b), Some(t)) = (
            project(&v.vp, at(0.1, 0.5), v.w, v.h),
            project(&v.vp, at(0.9, 0.5), v.w, v.h),
            project(&v.vp, at(0.5, 0.2), v.w, v.h),
            project(&v.vp, at(0.5, 0.8), v.w, v.h),
        ) else {
            return 0.0;
        };
        let pw = ((r[0] - l[0]).powi(2) + (r[1] - l[1]).powi(2)).sqrt();
        let ph = ((t[0] - b[0]).powi(2) + (t[1] - b[1]).powi(2)).sqrt();
        if r[0] < l[0] || pw < v.w * 0.18 || ph < v.h * 0.03 {
            return 0.0;
        }
        (pw / (v.w * 0.35)).min(1.0) * (ph / (v.h * 0.06)).min(1.0) * if seen == LYRIC_PROBES.len() { 1.0 } else { 0.85 }
    }

    pub(super) fn view_check(&self, geo: &CityGeometry, t: f64, size: (f32, f32), motion: f32) -> (ViewCheck, [f32; 3], [f32; 3], f32) {
        let (w, h) = (size.0.max(1.0), size.1.max(1.0));
        let shot = self.shot_at(t);
        let (eye, look, up, fov) = self.base_view(geo, &shot, t, motion);
        let vp = mat_mul(&perspective(fov, w / h, 0.25, FAR), &look_at(eye, look, up));
        (ViewCheck { eye, vp, w, h }, norm(sub(look, eye)), up, fov)
    }

    /// 歌詞の行を刻む場所
    pub fn lyric_place(&self, geo: &CityGeometry, t0: f64, t1: f64, size: (f32, f32), motion: f32) -> Option<LyricWall> {
        let shot = self.shot_at(t0);
        let t1 = t1.min(shot.end - 0.05).max(t0 + 0.05);
        let n = (((t1 - t0) / 0.5).ceil() as usize + 1).clamp(4, 12);
        let views: Vec<(ViewCheck, [f32; 3], [f32; 3], f32)> =
            (0..n).map(|k| self.view_check(geo, t0 + (t1 - t0) * k as f64 / (n - 1) as f64, size, motion)).collect();
        let (w, h) = (size.0.max(1.0), size.1.max(1.0));
        let span = 2.0 * WORLD;
        let mut cands: Vec<LyricWall> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (vi, (v, fwd, up, fov)) in views.iter().enumerate() {
            let cam = v.eye;
            if fwd[1] < -0.25 && vi % 2 == 0 {
                let k = -cam[1] / fwd[1];
                let hit = add(cam, scale(*fwd, k * 0.92));
                let side = norm(cross(*fwd, *up));
                let su = cross(side, *fwd);
                let side = norm([side[0], 0.0, side[2]]);
                let upd = norm([su[0], 0.0, su[2]]);
                let width = (0.6 * 2.0 * k * (fov * 0.5).tan() * (w / h)).clamp(12.0, 160.0);
                let height = width * 0.5;
                let mut top = 0.0f32;
                for i in 0..7 {
                    for j in 0..4 {
                        let p = add(hit, add(scale(side, width * (i as f32 / 6.0 - 0.5)), scale(upd, height * (j as f32 / 3.0 - 0.5))));
                        top = top.max(geo.roof_at(p[0], p[2]) * self.suburb_scale(p[0], p[2]));
                    }
                }
                let y = top + 0.8;
                if cam[1] > y + 8.0 {
                    let origin = [hit[0] - side[0] * width * 0.5 - upd[0] * height * 0.5, y, hit[2] - side[2] * width * 0.5 - upd[2] * height * 0.5];
                    cands.push(LyricWall { origin, right: side, up: upd, width, height, drape: false, on_wall: false, project: false, vertical: false });
                }
            }
            if vi == 0 || vi == n / 2 {
                let fh = norm([fwd[0], 0.0, fwd[2]]);
                let right = [-fh[2], 0.0, fh[0]];
                for dd in [45.0f32, 70.0] {
                    let c = add(cam, scale(fh, dd));
                    let width = (0.5 * 2.0 * dd * (fov * 0.5).tan() * (w / h)).clamp(20.0, 80.0);
                    let height = width * 0.3;
                    let mut top = 0.0f32;
                    for i in 0..9 {
                        for back in [-4.0f32, 0.0, 4.0] {
                            let p = add(add(c, scale(right, width * (i as f32 / 8.0 - 0.5))), scale(fh, back));
                            top = top.max(geo.roof_at(p[0], p[2]) * self.suburb_scale(p[0], p[2]));
                        }
                    }
                    let origin = [c[0] - right[0] * width * 0.5, top + 1.0, c[2] - right[2] * width * 0.5];
                    cands.push(LyricWall { origin, right, up: [0.0, 1.0, 0.0], width, height, drape: false, on_wall: false, project: false, vertical: false });
                }
            }
            if vi == 0 {
                cands.push(ProjCam { eye: cam, fwd: *fwd, up: *up, fov: *fov }.panel(w / h));
                let fh = norm([fwd[0], 0.0, fwd[2]]);
                let mut spots: Vec<([f32; 3], f32)> = [16.0f32, 22.0, 30.0]
                    .iter()
                    .map(|&dd| (add(cam, add(scale(fh, dd), [0.0, (fwd[1] * dd).max(-dd * 0.2), 0.0])), 0.38))
                    .collect();
                for lift in [0.0f32, 0.18, 0.32] {
                    let dir = norm(add(*fwd, scale(*up, lift)));
                    for dd in [16.0f32, 24.0, 34.0, 48.0, 66.0, 90.0] {
                        spots.push((add(cam, scale(dir, dd)), 0.38));
                    }
                }
                for dd in [50.0f32, 70.0, 95.0] {
                    spots.push((add(cam, add(scale(fh, dd), [0.0, (fwd[1] * dd).max(-dd * 0.12), 0.0])), 0.2));
                }
                for (c, k) in spots {
                    let nrm = norm(sub(cam, c));
                    let right = norm(cross(scale(nrm, -1.0), *up));
                    let upv = cross(right, scale(nrm, -1.0));
                    let dist = len(sub(cam, c));
                    let width = k * 2.0 * dist * (fov * 0.5).tan() * (w / h);
                    let height = width * 0.28;
                    let origin = sub(c, add(scale(right, width * 0.5), scale(upv, height * 0.5)));
                    if c[1] - height * 0.5 > geo.roof_at(c[0], c[2]) * self.suburb_scale(c[0], c[2]) + 0.5 {
                        cands.push(LyricWall { origin, right, up: upv, width, height, drape: false, on_wall: false, project: false, vertical: false });
                    }
                }
            }
            for (bi, b) in geo.walls.iter().enumerate() {
                let (cx, cz) = ((b[0] + b[1]) * 0.5, (b[2] + b[3]) * 0.5);
                let (ox, oz) = (((cam[0] - cx) / span).round() * span, ((cam[2] - cz) / span).round() * span);
                let top = b[4] * self.suburb_scale(cx + ox, cz + oz);
                if top < 3.0 {
                    continue;
                }
                let faces = [
                    ([b[0], b[2]], [b[1], b[2]], [0.0, -1.0]),
                    ([b[1], b[2]], [b[1], b[3]], [1.0, 0.0]),
                    ([b[1], b[3]], [b[0], b[3]], [0.0, 1.0]),
                    ([b[0], b[3]], [b[0], b[2]], [-1.0, 0.0]),
                ];
                for (fi, (a, c, nrm)) in faces.into_iter().enumerate() {
                    let fw = ((c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2)).sqrt();
                    if fw < 3.0 {
                        continue;
                    }
                    let mid = [(a[0] + c[0]) * 0.5 + ox, top * 0.45, (a[1] + c[1]) * 0.5 + oz];
                    let d = sub(cam, mid);
                    let dist = len(d);
                    if !(6.0..=110.0).contains(&dist) || (nrm[0] * d[0] + nrm[1] * d[2]) / dist < 0.35 {
                        continue;
                    }
                    let Some(p) = project(&v.vp, mid, w, h) else { continue };
                    if p[0] < 0.0 || p[0] > w || p[1] < 0.0 || p[1] > h {
                        continue;
                    }
                    if !seen.insert((bi, fi, ox as i32, oz as i32)) {
                        continue;
                    }
                    let nn = [nrm[0], 0.0, nrm[1]];
                    let upv = [0.0, 1.0, 0.0];
                    let right = cross(scale(nn, -1.0), upv);
                    let l = if dot(sub([c[0], 0.0, c[1]], [a[0], 0.0, a[1]]), right) > 0.0 { a } else { c };
                    let height = (top * 0.45).min(fw * 0.45).max(1.0);
                    let y0 = (top * 0.5 - height * 0.5).clamp(0.5, (top - height - 0.3).max(0.5));
                    let origin = add([l[0] + ox, y0, l[1] + oz], add(scale(right, fw * 0.06), scale(nn, 0.06)));
                    let width = fw * 0.88;
                    cands.push(LyricWall { origin, right, up: upv, width, height, drape: false, on_wall: width < 20.0, project: false, vertical: false });
                }
            }
        }
        let mut best: Option<(f32, LyricWall)> = None;
        let mut proj: Option<LyricWall> = None;
        let eye0 = views[0].0.eye;
        for c in cands {
            let probes = self.lyric_probes(geo, &c);
            let first = self.lyric_score(geo, &c, &probes, &views[0].0);
            if first <= 0.0 {
                continue;
            }
            let mut sum = first;
            let mut run = 1;
            for (vi, v) in views.iter().enumerate().skip(1) {
                let moved = if c.project {
                    ProjCam { eye: v.0.eye, fwd: v.1, up: v.2, fov: v.3 }.panel(w / h)
                } else {
                    c.moved(eye0, v.0.eye, (t1 - t0) * vi as f64 / (n - 1) as f64)
                };
                let s = self.lyric_score(geo, &moved, &self.lyric_probes(geo, &moved), &v.0);
                if s <= 0.0 {
                    break;
                }
                sum += s;
                run += 1;
            }
            let step = (t1 - t0) / (n - 1) as f64;
            if (run - 1) as f64 * step < 1.0f64.min(t1 - t0) - 1e-3 {
                continue;
            }
            let cover = run as f32 / n as f32;
            let on_wall = c.is_wall();
            let score = sum / n as f32 * cover * cover * if on_wall { 1.0 } else { 0.8 };
            if c.project {
                proj = Some(c);
            } else if cover >= 0.6 && best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, c));
            }
        }
        best.map(|b| b.1).or(proj)
    }

    /// 刻んだ歌詞の動き: (動かす量, 大きさの倍率)
    pub fn lyric_motion(wall: &LyricWall, eye0: [f32; 3], eye: [f32; 3], dt: f64) -> ([f32; 3], f32) {
        let m = Self::lyric_offset(wall, eye0, eye, dt);
        if wall.drape || wall.is_wall() || wall.project {
            return (m, 1.0);
        }
        let c = wall.center();
        let (d0, d1) = (len(sub(c, eye0)), len(sub(add(c, m), eye)));
        (m, (d1 / d0.max(1e-3)).clamp(0.35, 1.0))
    }

    pub(super) fn lyric_offset(wall: &LyricWall, eye0: [f32; 3], eye: [f32; 3], dt: f64) -> [f32; 3] {
        if wall.drape {
            return [0.0; 3];
        }
        let d = sub(eye, eye0);
        if wall.project {
            return d;
        }
        if wall.is_wall() {
            let along = (dot(d, wall.right) * 0.2).clamp(-wall.width * 0.06, wall.width * 0.06);
            let lift = (d[1] * 0.2).clamp(-wall.height * 0.1, wall.height * 0.1);
            return add(scale(wall.right, along), [0.0, lift, 0.0]);
        }
        let speed = len(d) / dt.max(0.1) as f32;
        let k = (1.0 - 12.0 / speed.max(1e-3)).clamp(0.3, 0.85);
        scale(d, k)
    }

    /// 今のカメラから、刻んだ歌詞が読めるか
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn lyric_visible(&self, geo: &CityGeometry, wall: &LyricWall, t: f64, size: (f32, f32), motion: f32) -> bool {
        let (v, ..) = self.view_check(geo, t, size, motion);
        let probes = self.lyric_probes(geo, wall);
        self.lyric_score(geo, wall, &probes, &v) > 0.0
    }

}
