//! 歌詞に沿ったワイヤーアニメーション + サイバーパンク・ベクター HUD。
//!
//! Visual Score の [`WireScene`] (歌詞の 1 行 = 1 場面) を、次の順に絵にする:
//! 1. 形を作る ([`crate::wire_shapes`]): 行のモチーフ (雨・花・刃・電脳・時計…) や感情から選ばれた形
//! 2. 描き進める: 行が歌われるのに合わせて、線が一筆書きのように伸びていく
//! 3. 動かす: 感情と動きの語で変形する。「壊れた」と歌った瞬間に砕ける
//! 4. 構図: 人称で配置を変える (僕 = 中央、君 = 奥、僕ら = 2 つが寄り添って繋がる)
//! 5. ホログラム色収差ゴースト残像: ビートやスネアに同期してシアン/マゼンタの薄い残像を重ねる
//! 6. ベクターサイバー HUD: 四隅の照準ブラケット・先読みセクションタイムライン・4 拍ステップ LED

use crate::visual::Globals;
use crate::wire_shapes::{Poly, Rng, ShapeEnv, V3, compose, generate, v3};
use bytemuck::{Pod, Zeroable};
use lucid_core::VisualScore;
use lucid_core::lyrics::lexicon::{Action, Emotion, Person};
use lucid_core::score::{CueKind, SectionKind, WireScene, WireShape};

/// GPU に送る線分 1 本 (画面座標 -1..1)。
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Seg {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub color: [f32; 4],
    /// 太さ (px), 光のにじみ, HUD フラグ (>0.5 で歌詞帯の減光とグリッチを免除), 未使用
    pub params: [f32; 4],
}

const MAX_SEGS: usize = 32_000;
const TRANSITION: f64 = 0.8;

pub struct WireLayer {
    pub segs: Vec<Seg>,
    /// 前景の型に合わせて組み替えた線分 (星座・HUD のみ)。毎フレーム再利用する。
    alt: Vec<Seg>,
}

/// 線分を前景の型に合わせて組み替える方法。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SegMode {
    /// ワイヤーそのまま
    Wire,
    /// 星座: 頂点を星として光らせ、辺は細く暗い線にする
    Constellation,
    /// ワイヤーを使わない前景 (光の帯・前ボケ・万華鏡) やオフ: HUD だけ残す
    HudOnly,
}

/// 感情ごとの動きの質。
struct Style {
    rot_speed: f32,
    jitter: f32,
    tremble: f32,
    droop: f32,
    width: f32,
    tint: [f32; 3],
    tint_amt: f32,
    sat: f32,
    pulse: f32,
}

fn style(e: Emotion) -> Style {
    let base = Style { rot_speed: 0.24, jitter: 0.0, tremble: 0.0, droop: 0.0, width: 1.0, tint: [1.0; 3], tint_amt: 0.0, sat: 1.0, pulse: 0.05 };
    match e {
        Emotion::Joy => Style { rot_speed: 0.36, width: 1.05, pulse: 0.085, ..base },
        Emotion::Sadness => Style { rot_speed: 0.10, droop: 0.09, width: 0.88, sat: 0.56, tint: [0.35, 0.65, 1.0], tint_amt: 0.28, pulse: 0.025, ..base },
        // 怒りは輪郭を壊さず鋭い高周波振動＋クリムゾン発光で表現する
        Emotion::Anger => Style { rot_speed: 0.52, jitter: 0.009, width: 1.12, tint: [1.0, 0.18, 0.20], tint_amt: 0.42, pulse: 0.08, ..base },
        Emotion::Fear => Style { rot_speed: 0.18, tremble: 0.008, width: 0.92, tint: [0.65, 0.3, 1.0], tint_amt: 0.34, sat: 0.86, ..base },
        Emotion::Love => Style { rot_speed: 0.18, width: 1.02, tint: [1.0, 0.28, 0.62], tint_amt: 0.38, pulse: 0.075, ..base },
        Emotion::Calm => Style { rot_speed: 0.10, width: 0.90, pulse: 0.025, ..base },
        Emotion::Hope => Style { rot_speed: 0.22, tint: [1.0, 0.82, 0.32], tint_amt: 0.28, ..base },
        Emotion::Neutral => base,
    }
}

