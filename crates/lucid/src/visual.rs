//! 再生位置から「今この瞬間の見た目のパラメータ」を作る層。
//!
//! Visual Score (曲全体の台本) とリアルタイムスペクトル (細かい揺れ) を合わせて、
//! シェーダーに渡す値 ([`Globals`]) と粒子 ([`Particle`]) を毎フレーム更新する。
//! GPU には依存しないので、演出の調整はこのファイルとシェーダーで完結する。

use bytemuck::{Pod, Zeroable};
use lucid_core::VisualScore;
use lucid_core::lyrics::lexicon::Motif;
use lucid_core::score::{CueKind, OnsetKind, index_at};
use lucid_core::spectrum::BANDS;

/// 描画モード (V キーで切替)。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VisualMode {
    /// サイバー空間グリッド + 歌詞の 3D ワイヤーフレームが主役 (既定)
    CyberWire,
    /// フルパワーのサイバーパンク空間 (3D グリッド・EQ 都市・サイバーサン + 控えめワイヤー)
    CyberGrid,
    /// オーロラ流体 + スペクトルリング (HDR ブルーム対応)
    Aurora,
}

impl VisualMode {
    pub fn next(self) -> Self {
        match self {
            VisualMode::CyberWire => VisualMode::CyberGrid,
            VisualMode::CyberGrid => VisualMode::Aurora,
            VisualMode::Aurora => VisualMode::CyberWire,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            VisualMode::CyberWire => "CYBER WIRE",
            VisualMode::CyberGrid => "CYBER GRID",
            VisualMode::Aurora => "AURORA",
        }
    }

    pub fn shader_id(self) -> f32 {
        match self {
            VisualMode::CyberWire => 0.0,
            VisualMode::CyberGrid => 1.0,
            VisualMode::Aurora => 2.0,
        }
    }

    pub fn shows_wire(self) -> bool {
        !matches!(self, VisualMode::Aurora)
    }

    pub fn key(self) -> &'static str {
        match self {
            VisualMode::CyberWire => "cyberwire",
            VisualMode::CyberGrid => "cybergrid",
            VisualMode::Aurora => "aurora",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cyberwire" | "wire" => Some(VisualMode::CyberWire),
            "cybergrid" | "grid" | "cyber" => Some(VisualMode::CyberGrid),
            "aurora" => Some(VisualMode::Aurora),
            _ => None,
        }
    }
}

/// カラーテーマ (T キーで切替)。曲のキー・モチーフ配色をベースにしつつ世界観を整える。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    /// エレクトリック・シアン × ネオンマゼンタ × ディープミッドナイト (既定)
    Cyberpunk,
    /// ネオン東京: クリムゾン・ピンク × シアン × ゴールド
    NeonTokyo,
    /// ネットランナー端末: 漆黒 × エメラルドグリーン × アシッドシアン
    Matrix,
    /// 曲のキー・モチーフ本来の OKLCH 配色
    Original,
}

impl Theme {
    pub fn next(self) -> Self {
        match self {
            Theme::Cyberpunk => Theme::NeonTokyo,
            Theme::NeonTokyo => Theme::Matrix,
            Theme::Matrix => Theme::Original,
            Theme::Original => Theme::Cyberpunk,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Theme::Cyberpunk => "CYBERPUNK",
            Theme::NeonTokyo => "NEON TOKYO",
            Theme::Matrix => "NETRUNNER",
            Theme::Original => "ORIGINAL",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Theme::Cyberpunk => "cyberpunk",
            Theme::NeonTokyo => "neontokyo",
            Theme::Matrix => "netrunner",
            Theme::Original => "original",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cyberpunk" | "cyber" => Some(Theme::Cyberpunk),
            "neontokyo" | "tokyo" | "neon" => Some(Theme::NeonTokyo),
            "netrunner" | "matrix" => Some(Theme::Matrix),
            "original" | "classic" => Some(Theme::Original),
            _ => None,
        }
    }
}

/// ポストエフェクト (グリッチ・色収差・スキャンライン) の強度 (G キーで切替)。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FxLevel {
    Normal,
    Overdrive,
    Minimal,
}

