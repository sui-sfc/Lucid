//! 情景レイヤーの更新と、シーンごとの見え方の既定値。

use super::*;

impl VisualState {
    /// 情景レイヤーの値を更新する (再生位置 t の Visual Score から)。
    pub(super) fn update_scene(&mut self, score: Option<&VisualScore>, t: f64, dt: f32, aspect: f32, build: f32, playing: bool) {
        let mut set = self.scene_settings;
        // SCAN CITY モードでは情景の設定によらずスキャン都市を出す
        if self.mode == VisualMode::ScanCity {
            set.enabled = true;
            set.fixed = Some(SceneId::ScanCity);
            set.scene_intensity = set.scene_intensity.max(0.8);
            // 抽象背景も重ねない
            set.abstract_intensity = 0.0;
        }
        let mix = score.and_then(|sc| semantics::mix_at(&sc.direction.scenes, t));
        let mix = match (set.fixed, mix) {
            (Some(f), Some(m)) => {
                // 固定シーン: 曲のパラメータ (雨の強さ等) は引き継ぐ
                let env = if m.k < 0.5 { m.env_a } else { m.env_b };
                Some(semantics::SceneMix { a: f, b: f, k: 0.0, env_a: env, env_b: env, ..m })
            }
            (Some(f), None) => Some(semantics::SceneMix {
                a: f,
                b: f,
                k: 0.0,
                env_a: SceneEnv::default(),
                env_b: SceneEnv::default(),
                seed_a: 0x5EED,
                seed_b: 0x5EED,
                abstract_mix: 0.35,
                camera: semantics::Camera { movement: semantics::CameraMove::Drift, intensity: 0.3 },
                ring_a: RingStyle::Spectrum,
                ring_b: RingStyle::Spectrum,
                ring_k: 0.0,
                foreground: ForegroundStyle::Wire,
            }),
            (None, m) => m,
        };
        let visible = mix.is_some_and(|m| !(m.a == SceneId::AbstractVoid && m.b == SceneId::AbstractVoid));
        let target = if set.enabled && visible { 1.0 } else { 0.0 };
        self.scene_presence += (target - self.scene_presence) * (1.0 - (-dt / 0.8).exp());
        if self.scene_presence < 0.002 && target == 0.0 {
            self.scene_presence = 0.0;
        }
        // SCAN CITY は情景だけを見せるモードなので、曲の頭から情景を出しきる
        // (0 から溶け込ませると、その間は抽象背景 (他のモードの波形・粒子・格子) が透けて見える)
        if self.mode == VisualMode::ScanCity && target == 1.0 {
            self.scene_presence = 1.0;
        }
        if playing {
            self.scene_cam_time += dt * (1.0 + 2.5 * build) * (0.3 + 1.2 * self.scene_settings.camera_movement);
        }
        // 背景のサイバー都市は「都市」の情景か、情景を使わないときだけ出す
        let city_target = match mix {
            _ if !set.enabled => 1.0,
            None => 1.0,
            Some(m) => {
                let c = |id: SceneId| if id == SceneId::RainyCity { 1.0 } else { 0.0 };
                c(m.a) + (c(m.b) - c(m.a)) * m.k
            }
        };
        self.city_vis += (city_target - self.city_vis) * (1.0 - (-dt / 0.8).exp());
        let Some(m) = mix else {
            self.current_scene = None;
            self.scene.misc = [1.0, 0.0, self.scene_cam_time, 0.0];
            self.scene.atmo = [0.0, -1.0, self.city_vis, 0.0];
            self.scene.fog_col = [0.0; 4];
            self.scene.grade = [0.0, set.saturation, 1.0, 0.0];
            return;
        };
        self.current_scene = Some(if m.k < 0.5 { m.a } else { m.b });
        let pres = self.scene_presence;
        let (sa, sb) = (seed01(m.seed_a), seed01(m.seed_b));
        let la = scene_look(m.a, sa, m.env_a, aspect);
        let lb = scene_look(m.b, sb, m.env_b, aspect);
        let k = m.k;
        let lk = |x: f32, y: f32| x + (y - x) * k;
        // 曲の感情で彩度を少し動かす (悲しいほど落ち着いた色に)
        let emo = score.and_then(|sc| sc.scene_at(t)).map(|e| e.emotion).unwrap_or_default();
        let sat_emo = 1.0 - 0.15 * emo.sadness + 0.1 * emo.joy + 0.05 * emo.love;
        let neutral = [0.0, 1.0, 1.0, 0.0];
        let mut grade = lerp4(neutral, lerp4(la.grade, lb.grade, k), pres);
        grade[1] *= (1.0 + (sat_emo - 1.0) * pres) * set.saturation;
        let cam_k = set.camera_movement.clamp(0.0, 1.0);

        let abstract_mix = if self.mode == VisualMode::ScanCity { 0.0 } else { (m.abstract_mix * set.abstract_intensity + 0.25 * build).clamp(0.0, 1.0) };
        let keep = 1.0 + (abstract_mix - 1.0) * pres;
        let strength = pres * set.scene_intensity.clamp(0.0, 1.5);
        self.scene = SceneUniform {
            ids: [m.a.shader_id(), m.b.shader_id(), k, pres],
            env_a: m.env_a.to_array(),
            env_b: m.env_b.to_array(),
            seeds: [sa, sb, if cam_k > 0.01 { m.camera.movement.shader_id() } else { 0.0 }, m.camera.intensity * cam_k * 1.6],
            light_a: la.light,
            light_b: lb.light,
            grade,
            misc: [keep, strength, self.scene_cam_time, set.film_grain * pres],
            atmo: [lk(la.rays, lb.rays) * strength, lk(la.fog_height, lb.fog_height), self.city_vis, 0.0],
            fog_col: [lk(la.fog[0], lb.fog[0]), lk(la.fog[1], lb.fog[1]), lk(la.fog[2], lb.fog[2]), lk(la.fog_amount, lb.fog_amount) * strength],
            ring: self.scene.ring,
            fg: self.scene.fg,
            melody: self.scene.melody,
            hist: self.scene.hist,
            drops: self.scene.drops,
            calm: [0.0; 4],
        };
    }

}