/// 形の特性に応じたモーションプロファイル。
/// - `Kinetic`: ドーナツ (Torus)・トンネル・らせん・電脳コアなど、全周高速回転で立体感と快感が増す幾何形状
/// - `Iconic`: ハート・街並み・花・刃・時計・月・雨など、正面シルエットを保つことで「何を描いているか」が一目で伝わる具象形状
#[derive(Clone, Copy, PartialEq, Eq)]
enum MotionKind {
    Kinetic,
    Iconic,
}

fn motion_kind(shape: WireShape, sketched: bool) -> MotionKind {
    if sketched {
        return MotionKind::Iconic;
    }
    match shape {
        WireShape::Torus
        | WireShape::Tunnel
        | WireShape::Helix
        | WireShape::Knot
        | WireShape::Cyber
        | WireShape::Burst
        | WireShape::Prism
        | WireShape::Spikes
        | WireShape::Cage
        | WireShape::Star
        | WireShape::Snowflake
        | WireShape::Sun => MotionKind::Kinetic,
        WireShape::Heart
        | WireShape::Flower
        | WireShape::City
        | WireShape::Blade
        | WireShape::Clockwork
        | WireShape::Moon
        | WireShape::Tear
        | WireShape::Flame
        | WireShape::Constellation
        | WireShape::Rain
        | WireShape::Waves
        | WireShape::Wind
        | WireShape::Curtain => MotionKind::Iconic,
    }
}

/// 場面の描画に必要な、今の音と時間の状態。
pub struct Frame<'a> {
    pub song_t: f64,
    pub vt: f32,
    pub g: &'a Globals,
    pub aspect: f32,
    pub spectrum: &'a [f32; 64],
    pub wire_alpha: f32,
    pub show_hud_frame: bool,
    /// 動きの激しさ倍率 (Calm=0.58 / Balanced=1.0 / Dynamic=1.42)
    pub motion_scale: f32,
    /// NDC 座標オフセット ([0.0, 0.0] が画面中央。DECK モードではライブ窓の中心へ移す)
    pub view_offset: [f32; 2],
    /// 投影スケール (1.0 が標準。DECK モードでは窓に収まるよう縮小)
    pub view_scale: f32,
}

impl WireLayer {
    pub fn new() -> Self {
        Self { segs: Vec::with_capacity(12_000), alt: Vec::with_capacity(12_000) }
    }

    /// 前景の型に合わせた描画用の線分を返す。
    pub fn segs_for(&mut self, mode: SegMode, t: f32) -> &[Seg] {
        match mode {
            SegMode::Wire => &self.segs,
            SegMode::HudOnly => {
                self.alt.clear();
                self.alt.extend(self.segs.iter().filter(|s| is_hud(s)).copied());
                &self.alt
            }
            SegMode::Constellation => {
                constellation_into(&self.segs, t, &mut self.alt);
                &self.alt
            }
        }
    }

    pub fn update(&mut self, score: Option<&VisualScore>, f: &Frame) {
        self.segs.clear();

        if f.wire_alpha > 0.01 {
            match score {
                None => {
                    let idle = WireScene {
                        start: 0.0,
                        end: 1e9,
                        shape: WireShape::Cyber,
                        emotion: Emotion::Calm,
                        actions: vec![],
                        person: None,
                        intensity: 0.5,
                        seed: 7,
                        line: None,
                        events: vec![],
                        sketch: vec![],
                    };
                    self.draw(&idle, 1.0, 0.0, f);
                }
                Some(score) => {
                    let scenes = &score.direction.wire;
                    if let Some(i) = score.wire_at(f.song_t) {
                        let sc = &scenes[i];
                        let age = f.song_t - sc.start;
                        if age < TRANSITION && i > 0 {
                            self.draw(&scenes[i - 1], 1.0, (age / TRANSITION) as f32, f);
                        }
                        let reveal = reveal(score, sc, f.song_t);
                        self.draw(sc, reveal, 0.0, f);
                    }
                }
            }
        }

        // サイバーパンク・ベクター HUD (四隅ブラケット + 先読みセクションタイムライン + 4 拍 LED)
        if f.show_hud_frame {
            self.draw_cyber_hud(score, f);
        }
    }

