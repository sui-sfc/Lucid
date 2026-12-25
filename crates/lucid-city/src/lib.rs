//! スキャン都市 (Scene Layer のシーン `scan_city`)。Lucid 本体と Lucid Stage が共有するライブラリ。
//!
//! - `geometry`: 曲ごとの種から、線画の街 (街区・ビル・道路・線路・人と車) を自動で組み立てる (`CityGeometry`)
//! - `flight`: 一曲をカットなしの一本の飛行で撮る飛行ルート (`Flight`)
//! - `plan`: Visual Score からカメラ・走査の前線・停電・歌詞配置・演出キューを計算する (`CityPlan`)
//! - `math`: ヒープ確保なしの 3D ベクトル・行列演算・決定的乱数
//!
//! 描画は [`CityPass`] (`city_pass.rs` + `shaders/city.wgsl`)。HUD と残りの描画は Lucid 本体側。

mod city_pass;
mod flight;
mod geometry;
pub mod math;
mod plan;

pub use geometry::{CityGeometry, visible_tiles_into};
#[cfg(any(test, feature = "test-hooks"))]
pub use geometry::visible_tiles;
pub use city_pass::{CITY_WGSL, CityPass};
pub use math::{dist3, plane_gap, project};
pub use plan::CityPlan;

use bytemuck::{Pod, Zeroable};
use lucid_core::VisualScore;
use lucid_core::score::SectionKind;
use math::{add, cross, norm, scale, sub};

/// 街を描く色の形式 (HDR)。CityPass の出力先はこの形式にする
pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// 街の半径 (ワールド単位。1 単位 ≒ 10m)。
pub const WORLD: f32 = 62.0;
/// 走査の距離の測り方: 水平距離 + 高さ × この値 (前線が壁を登り、屋上を渡る)
pub const HEIGHT_WEIGHT: f32 = 2.5;
/// 層の番号 (線路 → 道路 → 建物 → 人と車 の順に組み上がる)
pub const LAYER_RAIL: f32 = 0.0;
pub const LAYER_ROAD: f32 = 1.0;
pub const LAYER_BUILDING: f32 = 2.0;
/// スペアナに見立てるときの帯域の数
pub const SPEC_BANDS: usize = 16;
/// 一度に描く区画の最大数
pub const MAX_TILES: usize = 64;
/// 遠くの切り取り面 (霞で消えきる距離より遠く)
pub const FAR: f32 = 1000.0;

/// 線分 1 本 (インスタンス)。a.w = 層, b.w = 種類 (0 建物の稜線 / 1 階の線 / 2 道路 / 3 線路 / 4 地図の格子 / 5 電車)
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct CitySeg {
    pub a: [f32; 4],
    pub b: [f32; 4],
    /// 建物の線: [建物の屋上の高さ, スペアナの帯域 (0..SPEC_BANDS), 予備, 予備]。それ以外は 0
    pub c: [f32; 4],
}

/// 点 1 つ (インスタンス)。p.w = 種類 (0 壁面 / 1 屋上 / 2 人 / 3 車 / 4 路面 / 5 歌詞)。
/// 壁面・屋上・路面: v = [法線 x, 法線 z, 乱数, 層]。人と車: v = [終点 x, 終点 z, 速さ, 位相]
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct CityPoint {
    pub p: [f32; 4],
    pub v: [f32; 4],
}

/// 建物の面の頂点 (三角形リスト)。p.w = 建物ごとの乱数
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct CityVert {
    pub p: [f32; 4],
    /// [建物の屋上の高さ, スペアナの帯域, 0, 0]
    pub b: [f32; 4],
}