/// シーンごとの見え方の既定値 (光源・光芒・色調・霧)。
pub(super) struct SceneLook {
    light: [f32; 4],
    rays: f32,
    grade: [f32; 4],
    fog: [f32; 3],
    fog_amount: f32,
    fog_height: f32,
}

pub(super) fn scene_look(scene: SceneId, seed: f32, env: SceneEnv, aspect: f32) -> SceneLook {
    let lw = 0.6 + 0.4 * env.light;
    let fr = |k: f32| (seed * k).fract();
    match scene {
        SceneId::RainyCity => SceneLook {
            light: [0.0, 0.35, 0.0, 0.0],
            rays: 0.12,
            grade: [-0.35, 1.05, 1.05, 0.02],
            fog: [0.09, 0.09, 0.13],
            fog_amount: 0.3 * env.fog,
            fog_height: -0.35,
        },
        SceneId::DeepOcean => SceneLook {
            light: [(fr(1.0) - 0.5) * aspect * 0.8, 1.25, 0.0, lw],
            rays: 0.9,
            grade: [-0.6, 0.95, 1.0, 0.04],
            fog: [0.015, 0.09, 0.12],
            fog_amount: 0.4 * env.fog,
            fog_height: -0.2,
        },
        SceneId::NightSky => SceneLook {
            light: [(fr(1.0) * 1.6 - 0.8) * aspect * 0.7, 0.42 + 0.25 * fr(7.0), 0.085, lw],
            rays: 0.35,
            grade: [-0.4, 0.95, 1.08, 0.01],
            fog: [0.04, 0.045, 0.08],
            fog_amount: 0.15 * env.fog,
            fog_height: -0.6,
        },
        SceneId::Forest => SceneLook {
            light: [(-0.55 + 0.4 * fr(1.0)) * aspect, 1.1, 0.0, lw],
            rays: 0.95,
            grade: [0.1, 1.0, 1.0, 0.03],
            fog: [0.12, 0.2, 0.14],
            fog_amount: 0.3 * env.fog,
            fog_height: -0.3,
        },
        SceneId::Mountain => SceneLook {
            light: [(fr(1.0) - 0.5) * 0.8 * aspect, 0.05 + 0.1 * fr(3.0), 0.11, lw],
            rays: 0.75,
            grade: [0.25, 1.0, 1.04, 0.02],
            fog: [0.16, 0.15, 0.2],
            fog_amount: 0.18 * env.fog,
            fog_height: -0.4,
        },
        SceneId::Sunset => SceneLook {
            light: [(fr(1.0) - 0.5) * 0.6 * aspect, -0.08, 0.16, lw],
            rays: 0.9,
            grade: [0.7, 1.12, 1.05, 0.02],
            fog: [0.4, 0.22, 0.2],
            fog_amount: 0.22 * env.fog,
            fog_height: -0.3,
        },
        SceneId::ScanCity => SceneLook {
            light: [0.0, 0.0, 0.0, 0.0],
            rays: 0.0,
            grade: [-0.25, 0.9, 1.08, 0.0],
            fog: [0.02, 0.025, 0.035],
            fog_amount: 0.0,
            fog_height: -1.0,
        },
        SceneId::AbstractVoid => SceneLook {
            light: [0.0, 0.0, 0.0, 0.0],
            rays: 0.0,
            grade: [0.0, 1.0, 1.0, 0.0],
            fog: [0.0; 3],
            fog_amount: 0.0,
            fog_height: -1.0,
        },
    }
}

pub(super) fn seed01(seed: u32) -> f32 {
    (seed >> 8) as f32 / (1u32 << 24) as f32
}

pub(super) fn lerp4(a: [f32; 4], b: [f32; 4], k: f32) -> [f32; 4] {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k, a[3] + (b[3] - a[3]) * k]
}