    /// 1 場面を描く。`reveal` は描き進み (0..1)、`dissolve` は消えていく度合い (0..1)。
    fn draw(&mut self, sc: &WireScene, reveal: f32, dissolve: f32, f: &Frame) {
        let g = f.g;
        let (energy, high) = (g.energy[0], g.energy[3]);
        let (beat_pulse, beat_phase, down) = (g.beat[1], g.beat[0], g.beat[3]);
        let (build, drop) = (g.feel[2], g.feel[3]);
        let vocal = g.cyber[2];
        let tension = g.cyber[3];
        let pitch = g.pulse[0];
        let mod_pulse = g.pulse[1];
        let snare = g.pulse[2];
        let kick = g.pulse[3];
        let t = f.vt;
        let ms = f.motion_scale.clamp(0.35, 1.6);
        let st = style(sc.emotion);
        let has = |a: Action| sc.actions.contains(&a);
        let dur = (sc.end - sc.start).max(0.1);
        let age = (f.song_t - sc.start).max(0.0);
        let life = (age / dur).clamp(0.0, 1.0) as f32;

        let sketched = !sc.sketch.is_empty();
        let kind = motion_kind(sc.shape, sketched);
        let is_iconic = kind == MotionKind::Iconic;
        // 具象形状は内部アニメーションの揺れも穏やかにしてシルエットを明瞭にする
        let env_t = if is_iconic { t * (0.68 + 0.22 * ms) } else { t * (0.85 + 0.15 * ms) };
        let env = ShapeEnv { t: env_t, energy, low: g.energy[1], beat: beat_pulse.max(kick), spectrum: f.spectrum };
        let polys = if sketched { compose(&sc.sketch, sc.seed, &env, life) } else { generate(sc.shape, sc.seed, &env) };

        // ── 形状プロファイル別の回転・姿勢制御 ──
        // Kinetic (ドーナツ・トンネル・らせん・電脳コア等): 音楽の盛り上がりに乗って高速回転する快感を維持
        // Iconic  (ハート・街・花・刃・時計等): 正面を基準に優雅に見せ、裏返りや乱回転で形が潰れるのを防ぐ
        let (yaw, mut pitch_ang, mut roll) = match kind {
            MotionKind::Kinetic => {
                let mut rot_speed = st.rot_speed
                    * if has(Action::Spin) { 2.4 } else { 1.0 }
                    * if has(Action::Run) { 1.55 } else { 1.0 };
                // ドーナツ (Torus)・トンネル・らせんはサビ/溜めで勢いよく回すと特に映える
                let torus_boost = if matches!(sc.shape, WireShape::Torus | WireShape::Tunnel | WireShape::Helix) { 1.35 } else { 1.0 };
                rot_speed = ((rot_speed + build * 1.45 + tension * 0.42 + drop * 0.65) * torus_boost * ms).min(3.8);
                let seed_angle = (sc.seed % 628) as f32 / 100.0;
                let y = seed_angle + t * rot_speed + 0.10 * down * ms;
                let p = 0.26 + 0.08 * (t * 0.37).sin();
                (y, p, 0.0)
            }
            MotionKind::Iconic => {
                // 正面 ±9° の自然な角度を基準に、ゆっくり左右 ±22° の立体パンで見せる
                let base_off = ((sc.seed % 200) as f32 / 100.0 - 1.0) * 0.16;
                let pan_amp = if sketched { 0.20 } else { 0.34 } * (0.75 + 0.25 * ms);
                let pan_freq = (st.rot_speed * 1.65 + tension * 0.22 + if has(Action::Spin) { 0.35 } else { 0.0 }).min(1.15);
                let y = base_off + pan_amp * (t * pan_freq).sin() + 0.035 * down * ms;
                let p = 0.09 + 0.04 * (t * 0.33).sin();
                // 刃・時計・花など「回る」語がある具象形は裏返さずわずかなロール傾斜でスピード感を出す
                let r = if has(Action::Spin) && !sketched {
                    0.18 * (t * 1.6 * ms).sin()
                } else {
                    0.0
                };
                (y, p, r)
            }
        };

        // 歌詞 (画面下寄り) と重なりすぎないよう少し上に置き、主旋律ピッチでわずかに浮き沈みさせる
        let mut offset = v3(0.0, 0.20 + (pitch - 0.5) * 0.055 * ms, 0.0);
        let beat_bump = st.pulse * (beat_pulse + 0.32 * kick) * (0.45 + 0.55 * sc.intensity) * ms;
        let cue_bump = if is_iconic {
            0.16 * drop + 0.12 * mod_pulse - 0.14 * build
        } else {
            0.24 * drop + 0.18 * mod_pulse - 0.18 * build
        };
        let mut scale = (1.0 + beat_bump + cue_bump).clamp(0.76, 1.32);
        let ease = |x: f32| 1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3);

