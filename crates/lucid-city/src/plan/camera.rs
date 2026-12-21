//! `CityPlan` のカメラ: ショットごとの位置・注視点・画角と、揺れを入れない基準カメラ。

use super::*;

impl CityPlan {
    /// カメラの位置・注視点・上方向・画角
    pub(super) fn camera(&self, geo: &CityGeometry, shot: &Shot, t: f64, motion: f32) -> ([f32; 3], [f32; 3], [f32; 3], f32) {
        let (mut eye, mut look, up, fov) = self.camera_raw(geo, shot, t, motion);
        if !shot.kind.on_street() {
            if shot.kind != ShotKind::DroneRise {
                eye[1] += shot.lift;
                look[1] += shot.lift;
            }
            let floor = self.ground(geo, eye[0], eye[2]) + 3.0;
            if eye[1] < floor {
                look[1] += floor - eye[1];
                eye[1] = floor;
            }
        }
        (eye, look, up, fov)
    }

    pub(super) fn camera_raw(&self, geo: &CityGeometry, shot: &Shot, t: f64, motion: f32) -> ([f32; 3], [f32; 3], [f32; 3], f32) {
        let sc = &self.scans[shot.scan];
        let ts = (t - shot.start).max(0.0) as f32;
        let dur = (shot.end - shot.start).max(0.5) as f32;
        let u = (ts / dur).clamp(0.0, 1.0);
        let r = |k: u32| hash01(shot.seed, k);
        let mv = 0.35 + 0.9 * motion;
        let o = [sc.shift[0], 0.0, sc.shift[1]];
        let target = sub(sc.origin, o);
        let a0 = r(1) * std::f32::consts::TAU;
        let up = [0.0, 1.0, 0.0];
        let (eye, look, up_v, fov) = match shot.kind {
            ShotKind::Establish => {
                let a = a0 + ts * 0.02 * mv;
                let dist = 95.0 - 18.0 * u * mv;
                let eye = [target[0] + a.cos() * dist, 55.0 + 10.0 * r(2), target[2] + a.sin() * dist];
                (eye, [target[0], target[1] * 0.3, target[2]], up, 0.75)
            }
            ShotKind::Overhead => {
                let a = a0 + ts * 0.04 * mv;
                let hgt = 80.0 - 14.0 * u * mv + 18.0 * r(2);
                let eye = [target[0] + 0.01, hgt, target[2]];
                (eye, [target[0], 0.0, target[2]], [a.cos(), 0.0, a.sin()], 0.85)
            }
            ShotKind::Orbit => {
                let a = a0 + ts * (0.06 + 0.06 * r(3)) * mv * if r(4) < 0.5 { 1.0 } else { -1.0 };
                let dist = 34.0 + 14.0 * r(2) - 5.0 * u;
                let eye = [target[0] + a.cos() * dist, 22.0 + 14.0 * r(5) + target[1] * 0.4, target[2] + a.sin() * dist];
                (eye, [target[0], target[1] * 0.45, target[2]], up, 0.9)
            }
            ShotKind::StreetRush => {
                let (center, dir, width) = street_near(geo, target, shot.seed, r(6) < 0.5);
                let side = [-dir[2], 0.0, dir[0]];
                let speed = (26.0 + 16.0 * r(2)) * (0.5 + 0.7 * motion);
                let along = -speed * dur * 0.35 + speed * ts;
                let ph = ts * (1.8 + 0.8 * r(7)) + r(7) * 6.0;
                let sway = width * 0.32 * ph.sin();
                let alt = 1.4 + 0.5 * r(8) + 0.25 * (ts * 3.1).sin();
                let eye = add(add(add(center, scale(dir, along)), scale(side, sway)), [0.0, alt, 0.0]);
                let look = add(add(eye, scale(dir, 24.0)), scale(side, width * 0.25 * (ph + 0.6).sin()));
                let look = add(look, [0.0, -0.8, 0.0]);
                let bank = 0.22 * ph.cos();
                (eye, look, norm(add(up, scale(side, bank))), 1.35)
            }
            ShotKind::DiveBomb => {
                let (center, dir, _) = street_near(geo, target, shot.seed, r(6) < 0.5);
                let t1 = (shot.pivot - shot.start).max(0.3) as f32;
                let top = 70.0 + 30.0 * r(2);
                let run = 55.0 + 25.0 * r(3);
                let floor = 1.8;
                let v = run / t1;
                let pos = |tt: f32| -> [f32; 3] {
                    let x = -run + v * tt;
                    let y = if tt < t1 { floor + (top - floor) * (1.0 - tt / t1).powi(2) } else { floor + 0.3 * ((tt - t1) * 2.5).sin() };
                    add(add(center, scale(dir, x)), [0.0, y, 0.0])
                };
                let eye = pos(ts);
                let ahead = pos(ts + 0.35);
                let tang = norm(sub(ahead, eye));
                let look = add(eye, scale(add(tang, [0.0, -0.08, 0.0]), 20.0));
                let side = [-dir[2], 0.0, dir[0]];
                let roll = 0.12 * (ts * 1.7).sin() * (1.0 - smooth(ts / t1));
                let up_v = if tang[1].abs() > 0.97 { dir } else { up };
                (eye, look, norm(add(up_v, scale(side, roll))), 1.2)
            }
            ShotKind::DroneLow => {
                let st = geo
                    .streets
                    .iter()
                    .filter(|s| s.width > 1.5)
                    .min_by(|a, b| {
                        dist_seg([target[0], target[2]], a.a, a.b)
                            .total_cmp(&(dist_seg([target[0], target[2]], b.a, b.b) + 3.0 * hash01(shot.seed, 9)))
                    })
                    .copied()
                    .unwrap_or(Street { a: [-WORLD, 0.0], b: [WORLD, 0.0], width: 3.0 });
                let (dx, dz) = (st.b[0] - st.a[0], st.b[1] - st.a[1]);
                let l = (dx * dx + dz * dz).sqrt().max(1e-4);
                let mut dir = [dx / l, 0.0, dz / l];
                let k = ((target[0] - st.a[0]) * dir[0] + (target[2] - st.a[1]) * dir[2]).clamp(0.0, l);
                if r(6) < 0.5 {
                    dir = scale(dir, -1.0);
                }
                let center = [st.a[0] + dx / l * k, 0.0, st.a[1] + dz / l * k];
                let speed = (4.0 + 5.0 * r(2)) * mv;
                let along = -speed * dur * 0.55 + speed * ts;
                let side = [-dir[2], 0.0, dir[0]];
                let sway = (st.width * 0.22) * (ts * 0.9 + r(7) * 6.0).sin();
                let alt = 2.6 + 1.4 * r(8) + 0.8 * (ts * 0.6).sin();
                let eye = add(add(add(center, scale(dir, along)), scale(side, sway)), [0.0, alt, 0.0]);
                let look = add(add(eye, scale(dir, 18.0)), [0.0, -2.2 + 1.5 * r(9), 0.0]);
                let bank = 0.09 * (ts * 0.9 + r(7) * 6.0).cos();
                (eye, look, norm(add(up, scale(side, bank))), 1.15)
            }
            ShotKind::DroneRise => {
                let a = a0 + ts * (0.18 + 0.1 * r(3)) * mv;
                let radius = 14.0 + shot.lift + 0.8 * sc.origin[1].sqrt() + 5.0 * u;
                let top = target[1] + 10.0;
                let alt = 1.5 + (top - 1.5) * smooth(u * 1.1);
                let eye = [target[0] + a.cos() * radius, alt, target[2] + a.sin() * radius];
                let look = [target[0], (alt + 2.0).min(target[1] * 0.8), target[2]];
                (eye, look, up, 1.05)
            }
            ShotKind::Telephoto => {
                let dist = 150.0 + 40.0 * r(2);
                let eye = [target[0] + a0.cos() * dist, 10.0 + 14.0 * r(3), target[2] + a0.sin() * dist];
                let side = [-a0.sin(), 0.0, a0.cos()];
                let pan = (u - 0.5) * (14.0 + 10.0 * r(4)) * mv * if r(5) < 0.5 { 1.0 } else { -1.0 };
                let look = add([target[0], target[1] * 0.55, target[2]], scale(side, pan));
                (eye, look, up, 0.16 + 0.06 * r(6) - 0.03 * u)
            }
            ShotKind::LowAngle => {
                let (center, dir, width) = street_near(geo, target, shot.seed, r(6) < 0.5);
                let side = [-dir[2], 0.0, dir[0]];
                let back = 10.0 + 8.0 * r(2) - 5.0 * u * mv;
                let eye = add(add(sub(center, scale(dir, back)), scale(side, width * 0.3 * (r(3) - 0.5))), [0.0, 0.5 + 0.3 * r(4), 0.0]);
                let look = [target[0], target[1] * (0.9 + 0.5 * u) + 6.0, target[2]];
                let roll = (r(7) - 0.5) * 0.35;
                (eye, look, norm(add(up, scale(side, roll))), 1.25)
            }
            ShotKind::Route => match &self.flight {
                Some(fl) => return fl.camera(t, motion),
                None => ([target[0] + 60.0, 50.0, target[2]], target, up, 0.9),
            },
            ShotKind::LookUp => {
                let (center, dir, width) = street_near(geo, target, shot.seed, r(6) < 0.5);
                let side = [-dir[2], 0.0, dir[0]];
                let eye = add(add(center, scale(side, width * 0.25 * (r(3) - 0.5))), [0.0, 0.6 + 0.4 * u, 0.0]);
                let to_t = norm([target[0] - eye[0], 0.0, target[2] - eye[2]]);
                let tilt = 0.25 + 0.15 * r(4);
                let look = add(eye, add([0.0, 30.0, 0.0], scale(to_t, 30.0 * tilt)));
                let spin = a0 + ts * (0.05 + 0.05 * r(5)) * mv * if r(7) < 0.5 { 1.0 } else { -1.0 };
                (eye, look, [spin.cos(), 0.0, spin.sin()], 1.2 + 0.25 * r(8))
            }
            ShotKind::DollyZoom => {
                let size = 22.0 + 0.4 * target[1];
                let fov = 1.3 - 1.0 * smooth(u);
                let dist = size / (fov * 0.5).tan();
                let a = a0 + 0.05 * ts * mv;
                let alt = target[1] * 0.5 + 6.0 + 8.0 * r(2);
                let eye = [target[0] + a.cos() * dist, alt + 0.04 * dist, target[2] + a.sin() * dist];
                (eye, [target[0], target[1] * 0.5, target[2]], up, fov)
            }
            ShotKind::Tracking => {
                let dir = [a0.cos(), 0.0, a0.sin()];
                let side = [-dir[2], 0.0, dir[0]];
                let speed = (7.0 + 6.0 * r(2)) * mv;
                let alt = (target[1] * 0.55).max(10.0) + 10.0 * r(3);
                let off = 34.0 + 14.0 * r(4);
                let start = add(sub(target, scale(side, off)), scale(dir, -speed * dur * 0.5));
                let eye = add(add(start, scale(dir, speed * ts)), [0.0, alt - start[1], 0.0]);
                let look = add(add(eye, scale(side, off)), [0.0, target[1] * 0.4 - alt, 0.0]);
                (eye, look, up, 0.7 + 0.25 * r(5))
            }
            ShotKind::Fisheye => {
                let dir = [a0.cos(), 0.0, a0.sin()];
                let speed = (10.0 + 8.0 * r(2)) * mv;
                let start = sub(target, scale(dir, speed * dur * 0.6));
                let alt = target[1] * 0.75 + 8.0;
                let eye = add(add(start, scale(dir, speed * ts)), [0.0, alt - start[1], 0.0]);
                let look = add(add(eye, scale(dir, 15.0)), [0.0, -4.0, 0.0]);
                let side = [-dir[2], 0.0, dir[0]];
                (eye, look, norm(add(up, scale(side, 0.15 * (ts * 0.7).sin()))), 1.95)
            }
            ShotKind::DroneFlyover => {
                let dir = [a0.cos(), 0.0, a0.sin()];
                let speed = (9.0 + 6.0 * r(2)) * mv;
                let start = sub(target, scale(dir, speed * dur * 0.5));
                let alt = 16.0 + 10.0 * r(3);
                let eye = add(add(start, scale(dir, speed * ts)), [0.0, alt - start[1], 0.0]);
                let look = add(add(eye, scale(dir, 22.0)), [0.0, -alt * 0.75, 0.0]);
                (eye, look, up, 1.0)
            }
        };
        (add(eye, o), add(look, o), up_v, fov)
    }

