//! 粒子の発生と動き。

use super::*;

impl VisualState {
    pub(super) fn emit(&mut self, n: usize, strength: f32, aspect: f32, colors: [[f32; 3]; 3], drop: bool, kind: OnsetKind) {
        let style = if drop { Style::Burst } else { self.style };
        let density = match style {
            Style::Snow => 0.35,
            Style::Petals => 0.22,
            Style::Rise | Style::Drift | Style::Cyber => 0.65,
            _ => 1.0,
        };
        let n = (n as f32 * density).round() as usize;
        for _ in 0..n {
            if self.sims.len() >= MAX_PARTICLES {
                break;
            }
            let (r1, r2, r3) = (self.rand(), self.rand(), self.rand());
            let col = if r3 < 0.38 { colors[2] } else { colors[1] };
            let size = 0.0045 + 0.012 * r3 * strength;

            // スネア打撃時は鋭いサイバー六角片を少し混ぜる
            if !drop && kind == OnsetKind::Snare && r3 > 0.72 {
                let a = r1 * std::f32::consts::TAU;
                let sp = 0.7 + 1.1 * r2;
                self.push([a.cos() * 0.25, a.sin() * 0.25], [a.cos() * sp, a.sin() * sp], colors[2], size * 1.5, 4.0, 0.8 + 0.5 * r2, 0.0, 1.8);
                if let Some(s) = self.sims.last_mut() {
                    s.spin = (r2 - 0.5) * 9.0;
                }
                continue;
            }

            match style {
                Style::Burst => {
                    let a = r1 * std::f32::consts::TAU;
                    let sp = (0.25 + 1.3 * r2) * (if drop { 2.3 } else { 0.8 + strength });
                    let r0 = if drop { 0.05 } else { 0.32 };
                    let shape = if r3 > 0.7 { 4.0 } else { 0.0 };
                    self.push([a.cos() * r0, a.sin() * r0], [a.cos() * sp, a.sin() * sp], col, size * if shape > 3.0 { 1.4 } else { 1.0 }, shape, 1.2 + r2, 0.0, 1.5);
                }
                Style::Rain => {
                    let x = (r1 * 2.0 - 1.0) * aspect;
                    self.push([x, 1.1], [-0.15, -(1.9 + 1.5 * r2)], col, size * 0.8, 1.0, 1.35, 0.0, 0.0);
                }
                Style::Snow => {
                    let x = (r1 * 2.0 - 1.0) * aspect;
                    self.push([x, 1.05], [(r2 - 0.5) * 0.2, -(0.15 + 0.2 * r2)], col, size * 1.3, 0.0, 6.0, -0.02, 0.0);
                }
                Style::Rise => {
                    let x = (r1 * 2.0 - 1.0) * aspect * 0.85;
                    self.push([x, -1.05], [(r2 - 0.5) * 0.3, 0.45 + 0.85 * r2], col, size * 1.2, 0.0, 2.2, 0.25, 0.3);
                }
                Style::Petals => {
                    let x = (r1 * 2.0 - 1.0) * aspect;
                    self.push([x, 1.05], [0.15 + 0.3 * r2, -(0.2 + 0.3 * r2)], col, size * 1.5, 3.0, 4.0, -0.03, 0.0);
                    if let Some(s) = self.sims.last_mut() {
                        s.spin = (r2 - 0.5) * 6.0;
                    }
                }
                Style::Sparkle => {
                    let (x, y) = ((r1 * 2.0 - 1.0) * aspect, r2 * 2.0 - 1.0);
                    self.push([x, y], [0.0, 0.0], col, size * 2.5, 2.0, 0.6 + r3, 0.0, 0.0);
                }
                Style::Drift => {
                    let y = r1 * 2.0 - 1.0;
                    self.push([-aspect - 0.1, y], [0.85 + 1.25 * r2, (r3 - 0.5) * 0.2], col, size, 1.0, 2.5, 0.0, 0.0);
                }
                Style::Cyber => {
                    if r2 < 0.55 {
                        // 縦に降り注ぐネオン・デジタルデータ雨
                        let x = (r1 * 2.0 - 1.0) * aspect;
                        self.push([x, 1.15], [0.0, -(0.9 + 1.1 * r3)], col, size * 0.9, 5.0, 2.4, 0.0, 0.0);
                    } else {
                        // 空間から浮き上がる六角サイバーシャード
                        let x = (r1 * 2.0 - 1.0) * aspect * 0.9;
                        self.push([x, -1.0], [(r3 - 0.5) * 0.2, 0.35 + 0.55 * r2], col, size * 1.6, 4.0, 2.6, 0.05, 0.2);
                        if let Some(s) = self.sims.last_mut() {
                            s.spin = (r3 - 0.5) * 4.5;
                        }
                    }
                }
                Style::Slash => {
                    // 高速斜め斬撃スパーク
                    let (x, y) = ((r1 * 2.0 - 1.0) * aspect * 0.7, (r2 * 2.0 - 1.0) * 0.6);
                    let dir = if r3 > 0.5 { 1.0 } else { -1.0 };
                    self.push([x, y], [dir * (1.8 + 1.6 * r2), 0.7 + 1.1 * r3], col, size * 1.1, 1.0, 0.65 + 0.4 * r3, -0.3, 1.1);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn push(&mut self, pos: [f32; 2], vel: [f32; 2], col: [f32; 3], size: f32, shape: f32, life: f32, gravity: f32, drag: f32) {
        if self.sims.len() >= MAX_PARTICLES {
            return;
        }
        self.sims.push(Sim {
            p: Particle { pos, vel, color: [col[0], col[1], col[2], 1.0], params: [size, shape, 0.0, 1.0] },
            life,
            max_life: life,
            spin: 0.0,
            gravity,
            drag,
        });
    }

    pub(super) fn step_particles(&mut self, dt: f32, aspect: f32) {
        let t = self.visual_time;
        let flow = self.globals.energy[0];
        // ブレイク直前は寿命を早めて溶かす (Particle Dissolve)
        let dissolve = 1.0 + 4.0 * self.pre_break;
        for s in &mut self.sims {
            s.life -= dt * dissolve;
            let p = &mut s.p;
            // デジタルデータ雨 (shape 5) は真っ直ぐ落とし、他はゆるい渦で流れを付ける
            if p.params[1] < 4.5 {
                let swirl = 0.15 * flow * (p.pos[1] * 3.0 + t).sin();
                p.vel[0] += swirl * dt;
            }
            p.vel[1] += s.gravity * dt;
            let k = (-s.drag * dt).exp();
            p.vel[0] *= k;
            p.vel[1] *= k;
            p.pos[0] += p.vel[0] * dt;
            p.pos[1] += p.vel[1] * dt;
            p.params[2] += s.spin * dt;
            p.params[3] = (s.life / s.max_life).clamp(0.0, 1.0);
        }
        let lim = aspect + 0.3;
        self.sims.retain(|s| s.life > 0.0 && s.p.pos[0].abs() < lim + 1.0 && s.p.pos[1].abs() < 1.6);
        self.particles.clear();
        self.particles.extend(self.sims.iter().map(|s| s.p));
    }
}