        if has(Action::Bloom) {
            scale *= 0.42 + 0.58 * ease(reveal);
        }
        let move_k = if sketched { 0.22 } else if is_iconic { 0.58 } else { 0.85 } * ms;
        if has(Action::Rise) {
            offset.y += move_k * (0.36 * ease(life) - 0.16);
        }
        if has(Action::Fall) {
            offset.y -= move_k * (0.34 * ease(life) - 0.12);
            pitch_ang += move_k * 0.14 * life;
        }
        if has(Action::Fly) {
            offset.y += move_k * 0.10 * (t * 0.85).sin();
            offset.z += move_k * 0.24 * (t * 0.55).sin();
        }
        if has(Action::Dance) {
            offset.y += 0.09 * ms * (beat_phase * std::f32::consts::PI).sin().abs();
            roll += 0.08 * ms * (beat_phase * std::f32::consts::TAU).sin();
        }
        if has(Action::Sway) {
            roll += 0.14 * ms * (t * 1.15).sin();
        }
        if sc.emotion == Emotion::Hope {
            offset.y += 0.11 * life;
        }
        let shout_ev = sc.events.iter().filter(|(et, a)| *a == Action::Shout && f.song_t >= *et).map(|(et, _)| f.song_t - et).fold(f64::MAX, f64::min);
        if has(Action::Shout) {
            let k = if shout_ev < f64::MAX { (-(shout_ev as f32) * 4.5).exp() } else { down };
            scale *= 1.0 + (if is_iconic { 0.16 } else { 0.24 }) * k * ms;
        }
        let break_age = sc.events.iter().find(|(_, a)| *a == Action::Break).map(|(et, _)| (f.song_t - et) as f32).filter(|a| *a >= 0.0);
        let shine = if has(Action::Shine) { 0.42 + 0.28 * (t * 7.0).sin().abs() } else { 0.0 };
        let fade = if has(Action::Fade) { 1.0 - 0.65 * life } else { 1.0 };

        let copies: Vec<(V3, f32)> = match sc.person {
            _ if sketched => vec![(v3(0.0, 0.0, 0.0), 1.0)],
            Some(Person::Me) => vec![(v3(0.0, 0.0, 0.0), 0.84)],
            Some(Person::You) => vec![(v3(0.42, 0.04, -0.75), 0.86)],
            Some(Person::Us) => {
                let a = t * 0.42;
                let d = 0.58 + 0.06 * (t * 0.7).sin();
                vec![(v3(-d, 0.06 * a.sin(), 0.22 * a.sin()), 0.60), (v3(d, -0.06 * a.sin(), -0.22 * a.sin()), 0.60)]
            }
            None => vec![(v3(0.0, 0.0, 0.0), 1.0)],
        };