/// city.wgsl に渡す値 (16 バイト境界に揃えた構造体)。
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct CityUniform {
    pub view_proj: [[f32; 4]; 4],
    /// カメラ位置 xyz, 線の太さ (px)
    pub cam: [f32; 4],
    /// 走査の起点 x, z, 前線の半径, 前線の帯の幅
    pub scan: [f32; 4],
    /// 最初の走査の半径 (街が組み上がる範囲), 層ごとの遅れ, 時間, 2 コマごとに変わる種
    pub reveal: [f32; 4],
    /// 小節頭のピン: 起点 x, z, 半径, 強さ
    pub ping: [f32; 4],
    /// 見せる量, キック, サーモ表示 (0..1), 霞の距離
    pub look: [f32; 4],
    /// アルバムアートの投影: 強さ, 中心 x, z, 半分の大きさ
    pub art: [f32; 4],
    /// 線の色 (linear rgb), 明るさ
    pub col_line: [f32; 4],
    /// 走査光の色 (linear rgb), 強さ
    pub col_scan: [f32; 4],
    /// 画面の幅, 高さ, 点の大きさ (px), 走査の進み (0..1)
    pub res: [f32; 4],
    /// 走査の形 (ScanShape), 描き方 (RenderStyle), 掃引の向き (rad), 山場の派手さ
    pub style: [f32; 4],
    /// ひとつ前の光 (まだ伸びきっていないもの): 起点 x, z, 半径, 帯の幅
    pub scan2: [f32; 4],
    /// ひとつ前の光の向き (rad), 強さ (0 = 無し。広がりきると薄くなる), 1 秒あたりの拍数, 余韻の長さ
    pub scan2b: [f32; 4],
    /// スペアナの帯域ごとの強さ (SPEC_BANDS 個)
    pub spec: [[f32; 4]; SPEC_BANDS / 4],
    /// 壁の歌詞: 現れた量 (左から 0..1), 濃さ, 刻み継ぎフラグ, 行の頭からの秒
    pub lyric: [f32; 4],
    /// 停電: 暗さ (0..1), 点灯の前線 (カメラからの距離), 予備, 予備
    pub power: [f32; 4],
    /// 飛行ルート: 向き x, z, 郊外の始まり, 夜明け (0..1)
    pub route: [f32; 4],
    /// 画面からワールドへの逆行列 (夜明けの空を描くため)
    pub inv_view_proj: [[f32; 4]; 4],
    /// 区画を敷く中心 (x, z), 今の光の強さ (z), 予備 (w)
    pub focus: [f32; 4],
    /// 歌詞をカメラに合わせて動かす量 (ワールド xyz), 大きさの倍率
    pub lyric_move: [f32; 4],
    /// 歌詞の大きさを変えるときの中心 (ワールド xyz, 予備)
    pub lyric_pivot: [f32; 4],
    /// 演出イベント連動: [snare, build, drop, mod_pulse]
    pub fx_audio: [f32; 4],
    /// 音楽特徴連動: [vocal, tension, 0, 0]
    pub fx_music: [f32; 4],
}

impl Default for CityUniform {
    fn default() -> Self {
        Self::zeroed()
    }
}

/// `CityPlan::frame` に渡すフレーム単位の音響・演出入力。
#[derive(Clone, Copy, Debug, Default)]
pub struct CityAudioInput {
    pub kick: f32,
    pub snare: f32,
    pub level: f32,
    pub build: f32,
    pub drop: f32,
    pub mod_pulse: f32,
    pub vocal: f32,
    pub tension: f32,
}

/// 走査の前線の形 (セクションごとに変える)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanShape {
    /// 起点から同心円状に広がり、壁を登って屋上を渡る
    Radial,
    /// 街を一方向に横切る光の壁
    Linear,
    /// 地面から上へ昇っていく水平な面
    Rise,
    /// 大通りの格子に沿って直交に広がる光の波 (チェビシェフ距離)
    Grid,
}

/// 街の描き方 (セクションごとに変える)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderStyle {
    /// 面が背後を隠す線画
    Solid,
    /// 透視: 面を描かず、すべての線が透けて見える (山場のキックの瞬間だけ使う)
    XRay,
    /// 点群: 線を沈め、走査済みの所を光の粒で見せる
    Lidar,
    /// 等高線: 建物に水平な縞が流れる
    Contour,
    /// スペアナ: 建物ごとに帯域を割り当て、その音の強さで建物が下から光で満ちる
    Spectrum,
}

