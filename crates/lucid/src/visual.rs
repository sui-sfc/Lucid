//! 再生位置から「今この瞬間の見た目のパラメータ」を作る層。
//!
//! Visual Score (曲全体の台本) とリアルタイムスペクトル (細かい揺れ) を合わせて、
//! シェーダーに渡す値 ([`Globals`]) と粒子 ([`Particle`]) を毎フレーム更新する。
//! GPU には依存しないので、演出の調整はこのファイルとシェーダーで完結する。

use bytemuck::{Pod, Zeroable};
use lucid_core::VisualScore;
use lucid_core::lyrics::lexicon::Motif;
use lucid_core::score::{CueKind, index_at};
use lucid_core::spectrum::BANDS;

/// シェーダーの `Globals` と同じ並び (すべて vec4 にして詰め物の問題を避ける)。
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Globals {
    /// 画面幅, 高さ, 映像の時間 (テンポで速さが変わる), 曲の再生位置
    pub res_time: [f32; 4],
    /// 拍内の位相, 拍のパルス, 小節内の位相, 小節頭のパルス
    pub beat: [f32; 4],
    /// 音量, 低域, 中域, 高域
    pub energy: [f32; 4],
    /// 明るさ (スペクトル重心), オンセットのパルス, 溜め (0..1), ドロップ (0..1)
    pub feel: [f32; 4],
    /// 快さ, 激しさ, ブレイク (0..1), コードによる色相ずらし (ラジアン)
    pub mood: [f32; 4],
    pub col_bg: [f32; 4],
    pub col_main: [f32; 4],
    pub col_accent: [f32; 4],
    /// フェードイン, 再生中か, 歌詞の表示中 (0..1), ワイヤーモード (0..1)
    pub misc: [f32; 4],
    pub spectrum: [[f32; 4]; BANDS / 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Particle {
    /// 位置 (x は -aspect..aspect, y は -1..1)
    pub pos: [f32; 2],
    pub vel: [f32; 2],
    pub color: [f32; 4],
    /// 大きさ, 形 (0 丸, 1 線, 2 星, 3 花びら), 回転, 寿命の残り (0..1)
    pub params: [f32; 4],
}

const MAX_PARTICLES: usize = 4000;

struct Sim {
    p: Particle,
    life: f32,
    max_life: f32,
    spin: f32,
    gravity: f32,
    drag: f32,
}

/// 粒子の振る舞い。歌詞のモチーフから選ぶ (歌詞が無ければ Burst)。
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Style {
    Burst,
    Rain,
    Snow,
    Rise,
    Petals,
    Sparkle,
    Drift,
}

impl Style {
    pub fn from_motif(m: Option<Motif>) -> Self {
        match m {
            Some(Motif::Rain | Motif::Tears) => Style::Rain,
            Some(Motif::Snow) => Style::Snow,
            Some(Motif::Fire | Motif::Sun) => Style::Rise,
            Some(Motif::Flower | Motif::Heart) => Style::Petals,
            Some(Motif::Star | Motif::Night | Motif::Moon | Motif::Dream | Motif::City) => Style::Sparkle,
            Some(Motif::Wind | Motif::Sea) => Style::Drift,
            None => Style::Burst,
        }
    }
}

pub struct VisualState {
    pub globals: Globals,
    sims: Vec<Sim>,
    pub particles: Vec<Particle>,
    visual_time: f32,
    last_t: f64,
    beat_pulse: f32,
    down_pulse: f32,
    onset_pulse: f32,
    hue: f32,
    lyric_presence: f32,
    fade_in: f32,
    rng: u32,
    pub style: Style,
    /// ワイヤーモードのとき 1 (背景と粒子を控えめにする)。切り替えはなめらかに
    pub wire_mode: f32,
    wire_target: f32,
    /// 曲全体の代表モチーフ
    song_motif: Option<Motif>,
}

impl VisualState {
    pub fn new() -> Self {
        Self {
            globals: Globals::zeroed(),
            sims: Vec::with_capacity(MAX_PARTICLES),
            particles: Vec::with_capacity(MAX_PARTICLES),
            visual_time: 0.0,
            last_t: 0.0,
            beat_pulse: 0.0,
            down_pulse: 0.0,
            onset_pulse: 0.0,
            hue: 0.0,
            lyric_presence: 0.0,
            fade_in: 0.0,
            rng: 0x1234_5678,
            style: Style::Burst,
            wire_mode: 1.0,
            wire_target: 1.0,
            song_motif: None,
        }
    }

    pub fn set_wire_mode(&mut self, on: bool) {
        self.wire_target = if on { 1.0 } else { 0.0 };
    }

    pub fn reset_for(&mut self, score: &VisualScore) {
        let target = self.wire_target;
        *self = Self::new();
        self.wire_target = target;
        self.wire_mode = target;
        self.song_motif = score.lyrics.as_ref().and_then(|l| l.motifs.first()).map(|m| m.0);
        self.style = Style::from_motif(self.song_motif);
    }

    fn rand(&mut self) -> f32 {
        // xorshift: 粒子のばらつき用なので質より速さ
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }

    /// 1 フレーム進める。`t` は曲の再生位置、`dt` は前フレームからの実時間。
    pub fn update(&mut self, score: Option<&VisualScore>, t: f64, dt: f32, size: (f32, f32), playing: bool, spectrum: &[f32; BANDS]) {
        let g = &mut self.globals;
        let aspect = size.0 / size.1.max(1.0);
        g.res_time[0] = size.0;
        g.res_time[1] = size.1;
        g.res_time[3] = t as f32;
        for (i, c) in spectrum.chunks(4).enumerate() {
            g.spectrum[i] = [c[0], c[1], c[2], c[3]];
        }
        let decay = |v: &mut f32, tau: f32| *v *= (-dt / tau).exp();
        decay(&mut self.beat_pulse, 0.18);
        decay(&mut self.down_pulse, 0.35);
        decay(&mut self.onset_pulse, 0.12);
        self.wire_mode += (self.wire_target - self.wire_mode) * (1.0 - (-dt / 0.4).exp());
        let wire_mode = self.wire_mode;

        let Some(score) = score else {
            // 曲が無いときは待機画面としてゆっくり動かす
            self.visual_time += dt * 0.3;
            let g = &mut self.globals;
            g.res_time[2] = self.visual_time;
            g.col_bg = [0.02, 0.02, 0.04, 1.0];
            g.col_main = [0.25, 0.3, 0.6, 1.0];
            g.col_accent = [0.6, 0.3, 0.7, 1.0];
            g.energy = [0.2, 0.1, 0.1, 0.1];
            g.misc = [1.0, 0.0, 0.0, wire_mode];
            self.step_particles(dt, aspect);
            return;
        };
        let m = &score.music;

        // シーク (大きく飛んだ) を検出したら粒子を消して、拍の検出が暴走しないようにする
        let jumped = (t - self.last_t).abs() > 0.5;
        let prev_t = if jumped { t } else { self.last_t };
        self.last_t = t;

        // ── 拍・オンセット ──
        let bi = index_at(&m.beats, t, |b| b.t);
        let (mut beat_phase, mut bar_phase) = (0.0, 0.0);
        if let Some(i) = bi {
            let b = m.beats[i];
            let next = m.beats.get(i + 1).map(|n| n.t).unwrap_or(b.t + 0.5);
            beat_phase = ((t - b.t) / (next - b.t).max(1e-3)) as f32;
            let down_i = (0..=i).rev().find(|&k| m.beats[k].downbeat).unwrap_or(i);
            bar_phase = ((i - down_i) as f32 + beat_phase) / 4.0;
            if b.t > prev_t && b.t <= t && playing {
                self.beat_pulse = (0.4 + b.strength).min(1.0);
                if b.downbeat {
                    self.down_pulse = 1.0;
                }
            }
        }
        let oi_prev = index_at(&m.onsets, prev_t, |o| o.t).map_or(0, |i| i + 1);
        let oi_now = index_at(&m.onsets, t, |o| o.t).map_or(0, |i| i + 1);
        let mut new_onsets = Vec::new();
        if playing && !jumped {
            for o in &m.onsets[oi_prev.min(oi_now)..oi_now] {
                self.onset_pulse = self.onset_pulse.max(o.strength);
                new_onsets.push(o.strength);
            }
        }

        // ── 連続値 ──
        let env = &m.envelope;
        let energy = env.sample(&env.energy, t);
        let low = env.sample(&env.low, t);
        let mid = env.sample(&env.mid, t);
        let high = env.sample(&env.high, t);
        let bright = env.sample(&env.brightness, t);

        // ── 演出キュー ──
        let (mut build, mut drop, mut brk) = (0.0f32, 0.0f32, 0.0f32);
        for c in &score.direction.cues {
            if t < c.start || t > c.end + 1.5 {
                continue;
            }
            let p = ((t - c.start) / (c.end - c.start).max(1e-3)) as f32;
            match c.kind {
                CueKind::BuildUp if t <= c.end => build = build.max(p.clamp(0.0, 1.0).powi(2) * c.strength),
                CueKind::Drop => drop = drop.max((-(t - c.start) as f32 * 1.8).exp() * c.strength),
                CueKind::Breakdown => {
                    let edge = ((t - c.start).min(c.end - t) as f32 / 1.5).clamp(0.0, 1.0);
                    brk = brk.max(edge * c.strength);
                }
                _ => {}
            }
        }
        let drop_started = score.direction.cues.iter().any(|c| c.kind == CueKind::Drop && c.start > prev_t && c.start <= t);

        // ── 配色: 区間の頭で 1.5 秒かけて前の配色から移る ──
        let pals = &score.direction.palettes;
        let colors = match index_at(pals, t, |p| p.t) {
            Some(i) => {
                let cur = pals[i].colors;
                let k = (((t - pals[i].t) / 1.5) as f32).clamp(0.0, 1.0);
                let k = k * k * (3.0 - 2.0 * k);
                match i.checked_sub(1) {
                    Some(p) => lerp3(pals[p].colors, cur, k),
                    None => cur,
                }
            }
            None => pals.first().map(|p| p.colors).unwrap_or([[0.02; 3], [0.3; 3], [0.5; 3]]),
        };
        let target_hue = score.chord_at(t).map(|(i, _)| score.direction.chord_hue[i]).unwrap_or(0.0);
        self.hue += (target_hue - self.hue) * (1.0 - (-dt / 0.6).exp());

        // ── 歌詞 ──
        let mut line_motif = None;
        let mut in_line = false;
        if let Some(l) = &score.lyrics
            && let Some(i) = index_at(&l.lines, t, |x| x.start)
            && t < l.lines[i].end
        {
            in_line = true;
            line_motif = l.lines[i].motifs.first().copied();
        }
        let target = if in_line { 1.0 } else { 0.0 };
        self.lyric_presence += (target - self.lyric_presence) * (1.0 - (-dt / 0.4).exp());
        self.style = Style::from_motif(line_motif.or(self.song_motif));

        if playing {
            self.fade_in = (self.fade_in + dt / 1.5).min(1.0);
            // 映像の時間はテンポと盛り上がりで速くなる。ブレイクでは遅く
            let bpm = if m.bpm > 0.0 { m.bpm } else { 90.0 };
            let speed = (bpm / 120.0).clamp(0.6, 1.5) * (0.5 + 0.8 * energy + 0.6 * build) * (1.0 - 0.5 * brk);
            self.visual_time += dt * speed;
        }

        let mood = score.direction.mood;
        let g = &mut self.globals;
        g.res_time[2] = self.visual_time;
        g.beat = [beat_phase, self.beat_pulse, bar_phase, self.down_pulse];
        g.energy = [energy, low, mid, high];
        g.feel = [bright, self.onset_pulse, build, drop];
        g.mood = [mood.valence, mood.arousal, brk, self.hue];
        g.col_bg = rgba(colors[0]);
        g.col_main = rgba(colors[1]);
        g.col_accent = rgba(colors[2]);
        g.misc = [self.fade_in, playing as u8 as f32, self.lyric_presence, wire_mode];

        // ── 粒子の発生 ──
        if jumped {
            self.sims.clear();
        }
        for s in new_onsets {
            let n = (s * (8.0 + 30.0 * energy)) as usize;
            self.emit(n, s, aspect, colors, false);
        }
        if drop_started {
            self.emit(400, 1.0, aspect, colors, true);
        }
        // 溜めの間は中心へ吸い込まれる粒を出し続ける
        if build > 0.05 && playing {
            let n = (build * 200.0 * dt) as usize + (self.rand() < build * 200.0 * dt % 1.0) as usize;
            for _ in 0..n {
                let a = self.rand() * std::f32::consts::TAU;
                let r = 1.4 * aspect.max(1.0);
                let pos = [a.cos() * r, a.sin() * r];
                let vel = [-a.cos() * 1.2, -a.sin() * 1.2];
                self.push(pos, vel, colors[2], 0.012, 1.0, 1.2, 0.0, 0.0);
            }
        }
        self.step_particles(dt, aspect);
    }

    fn emit(&mut self, n: usize, strength: f32, aspect: f32, colors: [[f32; 3]; 3], drop: bool) {
        let style = if drop { Style::Burst } else { self.style };
        // 長く残る粒子 (雪・花びら) は数を減らして、画面が埋まらないようにする
        let density = match style {
            Style::Snow => 0.35,
            Style::Petals => 0.2,
            Style::Rise | Style::Drift => 0.6,
            _ => 1.0,
        };
        let n = (n as f32 * density).round() as usize;
        for _ in 0..n {
            if self.sims.len() >= MAX_PARTICLES {
                break;
            }
            let (r1, r2, r3) = (self.rand(), self.rand(), self.rand());
            let col = if r3 < 0.35 { colors[2] } else { colors[1] };
            let size = 0.004 + 0.012 * r3 * strength;
            match style {
                Style::Burst => {
                    let a = r1 * std::f32::consts::TAU;
                    let sp = (0.2 + 1.2 * r2) * (if drop { 2.2 } else { 0.8 + strength });
                    let r0 = if drop { 0.05 } else { 0.32 };
                    self.push([a.cos() * r0, a.sin() * r0], [a.cos() * sp, a.sin() * sp], col, size, 0.0, 1.2 + r2, 0.0, 1.6);
                }
                Style::Rain => {
                    let x = (r1 * 2.0 - 1.0) * aspect;
                    self.push([x, 1.1], [-0.15, -(1.8 + 1.5 * r2)], col, size * 0.8, 1.0, 1.4, 0.0, 0.0);
                }
                Style::Snow => {
                    let x = (r1 * 2.0 - 1.0) * aspect;
                    self.push([x, 1.05], [(r2 - 0.5) * 0.2, -(0.15 + 0.2 * r2)], col, size * 1.3, 0.0, 6.0, -0.02, 0.0);
                }
                Style::Rise => {
                    let x = (r1 * 2.0 - 1.0) * aspect * 0.8;
                    self.push([x, -1.05], [(r2 - 0.5) * 0.3, 0.4 + 0.8 * r2], col, size * 1.2, 0.0, 2.2, 0.25, 0.3);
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
                    self.push([-aspect - 0.1, y], [0.8 + 1.2 * r2, (r3 - 0.5) * 0.2], col, size, 1.0, 2.5, 0.0, 0.0);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push(&mut self, pos: [f32; 2], vel: [f32; 2], col: [f32; 3], size: f32, shape: f32, life: f32, gravity: f32, drag: f32) {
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

    fn step_particles(&mut self, dt: f32, aspect: f32) {
        let t = self.visual_time;
        let flow = self.globals.energy[0];
        for s in &mut self.sims {
            s.life -= dt;
            let p = &mut s.p;
            // ゆるい渦で流れを付ける (音量が大きいほど強く)
            let swirl = 0.15 * flow * (p.pos[1] * 3.0 + t).sin();
            p.vel[0] += swirl * dt;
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

fn rgba(c: [f32; 3]) -> [f32; 4] {
    [c[0], c[1], c[2], 1.0]
}

fn lerp3(a: [[f32; 3]; 3], b: [[f32; 3]; 3], k: f32) -> [[f32; 3]; 3] {
    let mut o = a;
    for i in 0..3 {
        for j in 0..3 {
            o[i][j] = a[i][j] + (b[i][j] - a[i][j]) * k;
        }
    }
    o
}