        let total_pts: usize = polys.iter().map(|p| p.pts.len().saturating_sub(1)).sum::<usize>().max(1);
        let reveal_segs = reveal * total_pts as f32;
        let alpha_base = (1.0 - dissolve).powf(1.5) * fade * f.wire_alpha;
        // 輪郭が白飛びで潰れないよう、細くシャープなレーザー芯＋上限クランプ
        let width_base = (1.28 * st.width * (1.0 + 0.35 * sc.intensity) * (1.0 + 0.30 * energy + 0.18 * vocal)).clamp(0.85, 2.55);
        let glow = (0.52 + 0.45 * energy + shine * 0.75 + 0.45 * drop + 0.25 * vocal).clamp(0.35, 1.60);
        let bright = ((0.66 + 0.58 * energy + 0.32 * sc.intensity + 0.25 * high + 0.22 * vocal) * (1.0 + shine * 0.32)).clamp(0.55, 1.85);
        let main = tint(&st, rgb(g.col_main));
        let accent = tint(&st, rgb(g.col_accent));
        let mut jrng = Rng::new((t * 24.0) as u32 ^ sc.seed);

        // ホログラム残像: 通常時はオフで輪郭を鮮明に保ち、強いスネア/ドロップ/転調の一瞬だけキレよく走らせる
        let ghost_trig = (snare * 0.85).max(drop * 1.1).max(mod_pulse * 1.2);
        let ghost_amp = if ghost_trig > 0.32 {
            (ghost_trig - 0.32) * (if is_iconic { 0.015 } else { 0.024 }) * g.fx[1].min(1.4) * ms
        } else {
            0.0
        };
        let emit_ghost = ghost_amp > 0.004 && dissolve < 0.01;

        let transform = |p: V3, poly_i: usize, poly_c: V3, copy: (V3, f32), jrng: &mut Rng| -> Option<(f32, f32, f32)> {
            let mut p = p;
            if st.droop > 0.0 {
                p.y -= st.droop * (p.x * p.x + p.z * p.z);
            }
            if st.jitter > 0.0 {
                // 全頂点をランダム破壊せず、ポリライン単位の鋭い振動 + 微細ジッターで輪郭を守る
                let j = st.jitter * (0.7 + 0.6 * energy) * ms;
                let wave = (t * 36.0 + poly_i as f32 * 2.3).sin();
                p.x += wave * j + jrng.range(-j * 0.35, j * 0.35);
                p.y += (t * 41.0 + poly_i as f32 * 1.7).cos() * j * 0.8;
            }
            if st.tremble > 0.0 {
                let tr = st.tremble * ms;
                p.x += tr * (t * 38.0 + p.y * 6.0).sin();
                p.y += tr * (t * 43.0 + p.x * 5.0).sin();
            }
            if let Some(ba) = break_age {
                let dir = poly_c.norm();
                let spin = (poly_i as f32 * 1.7).sin() * ba * 1.5;
                p = v3(p.x - poly_c.x, p.y - poly_c.y, p.z - poly_c.z).rot_z(spin).add(poly_c).add(dir.scale(ba * 0.65)).add(v3(0.0, -0.32 * ba * ba, 0.0));
            }
            if dissolve > 0.0 {
                p = p.add(p.norm().scale(dissolve * 0.55));
            }
            let p = p.scale(scale * copy.1).rot_z(roll).rot_y(yaw).rot_x(pitch_ang).add(offset).add(copy.0);
            let z = p.z + 3.2;
            if z < 0.3 {
                return None;
            }
            let fl = 2.3;
            Some((
                p.x * fl / z / f.aspect * f.view_scale + f.view_offset[0],
                p.y * fl / z * f.view_scale + f.view_offset[1],
                z,
            ))
        };