/// 線と走査光の配色 (セクションごとに変える)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CityPalette {
    /// 青白い線 + 橙の走査光
    Standard,
    /// 緑の暗視
    NightVision,
    /// 青焼き (シアンの線 + 白の走査光)
    Blueprint,
    /// 赤い警戒色
    Crimson,
    /// 白黒
    Mono,
    /// 監視モノクロ: 極細の白灰線 + アンバー/オレンジ 1 点アクセント
    Surveillance,
}

impl CityPalette {
    /// (線の色, 走査光の色) の linear rgb
    pub fn colors(self) -> ([f32; 3], [f32; 3]) {
        match self {
            CityPalette::Standard => ([0.62, 0.74, 0.86], [1.0, 0.42, 0.1]),
            CityPalette::NightVision => ([0.25, 0.85, 0.35], [0.7, 1.0, 0.55]),
            CityPalette::Blueprint => ([0.2, 0.6, 1.0], [0.9, 0.97, 1.0]),
            CityPalette::Crimson => ([0.85, 0.18, 0.16], [1.0, 0.78, 0.45]),
            CityPalette::Mono => ([0.7, 0.7, 0.72], [1.0, 1.0, 1.0]),
            CityPalette::Surveillance => ([0.78, 0.80, 0.82], [1.0, 0.48, 0.12]),
        }
    }

    pub fn hud_label(self) -> &'static str {
        match self {
            CityPalette::Standard => "STD",
            CityPalette::NightVision => "NV",
            CityPalette::Blueprint => "BLUEPRINT",
            CityPalette::Crimson => "ALERT",
            CityPalette::Mono => "MONO",
            CityPalette::Surveillance => "SURV",
        }
    }
}

impl RenderStyle {
    pub fn hud_label(self) -> &'static str {
        match self {
            RenderStyle::Solid => "WIRE",
            RenderStyle::XRay => "X-RAY",
            RenderStyle::Lidar => "LIDAR",
            RenderStyle::Contour => "CONTOUR",
            RenderStyle::Spectrum => "SPECTRUM",
        }
    }
}

impl ScanShape {
    pub fn hud_label(self) -> &'static str {
        match self {
            ScanShape::Radial => "RADIAL",
            ScanShape::Linear => "SWEEP",
            ScanShape::Rise => "ELEVATION",
            ScanShape::Grid => "GRID",
        }
    }
}

/// 道路 1 本 (中心線と幅)。
#[derive(Clone, Copy, Debug)]
pub struct Street {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub width: f32,
}

/// 目印になる高い建物 (走査の起点・ドローンの上昇に使う)。
#[derive(Clone, Copy, Debug)]
pub struct Landmark {
    pub pos: [f32; 3],
}

/// 曲の解析結果から決める街の作り (どれも 1.0 前後が標準)。
#[derive(Clone, Debug, PartialEq)]
pub struct CityProfile {
    /// ビル全体の高さの倍率 (曲全体のエネルギーとダイナミックレンジ)
    pub height: f32,
    /// 高層の集まり: (高さの倍率, 広がりの倍率)。セクションごとに 1 か所 (最大 5)。高さはそのセクションのエネルギー
    pub clusters: Vec<(f32, f32)>,
    /// 街区の大きさの倍率 (BPM が速いほど細かい街区)
    pub block: f32,
    /// 区画 (1 棟分の土地) の大きさの倍率 (ノイズ感・歪みが強いほど細かく雑然)
    pub lot: f32,
    /// 屋上の塔の出やすさ・高さ (高音域・明るさ)
    pub spire: f32,
    /// 公園・広場の割合 (静かな曲ほど多い)
    pub parks: f32,
    /// 大通りの出やすさ (シンコペーション)
    pub avenues: f32,
    /// 車の割合 (打楽器の強さ)
    pub cars: f32,
    /// 人と車の速さの倍率 (BPM)
    pub pace: f32,
    /// 線路のうねりの大きさ (重低音)
    pub rail_swing: f32,
    /// 建物を置かない空き地 (Lucid Stage がモデルを立たせる場所)。None なら街をそのまま敷く
    pub clearing: Option<Clearing>,
}