impl FxLevel {
    pub fn next(self) -> Self {
        match self {
            FxLevel::Normal => FxLevel::Overdrive,
            FxLevel::Overdrive => FxLevel::Minimal,
            FxLevel::Minimal => FxLevel::Normal,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FxLevel::Normal => "NORMAL",
            FxLevel::Overdrive => "OVERDRIVE",
            FxLevel::Minimal => "MINIMAL",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            FxLevel::Normal => "normal",
            FxLevel::Overdrive => "overdrive",
            FxLevel::Minimal => "minimal",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "normal" | "default" => Some(FxLevel::Normal),
            "overdrive" | "high" | "max" => Some(FxLevel::Overdrive),
            "minimal" | "low" | "off" => Some(FxLevel::Minimal),
            _ => None,
        }
    }

    pub fn glitch_scale(self) -> f32 {
        match self {
            FxLevel::Normal => 1.0,
            FxLevel::Overdrive => 1.65,
            FxLevel::Minimal => 0.15,
        }
    }

    pub fn bloom_strength(self) -> f32 {
        match self {
            FxLevel::Normal => 0.85,
            FxLevel::Overdrive => 1.15,
            FxLevel::Minimal => 0.45,
        }
    }
}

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
    /// フェードイン, 再生中か, 歌詞の表示中 (0..1), ワイヤー主役度 (0..1)
    pub misc: [f32; 4],
    /// 深掘り音楽解析: ノイズ感, パーカッシブ, ボーカル存在感, 和声緊張度
    pub cyber: [f32; 4],
    /// 追加パルス: 主旋律ピッチ, 転調パルス, スネアパルス, キックパルス
    pub pulse: [f32; 4],
    /// 表現設定: モードID (0/1/2), グリッチ強度, テーマID, ブルーム強度
    pub fx: [f32; 4],
    /// 追加解析情報: 構造変化新規性, 1小節の拍数 (3/4), サブベース, 未使用
    pub extra: [f32; 4],
    pub spectrum: [[f32; 4]; BANDS / 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Particle {
    /// 位置 (x は -aspect..aspect, y は -1..1)
    pub pos: [f32; 2],
    pub vel: [f32; 2],
    pub color: [f32; 4],
    /// 大きさ, 形 (0 丸, 1 線, 2 星, 3 花びら, 4 ネオン六角片, 5 デジタルデータ片), 回転, 寿命の残り (0..1)
    pub params: [f32; 4],
}

const MAX_PARTICLES: usize = 4500;

struct Sim {
    p: Particle,
    life: f32,
    max_life: f32,
    spin: f32,
    gravity: f32,
    drag: f32,
}

/// 粒子の振る舞い。歌詞のモチーフから選ぶ (歌詞が無ければ Cyber)。
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Style {
    Burst,
    Rain,
    Snow,
    Rise,
    Petals,
    Sparkle,
    Drift,
    Cyber,
    Slash,
}

impl Style {
    pub fn from_motif(m: Option<Motif>) -> Self {
        match m {
            Some(Motif::Rain | Motif::Tears) => Style::Rain,
            Some(Motif::Snow) => Style::Snow,
            Some(Motif::Fire | Motif::Sun) => Style::Rise,
            Some(Motif::Flower | Motif::Heart) => Style::Petals,
            Some(Motif::Star | Motif::Night | Motif::Moon | Motif::Dream | Motif::Mirror) => Style::Sparkle,
            Some(Motif::Wind | Motif::Sea) => Style::Drift,
            Some(Motif::Cyber | Motif::City | Motif::World) => Style::Cyber,
            Some(Motif::Blade) => Style::Slash,
            None => Style::Cyber,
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
    kick_pulse: f32,
    snare_pulse: f32,
    mod_pulse: f32,
    hue: f32,
    lyric_presence: f32,
    fade_in: f32,
    rng: u32,
    pub style: Style,
    pub mode: VisualMode,
    pub theme: Theme,
    pub fx_level: FxLevel,
    /// 設定のブルーム (発光) の強さの倍率 (既定 1)
    pub bloom_scale: f32,
    /// ワイヤー表示のなめらかな遷移 (0..1)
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
            kick_pulse: 0.0,
            snare_pulse: 0.0,
            mod_pulse: 0.0,
            hue: 0.0,
            lyric_presence: 0.0,
            fade_in: 0.0,
            rng: 0x1234_5678,
            style: Style::Cyber,
            mode: VisualMode::CyberWire,
            theme: Theme::Cyberpunk,
            fx_level: FxLevel::Normal,
            bloom_scale: 1.0,
            wire_mode: 1.0,
            wire_target: 1.0,
            song_motif: None,
        }
    }

    pub fn set_mode(&mut self, mode: VisualMode) {
        self.mode = mode;
        self.wire_target = match mode {
            VisualMode::CyberWire => 1.0,
            VisualMode::CyberGrid => 0.45,
            VisualMode::Aurora => 0.0,
        };
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    pub fn set_fx_level(&mut self, fx: FxLevel) {
        self.fx_level = fx;
    }

    pub fn reset_for(&mut self, score: &VisualScore) {
        let (mode, theme, fx_level, wire_target) = (self.mode, self.theme, self.fx_level, self.wire_target);
        *self = Self::new();
        self.mode = mode;
        self.theme = theme;
        self.fx_level = fx_level;
        self.wire_target = wire_target;
        self.wire_mode = wire_target;
        self.song_motif = score.lyrics.as_ref().and_then(|l| l.motifs.first()).map(|m| m.0);
        self.style = Style::from_motif(self.song_motif);
    }

    fn rand(&mut self) -> f32 {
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
        decay(&mut self.kick_pulse, 0.14);
        decay(&mut self.snare_pulse, 0.11);
        decay(&mut self.mod_pulse, 0.75);
        self.wire_mode += (self.wire_target - self.wire_mode) * (1.0 - (-dt / 0.35).exp());
        let wire_mode = self.wire_mode;
        let mode_id = self.mode.shader_id();
        let fx_vec = [mode_id, self.fx_level.glitch_scale(), self.theme as u8 as f32, self.fx_level.bloom_strength() * self.bloom_scale];

        let Some(score) = score else {
            // 待機画面: スタイリッシュなサイバーパンク・アイドリング
            self.visual_time += dt * 0.45;
            let cols = apply_theme([[0.012, 0.014, 0.035], [0.05, 0.75, 0.95], [0.95, 0.12, 0.58]], self.theme);
            let g = &mut self.globals;
            g.res_time[2] = self.visual_time;
            g.col_bg = rgba(cols[0]);
            g.col_main = rgba(cols[1]);
            g.col_accent = rgba(cols[2]);
            g.energy = [0.24, 0.15, 0.18, 0.14];
            g.cyber = [0.1, 0.2, 0.25, 0.2];
            g.pulse = [0.5, 0.0, 0.0, 0.0];
            g.misc = [1.0, 0.0, 0.0, wire_mode];
            g.fx = fx_vec;
            g.extra = [0.0, 4.0, 0.1, 0.0];
            // 待機中も静かにデータ雨を降らせる
            if self.rand() < dt * 8.0 {
                let x = (self.rand() * 2.0 - 1.0) * aspect;
                let col = if self.rand() < 0.35 { cols[2] } else { cols[1] };
                let vy = -(0.35 + 0.35 * self.rand());
                self.push([x, 1.05], [0.0, vy], col, 0.008, 5.0, 4.5, 0.0, 0.0);
            }
            self.step_particles(dt, aspect);
            return;
        };
        let m = &score.music;
        let bpb = m.beats_per_bar.max(1) as f32;

        let jumped = (t - self.last_t).abs() > 0.5;
        let prev_t = if jumped { t } else { self.last_t };
        self.last_t = t;

        // ── 拍・オンセット (Kick / Snare / HiHat / Tonal) ──
        let bi = index_at(&m.beats, t, |b| b.t);
        let (mut beat_phase, mut bar_phase) = (0.0, 0.0);
        if let Some(i) = bi {
            let b = m.beats[i];
            let next = m.beats.get(i + 1).map(|n| n.t).unwrap_or(b.t + 0.5);
            beat_phase = ((t - b.t) / (next - b.t).max(1e-3)) as f32;
            let down_i = (0..=i).rev().find(|&k| m.beats[k].downbeat).unwrap_or(i);
            bar_phase = (((i - down_i) as f32 + beat_phase) / bpb).fract();
            if b.t > prev_t && b.t <= t && playing {
                self.beat_pulse = (0.42 + b.strength).min(1.0);
                if b.downbeat {
                    self.down_pulse = 1.0;
                }
            }
        }
        let oi_prev = index_at(&m.onsets, prev_t, |o| o.t).map_or(0, |i| i + 1);
        let oi_now = index_at(&m.onsets, t, |o| o.t).map_or(0, |i| i + 1);
        let mut new_onsets: Vec<(f32, OnsetKind)> = Vec::new();
        if playing && !jumped {
            for o in &m.onsets[oi_prev.min(oi_now)..oi_now] {
                self.onset_pulse = self.onset_pulse.max(o.strength);
                match o.kind {
                    OnsetKind::Kick => self.kick_pulse = self.kick_pulse.max((0.45 + o.strength).min(1.0)),
                    OnsetKind::Snare => self.snare_pulse = self.snare_pulse.max((0.4 + o.strength).min(1.0)),
                    _ => {}
                }
                new_onsets.push((o.strength, o.kind));
            }
        }

        // ── 連続値 (深掘り解析エンベロープ) ──
        let env = &m.envelope;
        let energy = env.sample(&env.energy, t);
        let sub_bass = env.sample(&env.sub_bass, t);
        let low = env.sample(&env.low, t).max(sub_bass);
        let mid = env.sample(&env.mid, t);
        let high = env.sample(&env.high, t);
        let bright = env.sample(&env.brightness, t);
        let noisiness = env.sample(&env.noisiness, t);
        let perc = env.sample(&env.percussive, t);
        let vocal = env.sample(&env.vocal, t);
        let tension = env.sample(&env.tension, t);
        let pitch = if env.pitch.is_empty() { 0.5 } else { env.sample(&env.pitch, t) };
        let snare_env = env.sample(&env.snare, t);
        let novelty = env.sample(&env.novelty, t);
        self.snare_pulse = self.snare_pulse.max(snare_env * 0.7);

        // ── 演出キュー (BuildUp / Drop / Breakdown / Modulation) ──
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
                CueKind::Modulation => {
                    self.mod_pulse = self.mod_pulse.max((-(t - c.start) as f32 * 1.4).exp() * c.strength);
                }
                _ => {}
            }
        }
        let drop_started = score.direction.cues.iter().any(|c| c.kind == CueKind::Drop && c.start > prev_t && c.start <= t);
        let mod_started = score.direction.cues.iter().any(|c| c.kind == CueKind::Modulation && c.start > prev_t && c.start <= t);

        // ── 配色: 区間の頭で 1.5 秒かけて前の配色から移り、テーマのネオン補正を掛ける ──
        let pals = &score.direction.palettes;
        let raw_colors = match index_at(pals, t, |p| p.t) {
            Some(i) => {
                let cur = pals[i].colors;
                let k = (((t - pals[i].t) / 1.5) as f32).clamp(0.0, 1.0);
                let k = k * k * (3.0 - 2.0 * k);
                match i.checked_sub(1) {
                    Some(p) => lerp3(pals[p].colors, cur, k),
                    None => cur,
                }
            }
            None => pals.first().map(|p| p.colors).unwrap_or([[0.015; 3], [0.1, 0.7, 0.9], [0.9, 0.15, 0.55]]),
        };
        let colors = apply_theme(raw_colors, self.theme);
        let target_hue = score.chord_at(t).map(|(i, _)| score.direction.chord_hue[i]).unwrap_or(0.0);
        self.hue += (target_hue - self.hue) * (1.0 - (-dt / 0.5).exp());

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
            self.fade_in = (self.fade_in + dt / 1.4).min(1.0);
            let bpm = if m.bpm > 0.0 { m.bpm } else { 90.0 };
            let speed = (bpm / 120.0).clamp(0.6, 1.6) * (0.5 + 0.85 * energy + 0.65 * build + 0.25 * tension) * (1.0 - 0.5 * brk);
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
        g.cyber = [noisiness, perc, vocal, tension];
        g.pulse = [pitch, self.mod_pulse, self.snare_pulse, self.kick_pulse];
        g.fx = fx_vec;
        g.extra = [novelty, bpb, sub_bass, 0.0];

        // ── 粒子の発生 ──
        if jumped {
            self.sims.clear();
        }
        for (s, kind) in new_onsets {
            let n = (s * (8.0 + 30.0 * energy)) as usize;
            self.emit(n, s, aspect, colors, false, kind);
        }
        if drop_started {
            self.emit(420, 1.0, aspect, colors, true, OnsetKind::Kick);
        }
        if mod_started {
            // 転調ノヴァ: 放射状のネオン六角片を一斉に放つ
            for _ in 0..160 {
                let a = self.rand() * std::f32::consts::TAU;
                let sp = 0.6 + 1.8 * self.rand();
                let col = if self.rand() < 0.5 { colors[2] } else { colors[1] };
                self.push([a.cos() * 0.08, a.sin() * 0.08], [a.cos() * sp, a.sin() * sp], col, 0.016, 4.0, 1.6, 0.0, 1.2);
                let spin = (self.rand() - 0.5) * 8.0;
                if let Some(sim) = self.sims.last_mut() {
                    sim.spin = spin;
                }
            }
        }
        if build > 0.05 && playing {
            let n = (build * 220.0 * dt) as usize + (self.rand() < build * 220.0 * dt % 1.0) as usize;
            for _ in 0..n {
                let a = self.rand() * std::f32::consts::TAU;
                let r = 1.45 * aspect.max(1.0);
                let pos = [a.cos() * r, a.sin() * r];
                let vel = [-a.cos() * 1.35, -a.sin() * 1.35];
                self.push(pos, vel, colors[2], 0.012, 1.0, 1.15, 0.0, 0.0);
            }
        }
        self.step_particles(dt, aspect);
    }

    fn emit(&mut self, n: usize, strength: f32, aspect: f32, colors: [[f32; 3]; 3], drop: bool, kind: OnsetKind) {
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

/// テーマに応じてパレットをサイバーパンク調にグレーディングする。
/// 曲ごとの色変化を殺さないよう、曲の色とテーマの象徴色をブレンドする。
fn apply_theme(c: [[f32; 3]; 3], theme: Theme) -> [[f32; 3]; 3] {
    match theme {
        Theme::Original => c,
        Theme::Cyberpunk => {
            // 深い黒紺ベース + 鮮やかなシアン/マゼンタ寄りネオンブースト
            let bg = [c[0][0] * 0.45 + 0.005, c[0][1] * 0.48 + 0.007, c[0][2] * 0.65 + 0.022];
            let main = boost_neon(mix_rgb(c[1], [0.06, 0.85, 1.0], 0.36));
            let accent = boost_neon(mix_rgb(c[2], [1.0, 0.12, 0.58], 0.40));
            [bg, main, accent]
        }
        Theme::NeonTokyo => {
            let bg = [c[0][0] * 0.55 + 0.018, c[0][1] * 0.25 + 0.004, c[0][2] * 0.45 + 0.016];
            let main = boost_neon(mix_rgb(c[1], [1.0, 0.14, 0.42], 0.55));
            let accent = boost_neon(mix_rgb(c[2], [0.05, 0.92, 0.98], 0.55));
            [bg, main, accent]
        }
        Theme::Matrix => {
            let bg = [0.003, 0.016 + c[0][1] * 0.25, 0.008];
            let main = boost_neon(mix_rgb(c[1], [0.08, 0.98, 0.48], 0.72));
            let accent = boost_neon(mix_rgb(c[2], [0.25, 1.0, 0.92], 0.65));
            [bg, main, accent]
        }
    }
}

fn mix_rgb(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}

fn boost_neon(c: [f32; 3]) -> [f32; 3] {
    let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let sat = 1.32;
    [
        (l + (c[0] - l) * sat).clamp(0.0, 1.25),
        (l + (c[1] - l) * sat).clamp(0.0, 1.25),
        (l + (c[2] - l) * sat).clamp(0.0, 1.25),
    ]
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