        let break_alpha = break_age.map(|a| 0.16 + 0.84 * (-a * 0.7).exp()).unwrap_or(1.0);
        let mut copy_pts: Vec<Vec<(f32, f32, f32)>> = Vec::new();
        for (ci, &copy) in copies.iter().enumerate() {
            let mut seg_i = 0usize;
            let mut sample_pts = Vec::new();
            for (pi, poly) in polys.iter().enumerate() {
                let c = centroid(poly);
                let pts: Vec<Option<(f32, f32, f32)>> = poly.pts.iter().map(|&p| transform(p, pi, c, copy, &mut jrng)).collect();
                for (k, w) in pts.windows(2).enumerate() {
                    let idx = seg_i + k;
                    if idx as f32 >= reveal_segs {
                        break;
                    }
                    let (Some(a), Some(b)) = (w[0], w[1]) else { continue };
                    let tip = ((reveal_segs - idx as f32) / (0.04 * total_pts as f32 + 2.0)).clamp(0.0, 1.0);
                    let tip_boost = if reveal < 0.999 { 1.0 + 1.6 * (1.0 - tip) } else { 1.0 };
                    let frac = (reveal_segs - idx as f32).clamp(0.0, 1.0);
                    let bx = a.0 + (b.0 - a.0) * frac;
                    let by = a.1 + (b.1 - a.1) * frac;
                    let depth = ((5.0 - a.2) / 3.0).clamp(0.25, 1.0);
                    let u = (poly.u + 0.15 * ci as f32) % 1.0;
                    let col = mix3(main, accent, u);
                    let kk = bright * tip_boost * depth;
                    let alpha = alpha_base * break_alpha * depth;
                    let pw = width_base * (3.2 / a.2);
                    self.push(Seg {
                        a: [a.0, a.1],
                        b: [bx, by],
                        color: [col[0] * kk, col[1] * kk, col[2] * kk, alpha],
                        params: [pw, glow, 0.0, 0.0],
                    });
                    // ホログラム残像: 間引いてアクセント色の薄いエコーを添える
                    if emit_ghost && (idx & 1) == 0 {
                        let gx = ghost_amp;
                        let gy = ghost_amp * 0.35;
                        self.push(Seg {
                            a: [a.0 + gx, a.1 + gy],
                            b: [bx + gx, by + gy],
                            color: [accent[0] * kk * 0.65, accent[1] * kk * 0.65, accent[2] * kk * 0.65, alpha * 0.32],
                            params: [pw * 0.75, glow * 0.8, 0.0, 0.0],
                        });
                    }
                }
                if pi % 3 == 0 {
                    sample_pts.extend(pts.iter().step_by(6).flatten().copied());
                }
                seg_i += poly.pts.len().saturating_sub(1);
            }
            copy_pts.push(sample_pts);
        }