/// 街の中の空き地と、その正面側の低い街並み。
/// Lucid Stage はここに高台を置き、モデルが街を背にして踊る (正面のカメラの前をビルが塞がない)。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clearing {
    /// 中心 (x, z)
    pub center: [f32; 2],
    /// 建物を一切置かない半径
    pub radius: f32,
    /// 正面の向き (x, z、単位ベクトル)。カメラが置かれる側
    pub front: [f32; 2],
    /// 正面の扇形の半分の角度 (rad)
    pub front_half_angle: f32,
    /// 正面で建物を低く抑える半径
    pub front_radius: f32,
    /// 正面の建物の最大の高さ
    pub front_max_height: f32,
}

impl Clearing {
    /// 区画 (x0..x1, z0..z1) の建物の高さの上限。None なら建物を置かない
    pub fn limit(&self, x0: f32, x1: f32, z0: f32, z1: f32) -> Option<f32> {
        let [cx, cz] = self.center;
        let (nx, nz) = (cx.clamp(x0, x1) - cx, cz.clamp(z0, z1) - cz);
        let near = (nx * nx + nz * nz).sqrt();
        if near < self.radius {
            return None;
        }
        let (dx, dz) = ((x0 + x1) * 0.5 - cx, (z0 + z1) * 0.5 - cz);
        let d = (dx * dx + dz * dz).sqrt().max(1e-4);
        let cos = (dx * self.front[0] + dz * self.front[1]) / d;
        if near < self.front_radius && cos > self.front_half_angle.cos() {
            return Some(self.front_max_height);
        }
        Some(f32::INFINITY)
    }
}

impl Default for CityProfile {
    fn default() -> Self {
        Self {
            height: 1.0,
            clusters: vec![(1.0, 1.0), (0.8, 1.0), (0.7, 1.0)],
            block: 1.0,
            lot: 1.0,
            spire: 0.5,
            parks: 0.06,
            avenues: 0.15,
            cars: 0.3,
            pace: 1.0,
            rail_swing: 1.0,
            clearing: None,
        }
    }
}

fn env_mean(v: &[u8]) -> Option<f32> {
    (!v.is_empty()).then(|| v.iter().map(|&x| x as f32).sum::<f32>() / (v.len() as f32 * 255.0))
}

impl CityProfile {
    /// Visual Score の解析結果から街の作りを決める。同じ曲なら毎回同じ。
    pub fn from_score(score: &VisualScore) -> Self {
        let m = &score.music;
        let d = Self::default();
        let sum = &m.summary;
        let total: f64 = m.sections.iter().map(|s| (s.end - s.start).max(0.0)).sum();
        let mean_energy = if total > 1.0 {
            (m.sections.iter().map(|s| s.energy as f64 * (s.end - s.start).max(0.0)).sum::<f64>() / total) as f32
        } else {
            env_mean(&m.envelope.energy).unwrap_or(0.5)
        };
        let height = (0.55 + 0.9 * mean_energy + 0.35 * sum.dynamic_range).clamp(0.5, 1.7);
        let mut secs: Vec<_> = m.sections.iter().filter(|s| s.end > s.start).collect();
        secs.sort_by(|a, b| b.energy.total_cmp(&a.energy));
        let clusters: Vec<(f32, f32)> = secs
            .iter()
            .take(5)
            .map(|s| {
                let peak = if s.kind.is_peak() { 0.25 } else { 0.0 };
                let len = ((s.end - s.start) / 20.0).clamp(0.6, 1.6) as f32;
                ((0.35 + 1.0 * s.energy + peak).clamp(0.3, 1.6), len.sqrt())
            })
            .collect();
        let clusters = if clusters.is_empty() { d.clusters } else { clusters };
        let bpm = if m.bpm > 30.0 { m.bpm } else { 120.0 };
        let block = (118.0 / bpm).clamp(0.72, 1.35);
        let lot = (1.25 - 0.55 * sum.noisiness).clamp(0.65, 1.25);
        let bright = env_mean(&m.envelope.brightness).or(env_mean(&m.envelope.high)).unwrap_or(0.5);
        let spire = bright.clamp(0.0, 1.0);
        let parks = (0.02 + 0.14 * (1.0 - mean_energy)).clamp(0.02, 0.16);
        let avenues = (0.05 + 0.35 * sum.syncopation).clamp(0.05, 0.4);
        let cars = (0.35 + 0.45 * sum.percussiveness).clamp(0.35, 0.8);
        let pace = (bpm / 120.0).clamp(0.6, 1.6);
        let rail_swing = (0.4 + 1.4 * env_mean(&m.envelope.sub_bass).or(env_mean(&m.envelope.low)).unwrap_or(0.4)).clamp(0.4, 1.6);
        Self { height, clusters, block, lot, spire, parks, avenues, cars, pace, rail_swing, clearing: None }
    }
}