    /// 撮り方 (ショット) とカメラ。画角や傾きのショットごとのばらつきまで入れる (キックの揺れは入れない)
    pub(super) fn base_view(&self, geo: &CityGeometry, shot: &Shot, t: f64, motion: f32) -> ([f32; 3], [f32; 3], [f32; 3], f32) {
        let (eye, look, mut up, mut fov) = self.camera(geo, shot, t, motion);
        if matches!(shot.kind, ShotKind::Orbit | ShotKind::DroneFlyover | ShotKind::Establish | ShotKind::DroneRise) {
            fov *= 0.75 + 0.55 * hash01(shot.seed, 31);
            if hash01(shot.seed, 32) < 0.35 {
                let fwd = norm(sub(look, eye));
                let side = norm(cross(fwd, up));
                up = norm(add(up, scale(side, (hash01(shot.seed, 33) - 0.5) * 0.6)));
            }
        }
        (eye, look, up, fov)
    }

    pub(super) fn shot_at(&self, t: f64) -> Shot {
        let i = self.shots.partition_point(|s| s.start <= t).saturating_sub(1);
        self.shots.get(i).cloned().unwrap_or(Shot {
            start: 0.0,
            end: 8.0,
            kind: ShotKind::Establish,
            seed: self.seed,
            scan: 0,
            pivot: 0.0,
            lift: 0.0,
        })
    }

    /// カメラ (揺れを入れない) の位置
    pub fn eye_at(&self, geo: &CityGeometry, t: f64, size: (f32, f32), motion: f32) -> [f32; 3] {
        self.view_check(geo, t, size, motion).0.eye
    }

    /// カメラ (揺れを入れない) の位置・前・上
    pub fn camera_at(&self, geo: &CityGeometry, t: f64, size: (f32, f32), motion: f32) -> ProjCam {
        let (v, fwd, up, fov) = self.view_check(geo, t, size, motion);
        ProjCam { eye: v.eye, fwd, up, fov }
    }

}