        if has(Action::Connect) && reveal > 0.3 {
            let a_ = alpha_base * 0.38 * ((reveal - 0.3) / 0.4).clamp(0.0, 1.0);
            let col = mix3(main, accent, 0.5);
            if copy_pts.len() == 2 {
                for (p, q) in copy_pts[0].iter().zip(&copy_pts[1]).step_by(2) {
                    self.push(Seg { a: [p.0, p.1], b: [q.0, q.1], color: [col[0], col[1], col[2], a_], params: [0.85, 0.45, 0.0, 0.0] });
                }
            } else if let Some(c) = transform(v3(0.0, 0.0, 0.0), 0, v3(0.0, 0.0, 0.0), copies[0], &mut jrng) {
                for p in copy_pts[0].iter().step_by(3) {
                    self.push(Seg { a: [c.0, c.1], b: [p.0, p.1], color: [col[0], col[1], col[2], a_ * 0.6], params: [0.75, 0.35, 0.0, 0.0] });
                }
            }
        }
    }

    /// サイバーパンク風のベクター HUD オーバーレイ (四隅ブラケット・先読みタイムライン・拍ステップ LED)。
    fn draw_cyber_hud(&mut self, score: Option<&VisualScore>, f: &Frame) {
        let g = f.g;
        let main = rgb(g.col_main);
        let accent = rgb(g.col_accent);
        let beat = g.beat[1];
        let down = g.beat[3];
        let bar_phase = g.beat[2];
        let fade = g.misc[0];
        let asp = f.aspect.max(0.5);

        let mut hud_line = |a: [f32; 2], b: [f32; 2], col: [f32; 3], alpha: f32, w: f32, glow: f32| {
            self.push(Seg { a, b, color: [col[0], col[1], col[2], alpha * fade], params: [w, glow, 1.0, 0.0] });
        };

        // 1. 四隅のサイバー照準ブラケット (拍でわずかに光る)
        let pad_x = 0.035 / asp;
        let pad_y = 0.045;
        let len_x = 0.055 / asp;
        let len_y = 0.075;
        let br_a = 0.32 + 0.25 * beat;
        for sx in [-1.0f32, 1.0] {
            for sy in [-1.0f32, 1.0] {
                let cx = sx * (1.0 - pad_x);
                let cy = sy * (1.0 - pad_y);
                hud_line([cx, cy], [cx - sx * len_x, cy], main, br_a, 1.3, 0.5);
                hud_line([cx, cy], [cx, cy - sy * len_y], main, br_a, 1.3, 0.5);
            }
        }

        let Some(score) = score else { return };
        let dur = score.music.duration.max(0.1);

        // 2. 右上の拍ステップ LED インジケーター (ブラケット内側に整列、3/4 なら 3 個・4/4 なら 4 個)
        let bpb = (score.music.beats_per_bar as usize).clamp(3, 4);
        let cur_beat = ((bar_phase * bpb as f32).floor() as usize) % bpb;
        let step_w = 0.038 / asp;
        let start_x = 0.935 - bpb as f32 * step_w;
        for b in 0..bpb {
            let x0 = start_x + b as f32 * step_w;
            let x1 = x0 + 0.024 / asp;
            let y = 0.90;
            let active = b == cur_beat;
            let col = if b == 0 { accent } else { main };
            let a = if active { 0.88 + 0.12 * down } else { 0.22 };
            let w = if active { 3.2 } else { 1.6 };
            hud_line([x0, y], [x1, y], col, a, w, if active { 0.9 } else { 0.2 });
        }

        // 3. 画面下端の「先読みセクション・タイムラインバー」
        let left = -0.88f32;
        let right = 0.88f32;
        let span = right - left;
        let y = -0.935f32;
        let tx = |t_sec: f64| left + span * (t_sec / dur).clamp(0.0, 1.0) as f32;

        // 下地レール
        hud_line([left, y], [right, y], main, 0.18, 1.0, 0.2);

        // 解析済みセクションごとに色分けして発光表示 (サビ = アクセント, 溜め = 高輝度ミックス)
        for s in &score.music.sections {
            let x0 = tx(s.start);
            let x1 = tx(s.end) - 0.004;
            if x1 <= x0 {
                continue;
            }
            let (col, alpha, w) = match s.kind {
                SectionKind::Climax | SectionKind::Chorus => (accent, 0.65, 2.8),
                SectionKind::Build => (mix3(main, accent, 0.6), 0.55, 2.2),
                SectionKind::Break => (main, 0.22, 1.2),
                _ => (main, 0.36, 1.6),
            };
            hud_line([x0, y], [x1, y], col, alpha, w, 0.45);
        }

        // Drop / Modulation の先読みマーカー (縦ティック)
        for c in &score.direction.cues {
            let x = tx(c.start);
            match c.kind {
                CueKind::Drop => {
                    hud_line([x, y - 0.014], [x, y + 0.018], accent, 0.8, 1.6, 0.7);
                }
                CueKind::Modulation => {
                    hud_line([x, y - 0.018], [x, y + 0.022], [1.0, 0.9, 0.4], 0.95, 2.0, 0.9);
                }
                _ => {}
            }
        }

        // 再生済み進捗ライン + 白熱プレイヘッド針
        let cur_x = tx(f.song_t);
        hud_line([left, y], [cur_x, y], [1.0, 1.0, 1.0], 0.75, 2.2, 0.6);
        hud_line([cur_x, y - 0.022], [cur_x, y + 0.022], [1.0, 1.0, 1.0], 0.98, 2.6, 1.1);
    }

    fn push(&mut self, s: Seg) {
        if self.segs.len() < MAX_SEGS {
            self.segs.push(s);
        }
    }
}