/// カメラの撮り方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotKind {
    Establish,
    Overhead,
    Orbit,
    DroneLow,
    DroneRise,
    DroneFlyover,
    StreetRush,
    DiveBomb,
    Telephoto,
    LowAngle,
    DollyZoom,
    Tracking,
    Fisheye,
    LookUp,
    Route,
}

impl ShotKind {
    pub fn hud_label(self) -> &'static str {
        match self {
            ShotKind::Establish => "WIDE / ESTABLISH",
            ShotKind::Overhead => "OVERHEAD / MAP",
            ShotKind::Orbit => "ORBIT",
            ShotKind::DroneLow => "DRONE / LOW PASS",
            ShotKind::DroneRise => "DRONE / ASCENT",
            ShotKind::DroneFlyover => "DRONE / FLYOVER",
            ShotKind::StreetRush => "DRONE / HIGH SPEED",
            ShotKind::DiveBomb => "DRONE / DIVE",
            ShotKind::Telephoto => "TELE / 400MM",
            ShotKind::LowAngle => "GROUND / LOW ANGLE",
            ShotKind::DollyZoom => "DOLLY ZOOM",
            ShotKind::Tracking => "TRACKING / PROFILE",
            ShotKind::Fisheye => "WIDE / FISHEYE",
            ShotKind::LookUp => "GROUND / LOOK UP",
            ShotKind::Route => "ROUTE / FLIGHT",
        }
    }

    /// 通りの上を飛ぶ撮り方 (通りに沿うので、高さ地図では持ち上げない)
    pub fn on_street(self) -> bool {
        matches!(self, ShotKind::StreetRush | ShotKind::DiveBomb | ShotKind::DroneLow | ShotKind::LowAngle | ShotKind::LookUp | ShotKind::Route)
    }
}

/// その瞬間の街の見え方。
pub struct CityFrame {
    pub uniform: CityUniform,
    pub shot: ShotKind,
    /// HUD に出す撮り方の名前 (飛行ルートでは挟んでいる動きの名前)
    pub shot_label: &'static str,
    pub cam_pos: [f32; 3],
    pub scan_progress: f32,
    pub scan_index: usize,
    pub section_label: String,
    pub section_kind: SectionKind,
    /// 小節番号 (1 始まり) と拍 (1 始まり)
    pub bar_beat: (usize, usize),
    pub shape: ScanShape,
    pub render: RenderStyle,
    pub palette: CityPalette,
    /// 縦の画角 (rad)
    pub fov: f32,
    /// 今のショットの開始時刻 (カットが変わったかを見る)
    pub shot_start: f64,
    /// 3D 空間ターゲットコールアウト (引き出し線付き枠) の基準ワールド座標
    pub callout_anchor: Option<[f32; 3]>,
}