/// 行の描き進み (0..1)。単語タイミングがあれば歌った量に、無ければ時間に比例させる。
fn reveal(score: &VisualScore, sc: &WireScene, t: f64) -> f32 {
    let dur = (sc.end - sc.start).max(0.1);
    let by_time = |span: f64| (((t - sc.start) / span).clamp(0.0, 1.0)) as f32;
    let Some(li) = sc.line else {
        return by_time(dur.min(2.5));
    };
    let Some(line) = score.lyrics.as_ref().and_then(|l| l.lines.get(li)) else { return 1.0 };
    if line.words.is_empty() {
        let p = by_time((line.end - line.start).max(0.5) * 0.8);
        return 1.0 - (1.0 - p).powi(2);
    }
    let n = line.words.len() as f32;
    let mut sung = 0.0;
    for (k, w) in line.words.iter().enumerate() {
        if t < w.t {
            break;
        }
        let wend = line.words.get(k + 1).map(|x| x.t).unwrap_or(line.end.min(w.t + 1.5));
        sung = k as f32 + (((t - w.t) / (wend - w.t).max(0.05)).clamp(0.0, 1.0)) as f32;
    }
    (sung / n).clamp(0.0, 1.0)
}

fn centroid(p: &Poly) -> V3 {
    let n = p.pts.len().max(1) as f32;
    p.pts.iter().fold(v3(0.0, 0.0, 0.0), |a, &b| a.add(b)).scale(1.0 / n)
}

fn rgb(c: [f32; 4]) -> [f32; 3] {
    [c[0], c[1], c[2]]
}

fn mix3(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}

/// 感情の色味を混ぜ、彩度を調整する。暗い配色でも線が見えるよう最低限の明るさを持たせる。
fn tint(st: &Style, c: [f32; 3]) -> [f32; 3] {
    let c = mix3(c, [c[0] * st.tint[0], c[1] * st.tint[1], c[2] * st.tint[2]].map(|v| v * 1.6), st.tint_amt);
    let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let c = mix3([l; 3], c, st.sat);
    let m = c[0].max(c[1]).max(c[2]).max(1e-3);
    let lift = (0.62 / m).max(1.0);
    c.map(|v| (v * lift).min(1.6))
}

fn is_hud(s: &Seg) -> bool {
    s.params[2] > 0.5
}

/// 星座への変形。辺は細く淡い線、始点は瞬く星 (短く太い線分) にする。
/// 同じ頂点を何度も光らせないよう、量子化した座標で重複を除く。
fn constellation_into(src: &[Seg], t: f32, out: &mut Vec<Seg>) {
    out.clear();
    let mut seen = std::collections::HashSet::with_capacity(src.len());
    for s in src {
        if is_hud(s) {
            out.push(*s);
            continue;
        }
        let mut line = *s;
        line.params[0] *= 0.35;
        line.color[3] *= 0.28;
        out.push(line);
        for p in [s.a, s.b] {
            let key = ((p[0] * 160.0) as i32, (p[1] * 160.0) as i32);
            if !seen.insert(key) {
                continue;
            }
            let h = (key.0.wrapping_mul(73_856_093) ^ key.1.wrapping_mul(19_349_663)) as u32;
            let ph = (h % 1000) as f32 / 1000.0 * std::f32::consts::TAU;
            let tw = 0.55 + 0.45 * (t * (1.3 + (h % 7) as f32 * 0.25) + ph).sin();
            let d = 0.0016;
            let mut star = *s;
            star.a = [p[0] - d, p[1]];
            star.b = [p[0] + d, p[1]];
            star.params[0] = (s.params[0] * 2.6).max(2.5);
            star.params[1] = s.params[1] * 1.6 + 0.4;
            star.color = [s.color[0] * 0.6 + 0.4, s.color[1] * 0.6 + 0.4, s.color[2] * 0.6 + 0.4, s.color[3] * tw];
            out.push(star);
        }
    }
    out.truncate(MAX_SEGS);
}