/// 歌詞を刻む壁 (面の左下, 右向き, 上向き, 使える幅, 高さ)。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LyricWall {
    pub origin: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub width: f32,
    pub height: f32,
    /// 街に上から投影する (点の高さは真下の屋上か地面にそろえる)
    pub drape: bool,
    /// ビルの壁に刻むものか (空中の幕・看板でなく)。壁の文字は動かさず、大きさも変えない
    pub on_wall: bool,
    /// カメラの位置から街へ投影する (ビルの谷間用)
    pub project: bool,
    /// 縦書き (上から下へ字を積む)
    pub vertical: bool,
}

impl LyricWall {
    /// 板の中心
    pub fn center(&self) -> [f32; 3] {
        add(self.origin, add(scale(self.right, self.width * 0.5), scale(self.up, self.height * 0.5)))
    }

    /// カメラに合わせて動かし、大きさを変えたあとの板 (`CityPlan::lyric_motion`)
    pub fn moved(&self, eye0: [f32; 3], eye: [f32; 3], dt: f64) -> LyricWall {
        let (m, s) = CityPlan::lyric_motion(self, eye0, eye, dt);
        let c = self.center();
        let origin = add(add(c, scale(sub(self.origin, c), s)), m);
        LyricWall { origin, width: self.width * s, height: self.height * s, ..*self }
    }

    /// ビルの壁に刻むものか (空中の幕でなく)
    pub fn is_wall(&self) -> bool {
        self.on_wall
    }
}

/// 歌詞を投影するカメラ (位置・前・上)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjCam {
    pub eye: [f32; 3],
    pub fwd: [f32; 3],
    pub up: [f32; 3],
    /// 縦の画角 (rad)
    pub fov: f32,
}

impl ProjCam {
    /// 投影の向き (画面の中ほどより少し下) と、仮の面の右・上
    fn axes(&self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let dir = norm(sub(self.fwd, scale(self.up, 0.1)));
        let right = norm(cross(dir, self.up));
        (dir, right, cross(right, dir))
    }

    /// カメラの前の仮の面 (画面の幅の半分。ここを通る光が壁と路面に当たった所に文字が映る)
    pub fn panel(&self, aspect: f32) -> LyricWall {
        let fov = self.fov;
        let (dir, right, upv) = self.axes();
        let dd = 10.0f32;
        let c = add(self.eye, scale(dir, dd));
        let width = 0.5 * 2.0 * dd * (fov * 0.5).tan() * aspect;
        let height = width * 0.28;
        let origin = sub(c, add(scale(right, width * 0.5), scale(upv, height * 0.5)));
        LyricWall { origin, right, up: upv, width, height, drape: false, on_wall: false, project: true, vertical: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry::{AGENTS, MAX_POINTS};
    use math::{look_at, mat_mul, perspective};

    #[test]
    fn clearing_keeps_center_empty_and_front_low() {
        let cl = Clearing {
            center: [0.0, 0.0],
            radius: 4.0,
            front: [0.0, -1.0],
            front_half_angle: 1.0,
            front_radius: 20.0,
            front_max_height: 1.5,
        };
        assert_eq!(cl.limit(-1.0, 1.0, -1.0, 1.0), None);
        assert_eq!(cl.limit(-1.0, 1.0, -12.0, -10.0), Some(1.5));
        assert_eq!(cl.limit(-1.0, 1.0, 10.0, 12.0), Some(f32::INFINITY));
        let prof = CityProfile { clearing: Some(cl), ..CityProfile::default() };
        let g = CityGeometry::generate(42, &prof);
        assert!(g.height_at(0.0, 0.0) <= 0.01, "center must be empty");
        for z in [-6.0f32, -9.0, -12.0, -16.0] {
            assert!(g.height_at(0.0, z) <= 1.5 + 0.01, "front lot too tall at z={z}");
        }
    }

    #[test]
    fn same_seed_same_city() {
        let a = CityGeometry::generate(42, &CityProfile::default());
        let b = CityGeometry::generate(42, &CityProfile::default());
        assert_eq!(a.segs.len(), b.segs.len());
        assert_eq!(a.points.len(), b.points.len());
        let c = CityGeometry::generate(43, &CityProfile::default());
        assert_ne!(a.segs.len() + a.points.len(), c.segs.len() + c.points.len());
    }

    /// 電車は線路 2 本で途切れず走り続け、車両はいつも区画の中にある
    /// (区画の外へはみ出すと、元の区画が描かれないときに消える)
    #[test]
    fn trains_never_vanish() {
        let g = CityGeometry::generate(7, &CityProfile::default());
        for i in 0..2400 {
            let segs = g.train_segs(i as f64 * 0.25);
            assert_eq!(segs.len(), 2 * 7 * 14, "t = {}", i as f64 * 0.25);
            for s in &segs {
                for p in [s.a, s.b] {
                    assert!(p[0].abs() < WORLD + 4.0 && p[2].abs() < WORLD + 4.0, "区画の外 {p:?}");
                }
            }
        }
        let (a, b) = (g.train_segs(10.0), g.train_segs(10.05));
        let d = ((a[0].a[0] - b[0].a[0]).powi(2) + (a[0].a[2] - b[0].a[2]).powi(2)).sqrt();
        assert!(d > 0.3 && d < 2.0, "1 コマの移動 {d}");
    }

    /// 走っている電車は建物の箱を通り抜けない
    #[test]
    fn trains_do_not_pass_through_buildings() {
        for seed in [1u32, 7, 42, 99, 1234] {
            let g = CityGeometry::generate(seed, &CityProfile::default());
            for i in 0..600 {
                for s in g.train_segs(i as f64 * 0.5) {
                    for p in [s.a, s.b] {
                        let hit = g.walls.iter().any(|w| p[0] > w[0] && p[0] < w[1] && p[2] > w[2] && p[2] < w[3]);
                        assert!(!hit, "seed {seed}: 電車が建物の中 {p:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn city_fits_budget() {
        let dense = CityProfile { height: 1.7, clusters: vec![(1.6, 1.6); 5], block: 0.72, lot: 0.65, spire: 1.0, parks: 0.02, ..CityProfile::default() };
        let sparse = CityProfile { height: 0.5, clusters: vec![(0.3, 0.6)], block: 1.35, lot: 1.25, parks: 0.16, ..CityProfile::default() };
        for (s, prof) in [(1u32, CityProfile::default()), (7, dense.clone()), (1234, sparse), (99999, dense)] {
            let g = CityGeometry::generate(s, &prof);
            assert!(g.segs.len() > 2_000 && g.segs.len() < 120_000, "segs {}", g.segs.len());
            assert!(g.points.len() <= MAX_POINTS + AGENTS);
            assert!(!g.landmarks.is_empty());
            assert!(g.faces.len().is_multiple_of(3));
        }
    }

    #[test]
    fn visible_tiles_cover_view_to_the_fog() {
        let eye = [0.0f32, 60.0, 0.0];
        let vp = mat_mul(&perspective(0.9, 16.0 / 9.0, 0.25, FAR), &look_at(eye, [100.0, 20.0, 0.0], [0.0, 1.0, 0.0]));
        let u = CityUniform { view_proj: vp, cam: [eye[0], eye[1], eye[2], 1.0], look: [1.0, 0.0, 0.0, 300.0], ..Default::default() };
        let tiles = visible_tiles(&u, 40.0);
        assert!(tiles.iter().any(|t| t.0 >= 4), "{tiles:?}");
        assert!(!tiles.iter().any(|t| t.0 <= -2), "{tiles:?}");
        assert!(tiles.contains(&(0, 0)));
        assert!(tiles.len() <= MAX_TILES);
    }

    #[test]
    fn projection_puts_target_in_view() {
        let vp = mat_mul(&perspective(1.0, 16.0 / 9.0, 0.25, 600.0), &look_at([0.0, 50.0, 50.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]));
        let p = project(&vp, [0.0, 0.0, 0.0], 1280.0, 720.0).unwrap();
        assert!((p[0] - 640.0).abs() < 1.0 && (p[1] - 360.0).abs() < 1.0, "{p:?}");
        assert!(project(&vp, [0.0, 50.0, 120.0], 1280.0, 720.0).is_none());
    }
}
