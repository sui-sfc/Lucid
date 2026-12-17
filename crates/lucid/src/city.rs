//! スキャン都市 (Scene Layer のシーン `scan_city`)。
//!
//! - 曲ごとの種から、線画の街 (街区・ビル・道路・線路・人と車) を自動で組み立てる (`CityGeometry`)
//! - Visual Score から、カメラのカット (小節頭) と走査の起点 (セクションの頭) を前もって決める (`CityPlan`)
//! - 再生位置 `t` だけからその瞬間のカメラ・走査の前線・HUD の値を計算する (`CityPlan::frame`)。
//!   シークしても同じ絵になる
//!
//! 描画は `render` の 3D 線画パス (city.wgsl)。ここは CPU 側の材料と演出だけを持つ。

use bytemuck::{Pod, Zeroable};
use lucid_core::VisualScore;
use lucid_core::score::SectionKind;

/// 街の半径 (ワールド単位。1 単位 ≒ 10m)。
pub const WORLD: f32 = 62.0;
/// 走査の距離の測り方: 水平距離 + 高さ × この値 (前線が壁を登り、屋上を渡る)
pub const HEIGHT_WEIGHT: f32 = 2.5;
/// 層の番号 (線路 → 道路 → 建物 → 人と車 の順に組み上がる)
pub const LAYER_RAIL: f32 = 0.0;
pub const LAYER_ROAD: f32 = 1.0;
pub const LAYER_BUILDING: f32 = 2.0;

/// 線分 1 本 (インスタンス)。a.w = 層, b.w = 種類 (0 建物の稜線 / 1 階の線 / 2 道路 / 3 線路 / 4 地図の格子 / 5 電車)
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct CitySeg {
    pub a: [f32; 4],
    pub b: [f32; 4],
    /// 建物の線だけ: [建物の屋上の高さ, スペアナの帯域 (0..SPEC_BANDS), 0, 0]。それ以外は 0
    pub c: [f32; 4],
}

/// スペアナに見立てるときの帯域の数
pub const SPEC_BANDS: usize = 16;
/// 一度に描く区画の最大数
pub const MAX_TILES: usize = 64;
/// 遠くの切り取り面 (霞で消えきる距離より遠く)
const FAR: f32 = 1000.0;

/// カメラに映る区画 (区画の番号 x, z) を近い順に。霞で消えきる距離より遠い区画と、視野の外の区画は描かない。
/// 街の端が画面に出ないよう、見えている範囲は全部敷き詰める
pub fn visible_tiles(u: &CityUniform, max_height: f32) -> Vec<(i32, i32)> {
    let span = 2.0 * WORLD;
    let eye = [u.cam[0], u.cam[1], u.cam[2]];
    // fog(): exp(-k²·1.6), k = (距離 - 40) / look.w。k = 2 で 0.2% (見えない)
    let reach = (40.0 + 2.0 * u.look[3].max(1.0)).min(FAR);
    let (cx, cz) = ((eye[0] / span).round() as i32, (eye[2] / span).round() as i32);
    let r = (reach / span).ceil() as i32 + 1;
    let m = &u.view_proj;
    let clip = |p: [f32; 3]| -> [f32; 4] {
        let v = [p[0], p[1], p[2], 1.0];
        let mut c = [0.0f32; 4];
        for (i, ci) in c.iter_mut().enumerate() {
            *ci = (0..4).map(|k| m[k][i] * v[k]).sum();
        }
        c
    };
    let top = max_height.max(1.0) * 1.2 + 5.0;
    let mut out: Vec<(f32, (i32, i32))> = Vec::new();
    for dx in -r..=r {
        for dz in -r..=r {
            let (tx, tz) = (cx + dx, cz + dz);
            let (x0, x1) = (tx as f32 * span - WORLD, tx as f32 * span + WORLD);
            let (z0, z1) = (tz as f32 * span - WORLD, tz as f32 * span + WORLD);
            // カメラから区画までのいちばん近い水平距離
            let nx = eye[0].clamp(x0, x1) - eye[0];
            let nz = eye[2].clamp(z0, z1) - eye[2];
            let near = (nx * nx + nz * nz).sqrt();
            if near > reach {
                continue;
            }
            // 視錐台: 8 隅がすべて同じ面の外側なら映らない
            let mut cs = Vec::with_capacity(8);
            for x in [x0, x1] {
                for z in [z0, z1] {
                    for y in [0.0, top] {
                        cs.push(clip([x, y, z]));
                    }
                }
            }
            let out_of = |f: &dyn Fn(&[f32; 4]) -> bool| cs.iter().all(f);
            if near > 1.0
                && (out_of(&|c| c[0] < -c[3]) || out_of(&|c| c[0] > c[3]) || out_of(&|c| c[1] < -c[3]) || out_of(&|c| c[1] > c[3]) || out_of(&|c| c[2] < 0.0))
            {
                continue;
            }
            out.push((near, (tx, tz)));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.truncate(MAX_TILES);
    out.into_iter().map(|t| t.1).collect()
}

/// 点 1 つ (インスタンス)。p.w = 種類 (0 壁面 / 1 屋上 / 2 人 / 3 車 / 4 路面)。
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

/// city.wgsl に渡す値。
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
    /// 壁の歌詞: 現れた量 (左から 0..1), 濃さ, 予備, 予備
    pub lyric: [f32; 4],
    /// 停電: 暗さ (0..1), 点灯の前線 (カメラからの距離。これより遠い所から明かりが戻る), 予備, 予備
    pub power: [f32; 4],
    /// 飛行ルート: 向き x, z, 郊外の始まり, 夜明け (0..1)
    pub route: [f32; 4],
    /// 画面からワールドへの逆行列 (夜明けの空を描くため)
    pub inv_view_proj: [[f32; 4]; 4],
    /// 区画を敷く中心 (x, z)。望遠・ドリーズームで遠くを見るときは見ている方へずらす (奥のビルが途切れないように)。
    /// z = 今の光の強さ (広がりきると薄くなって消える), w = 予備
    pub focus: [f32; 4],
    /// 歌詞をカメラに合わせて動かす量 (ワールド xyz), 大きさの倍率
    pub lyric_move: [f32; 4],
    /// 歌詞の大きさを変えるときの中心 (ワールド xyz, 予備)
    pub lyric_pivot: [f32; 4],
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
        }
    }
    pub fn hud_label(self) -> &'static str {
        match self {
            CityPalette::Standard => "STD",
            CityPalette::NightVision => "NV",
            CityPalette::Blueprint => "BLUEPRINT",
            CityPalette::Crimson => "ALERT",
            CityPalette::Mono => "MONO",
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
        }
    }
}

/// セクションの性格から、走査の形・描き方・配色を選ぶ (同じ曲なら毎回同じ)。
fn pick_style(i: usize, kind: SectionKind, energy: f32, minor: bool, h: [f32; 3]) -> (ScanShape, RenderStyle, CityPalette) {
    use CityPalette as P;
    use RenderStyle as R;
    use ScanShape as S;
    let pick = |opts: &[(f32, u8)], x: f32| -> u8 {
        let total: f32 = opts.iter().map(|o| o.0).sum();
        let mut acc = 0.0;
        for o in opts {
            acc += o.0 / total;
            if x <= acc {
                return o.1;
            }
        }
        opts[0].1
    };
    // 最初の走査は街を組み上げるので、いつもの形と描き方で
    if i == 0 {
        let _ = minor;
        return (S::Radial, R::Solid, P::Standard);
    }
    let shape = match kind {
        SectionKind::Build => pick(&[(0.6, 2), (0.25, 1), (0.15, 0)], h[0]),
        SectionKind::Chorus | SectionKind::Climax => pick(&[(0.6, 0), (0.25, 1), (0.15, 2)], h[0]),
        SectionKind::Break | SectionKind::Bridge => pick(&[(0.5, 1), (0.25, 2), (0.25, 0)], h[0]),
        _ => pick(&[(0.45, 0), (0.35, 1), (0.2, 2)], h[0]),
    };
    // 透視 (面を描かない) は見づらいので区間全体には使わない。山場のキックの瞬間だけ (frame で切り替える)
    let render = match kind {
        SectionKind::Build => pick(&[(0.4, 3), (0.35, 0), (0.25, 4)], h[1]),
        SectionKind::Chorus | SectionKind::Climax => {
            if energy > 0.7 {
                pick(&[(0.5, 0), (0.3, 4), (0.2, 2)], h[1])
            } else {
                pick(&[(0.35, 0), (0.25, 4), (0.2, 3), (0.2, 2)], h[1])
            }
        }
        SectionKind::Break | SectionKind::Bridge => pick(&[(0.55, 2), (0.45, 3)], h[1]),
        SectionKind::Outro => pick(&[(0.6, 2), (0.4, 0)], h[1]),
        _ => pick(&[(0.45, 0), (0.3, 3), (0.25, 4)], h[1]),
    };
    // 短調は冷たい色・暗視寄り、長調は標準・青焼き寄り。山場は警戒色も
    let palette = match kind {
        SectionKind::Chorus | SectionKind::Climax => pick(if minor { &[(0.5, 0), (0.3, 3), (0.2, 2)] } else { &[(0.6, 0), (0.25, 2), (0.15, 3)] }, h[2]),
        SectionKind::Break | SectionKind::Bridge | SectionKind::Outro => {
            pick(if minor { &[(0.4, 1), (0.35, 4), (0.25, 2)] } else { &[(0.4, 2), (0.35, 4), (0.25, 1)] }, h[2])
        }
        _ => pick(if minor { &[(0.45, 0), (0.3, 1), (0.25, 2)] } else { &[(0.5, 0), (0.35, 2), (0.15, 4)] }, h[2]),
    };
    let shape = [S::Radial, S::Linear, S::Rise][shape as usize];
    let render = [R::Solid, R::XRay, R::Lidar, R::Contour, R::Spectrum][render as usize];
    let palette = [P::Standard, P::NightVision, P::Blueprint, P::Crimson, P::Mono][palette as usize];
    (shape, render, palette)
}

impl Default for CityUniform {
    fn default() -> Self {
        Self::zeroed()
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
        // 山場ほど高く、長いセクションほど広い高層街に (エネルギーの高い順に最大 5 か所)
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
        Self { height, clusters, block, lot, spire, parks, avenues, cars, pace, rail_swing }
    }
}

pub struct CityGeometry {
    pub seed: u32,
    /// 街の作り (確認・テスト用に残す)
    #[allow(dead_code)]
    pub profile: CityProfile,
    pub segs: Vec<CitySeg>,
    pub points: Vec<CityPoint>,
    pub faces: Vec<CityVert>,
    pub streets: Vec<Street>,
    pub landmarks: Vec<Landmark>,
    /// 高さ地図 (HMAP×HMAP、1 マス = 1 単位、区画の繰り返しで端がつながる)。
    /// 建物の屋上の高さを少し外側まで広げてならしたもの。カメラがビルを突き抜けないように使う
    hmap: Vec<f32>,
    /// いちばん高い建物の屋上
    pub max_height: f32,
    /// 地面に建つ建物の箱 (x0, x1, z0, z1, 屋上の高さ)。歌詞を刻む壁を選ぶのに使う
    pub walls: Vec<[f32; 5]>,
    /// 屋上の高さ (ならさない。0.5 単位のマス)。歌詞を街に投影するときに使う
    roofs: Vec<f32>,
    /// 線路 2 本の形 (中心, うねりの大きさ, 周波数, 位相)。電車を走らせるのに使う
    rails: [[f32; 4]; 2],
}

const HMAP: usize = (2.0 * WORLD) as usize;

impl CityGeometry {
    /// (x, z) の建物の高さ (周りに少し余裕を持たせ、なめらかにしたもの)
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        if self.hmap.is_empty() {
            return 0.0;
        }
        let n = HMAP as i64;
        let fx = x + WORLD - 0.5;
        let fz = z + WORLD - 0.5;
        let (ix, iz) = (fx.floor(), fz.floor());
        let (tx, tz) = (fx - ix, fz - iz);
        let at = |i: i64, j: i64| self.hmap[(i.rem_euclid(n) * n + j.rem_euclid(n)) as usize];
        let (i, j) = (ix as i64, iz as i64);
        let a = at(i, j) + (at(i + 1, j) - at(i, j)) * tx;
        let b = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * tx;
        a + (b - a) * tz
    }
}

const ROOF_RES: usize = 2 * HMAP;

/// 屋上の高さの地図 (ならさない)
fn build_roofs(boxes: &[[f32; 5]]) -> Vec<f32> {
    let n = ROOF_RES as i64;
    let k = ROOF_RES as f32 / (2.0 * WORLD);
    let mut m = vec![0.0f32; ROOF_RES * ROOF_RES];
    for b in boxes {
        let (i0, i1) = (((b[0] + WORLD) * k).ceil() as i64, ((b[1] + WORLD) * k).floor() as i64);
        let (j0, j1) = (((b[2] + WORLD) * k).ceil() as i64, ((b[3] + WORLD) * k).floor() as i64);
        for i in i0..=i1 {
            for j in j0..=j1 {
                let idx = (i.rem_euclid(n) * n + j.rem_euclid(n)) as usize;
                m[idx] = m[idx].max(b[4]);
            }
        }
    }
    m
}

impl CityGeometry {
    /// (x, z) の真下の屋上 (建物が無ければ地面 0)
    /// `o` から向き `d` (長さ 1) へ進んで、最初に建物か地面に当たるまでの距離 (`max` までに当たらなければ None)
    pub fn ray_hit(&self, o: [f32; 3], d: [f32; 3], max: f32) -> Option<f32> {
        let mut t = 0.3f32;
        while t < max {
            let p = add(o, scale(d, t));
            if p[1] <= 0.0 {
                return Some(if d[1] < -1e-4 { (-o[1] / d[1]).clamp(0.0, t) } else { t });
            }
            if self.roof_at(p[0], p[2]) > p[1] {
                return Some(t);
            }
            // 近くは細かく、遠くは粗く (屋上の地図は 0.5 単位)
            t += 0.25 + t * 0.008;
        }
        None
    }

    /// 光線 `o + d t` が最初に当たる所を細かく求め直した距離と、その面の向き (屋上・路面は上、壁は x か z の向き)
    fn hit_face(&self, o: [f32; 3], d: [f32; 3], max: f32) -> Option<(f32, [f32; 3])> {
        let t1 = self.ray_hit(o, d, max)?;
        let inside = |t: f32| {
            let p = add(o, scale(d, t));
            p[1] <= 0.0 || self.roof_at(p[0], p[2]) > p[1]
        };
        // 当たる直前の外側から二分して、面の位置を 1 cm ほどまで詰める
        let (mut a, mut b) = ((t1 - 0.3 - t1 * 0.008).max(0.0), t1);
        if inside(a) {
            a = 0.0;
        }
        for _ in 0..14 {
            let m = (a + b) * 0.5;
            if inside(m) { b = m } else { a = m }
        }
        let h = add(o, scale(d, a));
        if h[1] < 0.05 {
            return Some((a, [0.0, 1.0, 0.0]));
        }
        let q = add(o, scale(d, b + 0.02));
        // 屋上か: 少し下がっても同じ高さの屋根の中なら、上から当たっている
        let roof = self.roof_at(q[0], q[2]);
        if (h[1] - roof).abs() < 0.12 && d[1] < 0.0 {
            return Some((a, [0.0, 1.0, 0.0]));
        }
        // 壁: x と z のどちらの向きに建物から抜けているか
        let sx = if d[0] > 0.0 { -1.0 } else { 1.0 };
        let sz = if d[2] > 0.0 { -1.0 } else { 1.0 };
        let out_x = self.roof_at(q[0] + sx * 0.6, q[2]) <= h[1];
        let out_z = self.roof_at(q[0], q[2] + sz * 0.6) <= h[1];
        let n = match (out_x, out_z) {
            (true, false) => [sx, 0.0, 0.0],
            (false, true) => [0.0, 0.0, sz],
            _ if d[0].abs() > d[2].abs() => [sx, 0.0, 0.0],
            _ => [0.0, 0.0, sz],
        };
        Some((a, n))
    }

    /// 刻み継ぐ 1 語を置く 1 枚の平面 (面の上の点, 法線)。字が複数の壁や段差にまたがって割れないよう、
    /// 語の真ん中の光が当たる壁・屋上・路面の平面に語全体を刻む (面からはみ出す所はその平面のまま宙に出る)。
    /// その面が斜めすぎるか、ほかのビルに隠れるときは、壁の手前にカメラへ向けた平面を立てる
    pub fn relay_plane(&self, cam: &ProjCam, panel: &LyricWall) -> ([f32; 3], [f32; 3]) {
        let far = if panel.vertical { 90.0 } else { 40.0 };
        let c = panel.center();
        let dir_c = norm(sub(c, cam.eye));
        let probes: Vec<[f32; 3]> = (0..7)
            .flat_map(|i| (0..3).map(move |j| (0.12 + 0.76 * i as f32 / 6.0, 0.2 + 0.3 * j as f32)))
            .map(|(u, v)| add(panel.origin, add(scale(panel.right, panel.width * u), scale(panel.up, panel.height * v))))
            .collect();
        let seen = |o: [f32; 3], n: [f32; 3]| -> f32 {
            let mut ok = 0;
            for &p in &probes {
                let d = norm(sub(p, cam.eye));
                let dn = dot(d, n);
                if dn.abs() < 1e-3 {
                    continue;
                }
                let t = dot(sub(o, cam.eye), n) / dn;
                if !(0.8..160.0).contains(&t) {
                    continue;
                }
                if self.ray_hit(cam.eye, d, t - 0.35).is_none() {
                    ok += 1;
                }
            }
            ok as f32 / probes.len() as f32
        };
        let hit = self.hit_face(cam.eye, dir_c, 160.0);
        let dist = hit.map_or(far, |h| h.0).clamp(6.0, far);
        if let Some((t, n)) = hit {
            let facing = -dot(dir_c, n);
            // 縦書きは立った面 (壁) だけ。屋上や路面に寝かせない
            if facing > 0.35 && !(panel.vertical && n[1].abs() > 0.5) {
                let o = add(add(cam.eye, scale(dir_c, t)), scale(n, 0.12));
                if seen(o, n) >= 0.85 {
                    return (o, n);
                }
            }
        }
        // 壁の手前にカメラへ向けた平面を立てる。手前のビルに隠れるなら、隠れない所まで手前に寄せる。
        // 縦書きは看板のように垂直に立てる (カメラが見下ろしていても傾けない)
        let facing_n = if panel.vertical {
            let h = [-dir_c[0], 0.0, -dir_c[2]];
            if len(h) > 0.2 { norm(h) } else { scale(dir_c, -1.0) }
        } else {
            scale(dir_c, -1.0)
        };
        let mut best = (-1.0f32, ([0.0f32; 3], [0.0f32; 3]));
        for k in [1.0f32, 0.75, 0.55, 0.4, 0.28] {
            let d = ((dist - 0.6) * k).max(5.0);
            let plane = (add(cam.eye, scale(dir_c, d)), facing_n);
            let v = seen(plane.0, plane.1);
            if v >= 0.9 {
                return plane;
            }
            if v > best.0 + 0.05 {
                best = (v, plane);
            }
        }
        best.1
    }

    /// 歌詞の点 `p` (カメラ `cam` の前の仮の面の上) を、平面 (o, n) へ `cam` から映した位置と、点の間隔の倍率 (地面より下に出ることもある)
    pub fn project_on_plane(cam: &ProjCam, plane: ([f32; 3], [f32; 3]), p: [f32; 3]) -> Option<([f32; 3], f32)> {
        let (o, n) = plane;
        let d = sub(p, cam.eye);
        let l = len(d).max(1e-3);
        let dir = scale(d, 1.0 / l);
        let dn = dot(dir, n);
        if dn.abs() < 0.05 {
            return None;
        }
        let t = dot(sub(o, cam.eye), n) / dn;
        if !(0.5..200.0).contains(&t) {
            return None;
        }
        Some((add(cam.eye, scale(dir, t)), t / l))
    }

    /// 時刻 `t` に線路を走っている電車の線画 (区画の座標。区画ごとに敷き直して描く)。
    /// 電車はときどき (およそ 20 秒おきに 2 本の線路を交互に) 現れ、街を横切って去る。走っていなければ空
    pub fn train_segs(&self, t: f64) -> Vec<CitySeg> {
        const PERIOD: f64 = 20.0;
        const RUN: f64 = 13.0;
        const SPEED: f32 = 20.0;
        const CARS: usize = 7;
        const CAR_LEN: f32 = 3.6;
        const GAP: f32 = 0.5;
        let mut out = Vec::new();
        if t < 0.0 || self.walls.is_empty() {
            return out;
        }
        let k = (t / PERIOD).floor() as u32;
        let start = k as f64 * PERIOD + hash01(self.seed ^ 0x7A1A, k) as f64 * (PERIOD - RUN);
        let age = t - start;
        if !(0.0..RUN).contains(&age) {
            return out;
        }
        let ri = (k as usize + self.seed as usize) % 2;
        let rp = self.rails[ri];
        let dir = if hash01(self.seed ^ 0x51DE, k) < 0.5 { 1.0 } else { -1.0 };
        let s0 = (hash01(self.seed ^ 0xC0DE, k) - 0.5) * 2.0 * WORLD;
        let head = s0 + dir * SPEED * age as f32;
        // 線路の上の点 (区画の端を越えても続くよう、繰り返しの分を足す)
        let at = |sv: f32| -> [f32; 2] {
            let w = (sv + WORLD).rem_euclid(2.0 * WORLD) - WORLD;
            let c = rail_curve(ri, w, rp);
            let shift = sv - w;
            if ri == 0 { [c[0] + shift, c[1]] } else { [c[0], c[1] + shift] }
        };
        let (hw, y0, y1) = (0.62f32, 0.12f32, 1.25f32);
        for car in 0..CARS {
            let sa = head - dir * (car as f32 * (CAR_LEN + GAP));
            let sb = sa - dir * CAR_LEN;
            let (a, b) = (at(sa), at(sb));
            let (dx, dz) = (a[0] - b[0], a[1] - b[1]);
            let l = (dx * dx + dz * dz).sqrt().max(1e-4);
            let (nx, nz) = (-dz / l * hw, dx / l * hw);
            let corner = |p: [f32; 2], side: f32, y: f32| [p[0] + nx * side, y, p[1] + nz * side];
            let mut edge = |p: [f32; 3], q: [f32; 3]| out.push(CitySeg { a: [p[0], p[1], p[2], LAYER_RAIL], b: [q[0], q[1], q[2], 5.0], c: [0.0; 4] });
            for y in [y0, y1] {
                for side in [-1.0f32, 1.0] {
                    edge(corner(a, side, y), corner(b, side, y));
                }
                edge(corner(a, -1.0, y), corner(a, 1.0, y));
                edge(corner(b, -1.0, y), corner(b, 1.0, y));
            }
            for side in [-1.0f32, 1.0] {
                edge(corner(a, side, y0), corner(a, side, y1));
                edge(corner(b, side, y0), corner(b, side, y1));
                // 窓の並び
                let ym = y0 + (y1 - y0) * 0.62;
                edge(corner(a, side, ym), corner(b, side, ym));
            }
        }
        out
    }

    pub fn roof_at(&self, x: f32, z: f32) -> f32 {
        if self.roofs.is_empty() {
            return 0.0;
        }
        let n = ROOF_RES as i64;
        let k = ROOF_RES as f32 / (2.0 * WORLD);
        let (i, j) = (((x + WORLD) * k).round() as i64, ((z + WORLD) * k).round() as i64);
        self.roofs[(i.rem_euclid(n) * n + j.rem_euclid(n)) as usize]
    }
}

/// 建物の箱 (x0, x1, z0, z1, 屋上の高さ) から高さ地図を作る
fn build_hmap(boxes: &[[f32; 5]]) -> Vec<f32> {
    let n = HMAP;
    let mut m = vec![0.0f32; n * n];
    let margin = 1.3;
    for b in boxes {
        let (i0, i1) = (((b[0] - margin + WORLD).floor()) as i64, ((b[1] + margin + WORLD).ceil()) as i64);
        let (j0, j1) = (((b[2] - margin + WORLD).floor()) as i64, ((b[3] + margin + WORLD).ceil()) as i64);
        for i in i0..i1 {
            for j in j0..j1 {
                let k = (i.rem_euclid(n as i64) as usize) * n + j.rem_euclid(n as i64) as usize;
                m[k] = m[k].max(b[4]);
            }
        }
    }
    // 3×3 でならす (屋上の縁で高さが急に跳ねないように)
    let mut out = vec![0.0f32; n * n];
    for i in 0..n {
        for j in 0..n {
            let mut sum = 0.0;
            for di in [n - 1, 0, 1] {
                for dj in [n - 1, 0, 1] {
                    sum += m[((i + di) % n) * n + (j + dj) % n];
                }
            }
            out[i * n + j] = sum / 9.0;
        }
    }
    out
}

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

fn hash01(a: u32, b: u32) -> f32 {
    (hash_u32(a.wrapping_mul(0x9e37_79b9) ^ hash_u32(b)) >> 8) as f32 / (1u32 << 24) as f32
}

/// 線路の中心線 (x を -WORLD..WORLD で動かしたときの z、またはその逆)。
fn rail_curve(i: usize, s: f32, p: [f32; 4]) -> [f32; 2] {
    let w = p[0] + p[1] * (s * p[2] + p[3]).sin();
    if i == 0 { [s, w] } else { [w, s] }
}

/// 線路のうねりの周波数。街の繰り返し (2×WORLD) で端がつながるよう、周期を区画の 1/1 か 1/2 にする
fn rail_freq(rng: &mut Rng) -> f32 {
    let n = if rng.next() < 0.5 { 1.0 } else { 2.0 };
    n * std::f32::consts::PI / WORLD
}

/// 点から線分までの距離。
fn dist_seg(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let l2 = (dx * dx + dz * dz).max(1e-6);
    let k = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / l2).clamp(0.0, 1.0);
    let (qx, qz) = (a[0] + dx * k - p[0], a[1] + dz * k - p[1]);
    (qx * qx + qz * qz).sqrt()
}

/// 点群の上限 (壁面・屋上・路面)。GPU の負担を抑える
const MAX_POINTS: usize = 130_000;
const AGENTS: usize = 6000;

impl CityGeometry {
    /// 曲の種から街を組み立てる。同じ種なら毎回同じ街。
    pub fn generate(seed: u32, prof: &CityProfile) -> Self {
        let mut rng = Rng(hash_u32(seed) | 1);
        let mut segs: Vec<CitySeg> = Vec::with_capacity(48_000);
        let mut points: Vec<CityPoint> = Vec::with_capacity(MAX_POINTS + AGENTS);
        let mut faces: Vec<CityVert> = Vec::with_capacity(40_000);
        let mut streets: Vec<Street> = Vec::new();
        let seg = |segs: &mut Vec<CitySeg>, a: [f32; 3], b: [f32; 3], layer: f32, kind: f32| {
            segs.push(CitySeg { a: [a[0], a[1], a[2], layer], b: [b[0], b[1], b[2], kind], c: [0.0; 4] });
        };

        // ── 街路の格子 (間隔に揺らぎ。何本かに 1 本は大通り) ──
        let grid = |rng: &mut Rng| {
            let mut v = vec![-WORLD];
            let mut x = -WORLD;
            loop {
                x += rng.range(8.5, 15.0) * prof.block;
                if x > WORLD - 6.0 {
                    break;
                }
                v.push(x);
            }
            v.push(WORLD);
            v
        };
        let xs = grid(&mut rng);
        let zs = grid(&mut rng);
        let mut wide_x: Vec<f32> = xs.iter().enumerate().map(|(i, _)| if i % 3 == 1 || rng.next() < prof.avenues { 3.0 } else { 1.6 }).collect();
        let mut wide_z: Vec<f32> = zs.iter().enumerate().map(|(i, _)| if i % 3 == 2 || rng.next() < prof.avenues { 3.0 } else { 1.6 }).collect();
        // 街は 2×WORLD ごとに繰り返して敷き詰める (無限に続いて見えるように)。
        // 端の通りは隣の区画の最初の通りと同じものなので、幅をそろえて 1 本だけ描く
        let (lx, lz) = (wide_x.len() - 1, wide_z.len() - 1);
        wide_x[lx] = wide_x[0];
        wide_z[lz] = wide_z[0];
        for (i, &x) in xs.iter().enumerate().take(lx) {
            streets.push(Street { a: [x, -WORLD], b: [x, WORLD], width: wide_x[i] });
        }
        for (i, &z) in zs.iter().enumerate().take(lz) {
            streets.push(Street { a: [-WORLD, z], b: [WORLD, z], width: wide_z[i] });
        }

        // ── 線路 2 本 (ゆるい曲線、複線) ──
        let rail_params: [[f32; 4]; 2] = [
            [rng.range(-0.4, 0.4) * WORLD, rng.range(4.0, 12.0) * prof.rail_swing, rail_freq(&mut rng), rng.range(0.0, std::f32::consts::TAU)],
            [rng.range(-0.4, 0.4) * WORLD, rng.range(4.0, 12.0) * prof.rail_swing, rail_freq(&mut rng), rng.range(0.0, std::f32::consts::TAU)],
        ];
        let mut rail_pts: Vec<[f32; 2]> = Vec::new();
        for (ri, rp) in rail_params.iter().enumerate() {
            let n = 96;
            let mut prev: Option<[f32; 2]> = None;
            for k in 0..=n {
                let s = -WORLD + 2.0 * WORLD * k as f32 / n as f32;
                let c = rail_curve(ri, s, *rp);
                rail_pts.push(c);
                if let Some(p) = prev {
                    let (dx, dz) = (c[0] - p[0], c[1] - p[1]);
                    let l = (dx * dx + dz * dz).sqrt().max(1e-4);
                    let (nx, nz) = (-dz / l, dx / l);
                    for off in [-0.55f32, -0.25, 0.25, 0.55] {
                        seg(&mut segs, [p[0] + nx * off, 0.05, p[1] + nz * off], [c[0] + nx * off, 0.05, c[1] + nz * off], LAYER_RAIL, 3.0);
                    }
                    // 枕木の代わりに細かい横線
                    if k % 2 == 0 {
                        seg(&mut segs, [c[0] - nx * 0.7, 0.04, c[1] - nz * 0.7], [c[0] + nx * 0.7, 0.04, c[1] + nz * 0.7], LAYER_RAIL, 3.0);
                    }
                }
                prev = Some(c);
            }
        }
        let near_rail = |p: [f32; 2], r: f32| rail_pts.iter().any(|q| (q[0] - p[0]).abs() < r && (q[1] - p[1]).abs() < r);

        // ── 道路 (縁石の 2 本線) と地図の格子 ──
        for st in &streets {
            let (dx, dz) = (st.b[0] - st.a[0], st.b[1] - st.a[1]);
            let l = (dx * dx + dz * dz).sqrt().max(1e-4);
            let (nx, nz) = (-dz / l, dx / l);
            let n = (l / 6.0).ceil() as usize;
            for k in 0..n {
                let (u0, u1) = (k as f32 / n as f32, (k + 1) as f32 / n as f32);
                let p0 = [st.a[0] + dx * u0, st.a[1] + dz * u0];
                let p1 = [st.a[0] + dx * u1, st.a[1] + dz * u1];
                for side in [-1.0f32, 1.0] {
                    let o = side * st.width * 0.5;
                    seg(&mut segs, [p0[0] + nx * o, 0.02, p0[1] + nz * o], [p1[0] + nx * o, 0.02, p1[1] + nz * o], LAYER_ROAD, 2.0);
                }
                // 大通りの中央の破線
                if st.width > 2.5 && k % 2 == 0 {
                    seg(&mut segs, [p0[0], 0.02, p0[1]], [(p0[0] + p1[0]) * 0.5, 0.02, (p0[1] + p1[1]) * 0.5], LAYER_ROAD, 2.0);
                }
            }
        }
        // 地図の格子 (区画の繰り返しで切れ目なくつながる間隔)
        for k in 0..6 {
            let g = -WORLD + 2.0 * WORLD * k as f32 / 6.0;
            seg(&mut segs, [g, 0.0, -WORLD], [g, 0.0, WORLD], LAYER_ROAD, 4.0);
            seg(&mut segs, [-WORLD, 0.0, g], [WORLD, 0.0, g], LAYER_ROAD, 4.0);
        }

        // ── 建物 ──
        // 高層が集まる中心 (曲のセクションごとに 1 か所。山場ほど高い)。
        // 区画の繰り返しの境目をまたいでも途切れないよう、距離は周期で測る
        let centers: Vec<([f32; 2], f32, f32)> = prof
            .clusters
            .iter()
            .map(|&(k, spread)| ([rng.range(-0.8, 0.8) * WORLD, rng.range(-0.8, 0.8) * WORLD], rng.range(10.0, 18.0) * spread, k))
            .collect();
        let wrap = |d: f32| d - (d / (2.0 * WORLD)).round() * 2.0 * WORLD;
        let density = |p: [f32; 2]| {
            centers.iter().map(|(c, r, k)| k * (-(wrap(p[0] - c[0]).powi(2) + wrap(p[1] - c[1]).powi(2)) / (2.0 * r * r)).exp()).fold(0.0f32, f32::max).min(1.6)
        };
        struct Bld {
            x0: f32,
            x1: f32,
            z0: f32,
            z1: f32,
            y0: f32,
            y1: f32,
            id: u32,
        }
        let mut blds: Vec<Bld> = Vec::new();
        let mut id = 0u32;
        for i in 0..xs.len() - 1 {
            for j in 0..zs.len() - 1 {
                let bx0 = xs[i] + wide_x[i] * 0.5 + 0.4;
                let bx1 = xs[i + 1] - wide_x[i + 1] * 0.5 - 0.4;
                let bz0 = zs[j] + wide_z[j] * 0.5 + 0.4;
                let bz1 = zs[j + 1] - wide_z[j + 1] * 0.5 - 0.4;
                if bx1 - bx0 < 2.0 || bz1 - bz0 < 2.0 {
                    continue;
                }
                // 公園・広場 (建物を置かない)
                if rng.next() < prof.parks {
                    continue;
                }
                let nx = ((bx1 - bx0) / (rng.range(3.5, 7.0) * prof.lot)).round().max(1.0) as usize;
                let nz = ((bz1 - bz0) / (rng.range(3.5, 7.0) * prof.lot)).round().max(1.0) as usize;
                for a in 0..nx {
                    for b in 0..nz {
                        let lx0 = bx0 + (bx1 - bx0) * a as f32 / nx as f32;
                        let lx1 = bx0 + (bx1 - bx0) * (a + 1) as f32 / nx as f32;
                        let lz0 = bz0 + (bz1 - bz0) * b as f32 / nz as f32;
                        let lz1 = bz0 + (bz1 - bz0) * (b + 1) as f32 / nz as f32;
                        let ins = rng.range(0.18, 0.55);
                        let (x0, x1, z0, z1) = (lx0 + ins, lx1 - ins, lz0 + ins, lz1 - ins);
                        if x1 - x0 < 0.8 || z1 - z0 < 0.8 {
                            continue;
                        }
                        let c = [(x0 + x1) * 0.5, (z0 + z1) * 0.5];
                        if near_rail(c, 2.6) {
                            continue;
                        }
                        let d = density(c);
                        let r = rng.next();
                        let h = (0.6 + 2.2 * rng.next() + d * 30.0 * r.powf(1.6) + if r > 0.985 { 12.0 } else { 0.0 }) * prof.height;
                        blds.push(Bld { x0, x1, z0, z1, y0: 0.0, y1: h, id });
                        // 高い建物は上に細い塔を載せる
                        if h > 9.0 && rng.next() < 0.2 + 0.6 * prof.spire {
                            let k = rng.range(0.15, 0.32);
                            let (w, dd) = ((x1 - x0) * k, (z1 - z0) * k);
                            blds.push(Bld { x0: x0 + w, x1: x1 - w, z0: z0 + dd, z1: z1 - dd, y0: h, y1: h + h * rng.range(0.1, 0.25 + 0.35 * prof.spire), id });
                        }
                        id += 1;
                    }
                }
            }
        }

        // スペアナの帯域: 高い建物ほど高い音。並べ替えはせず、高さの順位に少し揺らぎを足して割り当てる
        let mut top_of: std::collections::HashMap<u32, f32> = std::collections::HashMap::new();
        for b in &blds {
            let e = top_of.entry(b.id).or_insert(0.0);
            *e = e.max(b.y1);
        }
        let mut tops: Vec<f32> = top_of.values().copied().collect();
        tops.sort_by(f32::total_cmp);
        let band_of = |id: u32| -> (f32, f32) {
            let top = top_of.get(&id).copied().unwrap_or(1.0);
            let q = tops.partition_point(|&x| x < top) as f32 / tops.len().max(1) as f32;
            let band = (q * (SPEC_BANDS as f32 - 1.0) + (hash01(id, 41) - 0.5) * 3.0).round().clamp(0.0, SPEC_BANDS as f32 - 1.0);
            (top, band)
        };

        // 建物の稜線・階の線・面
        let floor = 1.1f32;
        for bd in &blds {
            let (top, band) = band_of(bd.id);
            let seg_from = segs.len();
            let (x0, x1, z0, z1, y0, y1) = (bd.x0, bd.x1, bd.z0, bd.z1, bd.y0, bd.y1);
            let c = [[x0, z0], [x1, z0], [x1, z1], [x0, z1]];
            for k in 0..4 {
                let (p, q) = (c[k], c[(k + 1) % 4]);
                seg(&mut segs, [p[0], y0, p[1]], [q[0], y0, q[1]], LAYER_BUILDING, 0.0);
                seg(&mut segs, [p[0], y1, p[1]], [q[0], y1, q[1]], LAYER_BUILDING, 0.0);
                seg(&mut segs, [p[0], y0, p[1]], [p[0], y1, p[1]], LAYER_BUILDING, 0.0);
            }
            let h = y1 - y0;
            let n_floor = ((h / floor).floor() as usize).min(18);
            if n_floor >= 2 {
                let step = h / (n_floor as f32);
                for f in 1..n_floor {
                    let y = y0 + step * f as f32;
                    for k in 0..4 {
                        let (p, q) = (c[k], c[(k + 1) % 4]);
                        seg(&mut segs, [p[0], y, p[1]], [q[0], y, q[1]], LAYER_BUILDING, 1.0);
                    }
                }
            }
            for s in &mut segs[seg_from..] {
                s.c = [top, band, 0.0, 0.0];
            }
            let r = hash01(bd.id, 7);
            let mut quad = |a: [f32; 3], b: [f32; 3], cc: [f32; 3], d: [f32; 3]| {
                for v in [a, b, cc, a, cc, d] {
                    faces.push(CityVert { p: [v[0], v[1], v[2], r], b: [top, band, 0.0, 0.0] });
                }
            };
            quad([x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]);
            quad([x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]);
            quad([x1, y0, z1], [x0, y0, z1], [x0, y1, z1], [x1, y1, z1]);
            quad([x0, y0, z1], [x0, y0, z0], [x0, y1, z0], [x0, y1, z1]);
            quad([x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]);
        }

        // 壁面・屋上の点 (走査が通った直後に光の粒として見せる)。上限に収まるよう間隔を決める
        let area: f32 = blds.iter().map(|b| 2.0 * ((b.x1 - b.x0) + (b.z1 - b.z0)) * (b.y1 - b.y0) + (b.x1 - b.x0) * (b.z1 - b.z0)).sum();
        let street_len: f32 = streets.iter().map(|s| ((s.b[0] - s.a[0]).powi(2) + (s.b[1] - s.a[1]).powi(2)).sqrt() * s.width).sum();
        let sp = ((area + street_len) / (MAX_POINTS as f32 * 0.92)).sqrt().max(0.32);
        for bd in &blds {
            let faces4 = [
                ([bd.x0, bd.z0], [bd.x1, bd.z0], [0.0, -1.0]),
                ([bd.x1, bd.z0], [bd.x1, bd.z1], [1.0, 0.0]),
                ([bd.x1, bd.z1], [bd.x0, bd.z1], [0.0, 1.0]),
                ([bd.x0, bd.z1], [bd.x0, bd.z0], [-1.0, 0.0]),
            ];
            let h = bd.y1 - bd.y0;
            for (a, b, n) in faces4 {
                let w = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
                let (nc, nr) = ((w / sp).ceil() as usize, (h / sp).ceil() as usize);
                for ci in 0..nc {
                    for ri in 0..nr {
                        if points.len() >= MAX_POINTS {
                            break;
                        }
                        let u = (ci as f32 + rng.range(0.2, 0.8)) / nc as f32;
                        let y = bd.y0 + (ri as f32 + rng.range(0.2, 0.8)) / nr as f32 * h;
                        let x = a[0] + (b[0] - a[0]) * u + n[0] * 0.03;
                        let z = a[1] + (b[1] - a[1]) * u + n[1] * 0.03;
                        points.push(CityPoint { p: [x, y, z, 0.0], v: [n[0], n[1], rng.next(), LAYER_BUILDING] });
                    }
                }
            }
            let (nc, nr) = (((bd.x1 - bd.x0) / sp).ceil() as usize, ((bd.z1 - bd.z0) / sp).ceil() as usize);
            for ci in 0..nc {
                for ri in 0..nr {
                    if points.len() >= MAX_POINTS {
                        break;
                    }
                    let x = bd.x0 + (ci as f32 + rng.range(0.2, 0.8)) / nc as f32 * (bd.x1 - bd.x0);
                    let z = bd.z0 + (ri as f32 + rng.range(0.2, 0.8)) / nr as f32 * (bd.z1 - bd.z0);
                    points.push(CityPoint { p: [x, bd.y1 + 0.02, z, 1.0], v: [0.0, 0.0, rng.next(), LAYER_BUILDING] });
                }
            }
        }
        // 路面の点
        for st in &streets {
            let (dx, dz) = (st.b[0] - st.a[0], st.b[1] - st.a[1]);
            let l = (dx * dx + dz * dz).sqrt().max(1e-4);
            let (nx, nz) = (-dz / l, dx / l);
            let n = (l * st.width / (sp * sp)) as usize;
            for _ in 0..n {
                if points.len() >= MAX_POINTS {
                    break;
                }
                let u = rng.next();
                let o = (rng.next() - 0.5) * st.width;
                points.push(CityPoint { p: [st.a[0] + dx * u + nx * o, 0.03, st.a[1] + dz * u + nz * o, 4.0], v: [0.0, 0.0, rng.next(), LAYER_ROAD] });
            }
        }

        // 人と車 (道路に沿って行き来する)
        for _ in 0..AGENTS {
            let st = streets[(rng.next() * streets.len() as f32) as usize % streets.len()];
            let car = rng.next() < prof.cars;
            let (dx, dz) = (st.b[0] - st.a[0], st.b[1] - st.a[1]);
            let l = (dx * dx + dz * dz).sqrt().max(1e-4);
            let (nx, nz) = (-dz / l, dx / l);
            // 人は歩道 (縁の近く)、車は車道
            let o = if car { (rng.next() - 0.5) * st.width * 0.7 } else { (if rng.next() < 0.5 { -0.5 } else { 0.5 }) * st.width * rng.range(0.8, 1.15) };
            let u0 = rng.next();
            let span = rng.range(0.08, 0.35);
            let u1 = (u0 + span * if rng.next() < 0.5 { -1.0 } else { 1.0 }).clamp(0.0, 1.0);
            let a = [st.a[0] + dx * u0 + nx * o, st.a[1] + dz * u0 + nz * o];
            let b = [st.a[0] + dx * u1 + nx * o, st.a[1] + dz * u1 + nz * o];
            let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt().max(0.5);
            let speed = if car { rng.range(2.5, 5.5) } else { rng.range(0.25, 0.6) } * prof.pace / len;
            points.push(CityPoint { p: [a[0], 0.12, a[1], if car { 3.0 } else { 2.0 }], v: [b[0], b[1], speed, rng.next()] });
        }

        // 目印: 高い建物の屋上
        let mut tall: Vec<&Bld> = blds.iter().filter(|b| b.y0 == 0.0).collect();
        tall.sort_by(|a, b| b.y1.total_cmp(&a.y1));
        let mut landmarks: Vec<Landmark> = Vec::new();
        for b in tall {
            let c = [(b.x0 + b.x1) * 0.5, (b.z0 + b.z1) * 0.5];
            // 近すぎる目印は省く (起点がばらけるように)
            if landmarks.iter().any(|l| (l.pos[0] - c[0]).powi(2) + (l.pos[2] - c[1]).powi(2) < 18.0 * 18.0) {
                continue;
            }
            let top = blds.iter().filter(|x| x.id == b.id).map(|x| x.y1).fold(b.y1, f32::max);
            landmarks.push(Landmark { pos: [c[0], top, c[1]] });
            if landmarks.len() >= 12 {
                break;
            }
        }
        if landmarks.is_empty() {
            landmarks.push(Landmark { pos: [0.0, 4.0, 0.0] });
        }

        let boxes: Vec<[f32; 5]> = blds.iter().map(|b| [b.x0, b.x1, b.z0, b.z1, b.y1]).collect();
        let hmap = build_hmap(&boxes);
        let max_height = tops.last().copied().unwrap_or(10.0);
        let walls: Vec<[f32; 5]> = blds.iter().filter(|b| b.y0 == 0.0).map(|b| [b.x0, b.x1, b.z0, b.z1, b.y1]).collect();
        let roofs = build_roofs(&boxes);
        Self { seed, profile: prof.clone(), segs, points, faces, streets, landmarks, hmap, max_height, walls, roofs, rails: rail_params }
    }
}

// ───────────────────────── 演出の計画 ─────────────────────────

/// カメラの撮り方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotKind {
    /// 高く遠くから街全体をゆっくり寄る
    Establish,
    /// 真上から見下ろして回る (ブリーフィングの地図)
    Overhead,
    /// 斜め上から目標の周りを回る
    Orbit,
    /// ドローン: ビルの間の通りを低く飛ぶ
    DroneLow,
    /// ドローン: 高い建物の壁に沿って回りながら上昇する
    DroneRise,
    /// ドローン: 中くらいの高さで街を速く横切る
    DroneFlyover,
    /// ドローン: 通りすれすれを全速で突っ走る (溜め・山場)
    StreetRush,
    /// ドローン: 上空から急降下し、山場の頭で地面すれすれに引き起こして通りを抜ける
    DiveBomb,
    /// 望遠: 遠くから狭い画角で摩天楼を圧縮して見せ、ゆっくり振る
    Telephoto,
    /// ローアングル: 通りの地面近くから高い建物を見上げ、少しずつ寄る
    LowAngle,
    /// ドリーズーム: 目標の大きさを保ったまま、引きながら画角を狭める (背景が迫る)
    DollyZoom,
    /// 横移動: 中くらいの高さで街並みを真横から流し撮りする
    Tracking,
    /// 魚眼: ごく広い画角で屋上すれすれをなめる
    Fisheye,
    /// 仰ぎ見: 高層ビルの谷間の地面から、ほぼ真上を見上げてゆっくり回る
    LookUp,
    /// 飛行ルート: 一曲をカットなしの一本の飛行で (最後は夜明けの郊外へ)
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
}

#[derive(Clone, Debug)]
struct Shot {
    start: f64,
    end: f64,
    kind: ShotKind,
    seed: u32,
    /// 走査の番号 (どの目標を撮るか)
    scan: usize,
    /// 急降下で地面すれすれになる時刻 (山場の頭)
    pivot: f64,
    /// ビルを突き抜けないよう、ショット全体を持ち上げる高さ
    lift: f32,
}

impl ShotKind {
    /// 通りの上を飛ぶ撮り方 (通りに沿うので、高さ地図では持ち上げない)
    fn on_street(self) -> bool {
        matches!(self, ShotKind::StreetRush | ShotKind::DiveBomb | ShotKind::DroneLow | ShotKind::LowAngle | ShotKind::LookUp | ShotKind::Route)
    }
}

/// 広がっていく光ひとつ。
#[derive(Clone, Copy, Debug)]
struct Front {
    origin: [f32; 3],
    radius: f32,
    heading: f32,
    /// 光の強さ (0..1)。広がりきったあと、だんだん薄くなって消える
    fade: f32,
    /// ひとつ前の光 (区間, 打ち直した時刻)
    prev: Option<(usize, f64)>,
}

#[derive(Clone, Debug)]
struct Scan {
    start: f64,
    end: f64,
    /// 前線が街を渡りきるまでの秒数
    sweep: f64,
    origin: [f32; 3],
    kind: SectionKind,
    label: String,
    energy: f32,
    shape: ScanShape,
    render: RenderStyle,
    palette: CityPalette,
    /// 光の壁が進む向き (rad)
    heading: f32,
    /// 飛行ルートで街を進んだ量 (区画の繰り返しの倍数)。起点の目印に足す
    shift: [f32; 2],
    /// 停電: 街の明かりが落ちる静かな区間
    blackout: bool,
}

/// 1 曲ぶんの演出の計画 (Visual Score と街から決まる)。
pub struct CityPlan {
    pub seed: u32,
    /// 飛行ルートを使うか (設定)。変わったら計画を作り直す
    pub route_on: bool,
    /// 飛行ルート: 進む向き (x, z) と、郊外が始まる位置 (向きに沿った距離)。ルートなしなら None
    route: Option<([f32; 2], f32)>,
    /// 夜明けの郊外へ抜け始める時刻 (今は使わない: 無限)
    depart: f64,
    /// 飛行ルートの終わり: 上昇しながら停電していく始まりの時刻 (無ければ無限)
    finale: f64,
    /// 飛行ルート (カットなしの一本の飛行)
    flight: Option<Flight>,
    shots: Vec<Shot>,
    scans: Vec<Scan>,
    downbeats: Vec<(f64, f32)>,
    bar_len: f64,
    beats_per_bar: u8,
    beat_times: Vec<f64>,
}

/// その瞬間の街の見え方。
pub struct CityFrame {
    pub uniform: CityUniform,
    pub shot: ShotKind,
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
}

fn shot_bars(kind: SectionKind, energy: f32) -> f64 {
    match kind {
        SectionKind::Intro | SectionKind::Outro | SectionKind::Break => 8.0,
        SectionKind::Verse | SectionKind::Bridge => 4.0,
        SectionKind::Build => 2.0,
        SectionKind::Chorus | SectionKind::Climax => {
            if energy > 0.75 {
                1.0
            } else {
                2.0
            }
        }
    }
}

fn pick_shot(kind: SectionKind, h: f32, prev: [Option<ShotKind>; 2]) -> ShotKind {
    use ShotKind::*;
    let table: &[(ShotKind, f32)] = match kind {
        SectionKind::Intro | SectionKind::Outro => &[(Establish, 0.25), (Overhead, 0.15), (Telephoto, 0.2), (LookUp, 0.2), (Orbit, 0.1), (Tracking, 0.1)],
        SectionKind::Break => &[(LookUp, 0.25), (LowAngle, 0.25), (Overhead, 0.15), (Telephoto, 0.15), (Establish, 0.1), (DroneLow, 0.1)],
        SectionKind::Verse | SectionKind::Bridge => &[
            (LowAngle, 0.2),
            (LookUp, 0.2),
            (Orbit, 0.1),
            (DroneLow, 0.12),
            (Tracking, 0.12),
            (DroneFlyover, 0.08),
            (Overhead, 0.06),
            (Telephoto, 0.06),
            (Fisheye, 0.06),
        ],
        SectionKind::Build => &[(StreetRush, 0.3), (LowAngle, 0.2), (DollyZoom, 0.2), (DroneRise, 0.15), (LookUp, 0.15)],
        SectionKind::Chorus | SectionKind::Climax => &[
            (StreetRush, 0.2),
            (LowAngle, 0.15),
            (LookUp, 0.15),
            (DroneRise, 0.12),
            (DroneFlyover, 0.1),
            (Fisheye, 0.1),
            (DollyZoom, 0.08),
            (Tracking, 0.06),
            (Orbit, 0.04),
        ],
    };
    // 直前の 2 つとは違う撮り方に (候補が足りなければ直前だけ避ける)
    let avoid = |k: ShotKind| prev[0] == Some(k) || (table.len() > 2 && prev[1] == Some(k));
    let total: f32 = table.iter().filter(|x| !avoid(x.0)).map(|x| x.1).sum();
    let mut acc = 0.0;
    for &(k, w) in table.iter().filter(|x| !avoid(x.0)) {
        acc += w / total;
        if h <= acc {
            return k;
        }
    }
    table[0].0
}

/// 2 点の距離
pub fn dist3(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    len(sub(*a, *b))
}

/// 点 p と、点 o を通る法線 n の平面との距離
pub fn plane_gap(o: [f32; 3], n: [f32; 3], p: [f32; 3]) -> f32 {
    dot(sub(p, o), n).abs()
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn len(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}
fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1e-6);
    scale(a, 1.0 / l)
}

/// 右手系・深度 0..1 の透視投影 (列優先)。
fn perspective(fovy: f32, aspect: f32, near: f32, far: f32) -> [[f32; 4]; 4] {
    let f = 1.0 / (fovy * 0.5).tan();
    [[f / aspect, 0.0, 0.0, 0.0], [0.0, f, 0.0, 0.0], [0.0, 0.0, far / (near - far), -1.0], [0.0, 0.0, near * far / (near - far), 0.0]]
}

fn look_at(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> [[f32; 4]; 4] {
    let f = norm(sub(target, eye));
    let s = norm(cross(f, up));
    let u = cross(s, f);
    [[s[0], u[0], -f[0], 0.0], [s[1], u[1], -f[1], 0.0], [s[2], u[2], -f[2], 0.0], [-dot(s, eye), -dot(u, eye), dot(f, eye), 1.0]]
}

fn mat_mul(a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut c = [[0.0; 4]; 4];
    for j in 0..4 {
        for i in 0..4 {
            c[j][i] = (0..4).map(|k| a[k][i] * b[j][k]).sum();
        }
    }
    c
}

/// 4×4 行列の逆行列 (列優先)。逆が無ければ単位行列
fn mat_inv(m: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let a: Vec<f64> = (0..16).map(|i| m[i / 4][i % 4] as f64).collect();
    let mut inv = [0.0f64; 16];
    inv[0] = a[5] * a[10] * a[15] - a[5] * a[11] * a[14] - a[9] * a[6] * a[15] + a[9] * a[7] * a[14] + a[13] * a[6] * a[11] - a[13] * a[7] * a[10];
    inv[4] = -a[4] * a[10] * a[15] + a[4] * a[11] * a[14] + a[8] * a[6] * a[15] - a[8] * a[7] * a[14] - a[12] * a[6] * a[11] + a[12] * a[7] * a[10];
    inv[8] = a[4] * a[9] * a[15] - a[4] * a[11] * a[13] - a[8] * a[5] * a[15] + a[8] * a[7] * a[13] + a[12] * a[5] * a[11] - a[12] * a[7] * a[9];
    inv[12] = -a[4] * a[9] * a[14] + a[4] * a[10] * a[13] + a[8] * a[5] * a[14] - a[8] * a[6] * a[13] - a[12] * a[5] * a[10] + a[12] * a[6] * a[9];
    inv[1] = -a[1] * a[10] * a[15] + a[1] * a[11] * a[14] + a[9] * a[2] * a[15] - a[9] * a[3] * a[14] - a[13] * a[2] * a[11] + a[13] * a[3] * a[10];
    inv[5] = a[0] * a[10] * a[15] - a[0] * a[11] * a[14] - a[8] * a[2] * a[15] + a[8] * a[3] * a[14] + a[12] * a[2] * a[11] - a[12] * a[3] * a[10];
    inv[9] = -a[0] * a[9] * a[15] + a[0] * a[11] * a[13] + a[8] * a[1] * a[15] - a[8] * a[3] * a[13] - a[12] * a[1] * a[11] + a[12] * a[3] * a[9];
    inv[13] = a[0] * a[9] * a[14] - a[0] * a[10] * a[13] - a[8] * a[1] * a[14] + a[8] * a[2] * a[13] + a[12] * a[1] * a[10] - a[12] * a[2] * a[9];
    inv[2] = a[1] * a[6] * a[15] - a[1] * a[7] * a[14] - a[5] * a[2] * a[15] + a[5] * a[3] * a[14] + a[13] * a[2] * a[7] - a[13] * a[3] * a[6];
    inv[6] = -a[0] * a[6] * a[15] + a[0] * a[7] * a[14] + a[4] * a[2] * a[15] - a[4] * a[3] * a[14] - a[12] * a[2] * a[7] + a[12] * a[3] * a[6];
    inv[10] = a[0] * a[5] * a[15] - a[0] * a[7] * a[13] - a[4] * a[1] * a[15] + a[4] * a[3] * a[13] + a[12] * a[1] * a[7] - a[12] * a[3] * a[5];
    inv[14] = -a[0] * a[5] * a[14] + a[0] * a[6] * a[13] + a[4] * a[1] * a[14] - a[4] * a[2] * a[13] - a[12] * a[1] * a[6] + a[12] * a[2] * a[5];
    inv[3] = -a[1] * a[6] * a[11] + a[1] * a[7] * a[10] + a[5] * a[2] * a[11] - a[5] * a[3] * a[10] - a[9] * a[2] * a[7] + a[9] * a[3] * a[6];
    inv[7] = a[0] * a[6] * a[11] - a[0] * a[7] * a[10] - a[4] * a[2] * a[11] + a[4] * a[3] * a[10] + a[8] * a[2] * a[7] - a[8] * a[3] * a[6];
    inv[11] = -a[0] * a[5] * a[11] + a[0] * a[7] * a[9] + a[4] * a[1] * a[11] - a[4] * a[3] * a[9] - a[8] * a[1] * a[7] + a[8] * a[3] * a[5];
    inv[15] = a[0] * a[5] * a[10] - a[0] * a[6] * a[9] - a[4] * a[1] * a[10] + a[4] * a[2] * a[9] + a[8] * a[1] * a[6] - a[8] * a[2] * a[5];
    let det = a[0] * inv[0] + a[1] * inv[4] + a[2] * inv[8] + a[3] * inv[12];
    if det.abs() < 1e-12 {
        return [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    }
    let mut out = [[0.0f32; 4]; 4];
    for i in 0..16 {
        out[i / 4][i % 4] = (inv[i] / det) as f32;
    }
    out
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
    /// カメラの位置から街へ投影する (ビルの谷間用)。板はカメラの前の仮の面で、
    /// 文字の点はカメラからその面を通る光が最初に当たる壁・路面に映る。投影の元はカメラに付いてくる
    pub project: bool,
    /// 縦書き (上から下へ字を積む)。谷間の奥の縦長のビルの正面に、縦看板のように刻む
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

/// ワールド座標を画面 (px) へ。カメラの後ろなら None
pub fn project(m: &[[f32; 4]; 4], p: [f32; 3], w: f32, h: f32) -> Option<[f32; 2]> {
    let v = [p[0], p[1], p[2], 1.0];
    let c: Vec<f32> = (0..4).map(|i| (0..4).map(|k| m[k][i] * v[k]).sum()).collect();
    if c[3] < 0.1 {
        return None;
    }
    let (x, y) = (c[0] / c[3], c[1] / c[3]);
    Some([(x * 0.5 + 0.5) * w, (0.5 - y * 0.5) * h])
}

/// 目標に近い広めの通り: 目標の真横の通り上の点, 進む向き, 幅
fn street_near(geo: &CityGeometry, target: [f32; 3], seed: u32, flip: bool) -> ([f32; 3], [f32; 3], f32) {
    let p = [target[0], target[2]];
    let st = geo
        .streets
        .iter()
        .filter(|s| s.width > 1.5)
        .min_by(|a, b| (dist_seg(p, a.a, a.b) + 4.0 * hash01(seed, a.a[0].to_bits() ^ a.a[1].to_bits())).total_cmp(&(dist_seg(p, b.a, b.b) + 4.0 * hash01(seed, b.a[0].to_bits() ^ b.a[1].to_bits()))))
        .copied()
        .unwrap_or(Street { a: [-WORLD, 0.0], b: [WORLD, 0.0], width: 3.0 });
    let (dx, dz) = (st.b[0] - st.a[0], st.b[1] - st.a[1]);
    let l = (dx * dx + dz * dz).sqrt().max(1e-4);
    let dir = [dx / l, 0.0, dz / l];
    let k = (p[0] - st.a[0]) * dir[0] + (p[1] - st.a[1]) * dir[2];
    let center = [st.a[0] + dir[0] * k, 0.0, st.a[1] + dir[2] * k];
    (center, if flip { scale(dir, -1.0) } else { dir }, st.width)
}

/// 走査の光の最後の速さ (平均の速さに対する割合)。0 にすると端で止まって見える
const END_SPEED: f32 = 0.25;

/// 走査の光の広がり方 (0..1 → 0..1)。勢いよく飛び出して減速するが、最後まで止まらない
fn front_ease(u: f32, k: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    (1.0 - END_SPEED) * (1.0 - (1.0 - u).powf(k)) + END_SPEED * u
}

/// 走査の光の強さ: 減速しはじめる 7 割から薄くなりはじめ、広がりきった時に 4 割
fn front_fade(u: f32) -> f32 {
    1.0 - 0.6 * smooth((u - 0.7) / 0.3)
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl CityPlan {
    pub fn new(score: &VisualScore, geo: &CityGeometry, route_on: bool) -> Self {
        let m = &score.music;
        let dur = m.duration.max(1.0);
        let bpb = m.beats_per_bar.max(1);
        let bar_len = if m.bpm > 0.0 { 60.0 / m.bpm as f64 * bpb as f64 } else { 2.0 };
        let downbeats: Vec<(f64, f32)> = m.beats.iter().filter(|b| b.downbeat).map(|b| (b.t, b.strength)).collect();
        let beat_times: Vec<f64> = m.beats.iter().map(|b| b.t).collect();
        let seed = geo.seed;
        let minor = m.key.mode == lucid_core::score::Mode::Minor;

        // 走査: セクションごとに 1 回。山場はいちばん高い建物から、それ以外は目印を順に巡る
        let mut sections: Vec<(f64, f64, SectionKind, String, f32)> =
            m.sections.iter().map(|s| (s.start, s.end, s.staged_kind(), s.label.clone(), s.energy)).collect();
        if sections.is_empty() {
            sections.push((0.0, dur, SectionKind::Verse, "A".into(), 0.5));
        }
        let n_lm = geo.landmarks.len();
        let mut scans: Vec<Scan> = Vec::new();
        let span = 2.0 * WORLD;
        // カット・急降下は小節頭にそろえる
        let snap = |t: f64| -> f64 {
            if downbeats.is_empty() {
                return t;
            }
            let i = downbeats.partition_point(|d| d.0 < t);
            let cand = [i.checked_sub(1).map(|k| downbeats[k].0), downbeats.get(i).map(|d| d.0)];
            cand.into_iter().flatten().min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs())).unwrap_or(t)
        };
        // 飛行ルート: 一曲を一本の飛行で。夜明けの郊外へは抜けない (depart は無限 = 郊外・夜明けなし)。
        // 最後の 6 秒は、今までの街のまま、だんだん上昇しながら足元から少しずつ停電していく
        let depart = f64::INFINITY;
        let finale = if route_on && dur > 20.0 { dur - FINALE_SECS } else { f64::INFINITY };
        // 歌詞の行の表示期間 (壁に刻む間はルートを大きく曲げない)
        let lyric_spans: Vec<(f64, f64)> = score
            .lyrics
            .as_ref()
            .map(|l| {
                l.lines
                    .iter()
                    .enumerate()
                    .filter(|(_, ln)| !ln.text.trim().is_empty())
                    .map(|(i, ln)| (ln.start, l.lines.get(i + 1).map_or(ln.end, |n| n.start.min(ln.end.max(ln.start + 0.5)))))
                    .collect()
            })
            .unwrap_or_default();
        let flight = route_on.then(|| Flight::build(geo, seed, &sections, dur, bar_len, m.bpm, finale, &snap, &lyric_spans));
        let n_sec = sections.len();
        for (i, (start, end, kind, label, energy)) in sections.iter().enumerate() {
            let li = if kind.is_peak() { (hash_u32(seed ^ i as u32) as usize) % n_lm.min(3) } else { (i * 5 + (seed as usize % 7)) % n_lm };
            // 飛行ルートでは、そのとき飛んでいる所の少し先にある目印 (の複製) から光を出す
            let (lm, shift) = match &flight {
                Some(fl) => {
                    let (d, _) = fl.sample(start + 0.5 * bar_len);
                    let c = fl.pos(d);
                    let tg = fl.tangent(d);
                    let p = [c[0] + tg[0] * 35.0, c[1] + tg[1] * 35.0];
                    let cands = if kind.is_peak() { &geo.landmarks[..n_lm.min(3)] } else { &geo.landmarks[..] };
                    let mut best = (f32::INFINITY, geo.landmarks[li], [0.0f32; 2]);
                    for (k, l) in cands.iter().enumerate() {
                        let off = [((p[0] - l.pos[0]) / span).round() * span, ((p[1] - l.pos[2]) / span).round() * span];
                        let d = ((l.pos[0] + off[0] - p[0]).powi(2) + (l.pos[2] + off[1] - p[1]).powi(2)).sqrt() + 12.0 * hash01(seed ^ i as u32, k as u32);
                        if d < best.0 {
                            best = (d, *l, off);
                        }
                    }
                    (best.1, best.2)
                }
                None => (geo.landmarks[li], [0.0, 0.0]),
            };
            // 静かな区間はゆっくり、山場は 2 小節で街を渡る
            let bars = match kind {
                SectionKind::Intro | SectionKind::Outro | SectionKind::Break => 8.0,
                SectionKind::Chorus | SectionKind::Climax => 2.0,
                SectionKind::Build => 3.0,
                _ => 4.0,
            };
            // 長さは小節単位。セクションが短ければその 8 割で渡りきる (最初の走査は街の組み上がりなので前奏いっぱい使う)
            let len = (end - start).max(bar_len);
            let sweep = if i == 0 { (bar_len * 8.0).min(len * 0.9) } else { (bar_len * bars).min(len * 0.8) }.max(bar_len.min(len));
            let hs = [hash01(seed ^ 0x5C4E, i as u32), hash01(seed ^ 0x2E4D, i as u32), hash01(seed ^ 0xC010, i as u32)];
            #[allow(unused_mut)]
            let (shape, mut render, palette) = pick_style(i, *kind, *energy, minor, hs);
            // プレビュー用: 描き方を固定して確かめる
            #[cfg(test)]
            if i > 0 && std::env::var("LUCID_SCAN_RENDER").is_ok_and(|v| v == "spectrum") {
                render = RenderStyle::Spectrum;
            }
            let heading = hash01(seed ^ 0x4EAD, i as u32) * std::f32::consts::TAU;
            // 停電: 間奏・ブレイク、または山場の直前の静かな区間 (最初と最後の区間は除く)
            let next_peak = sections.get(i + 1).is_some_and(|n| n.2.is_peak());
            let blackout = i > 0 && i + 1 < n_sec && (*kind == SectionKind::Break || (*energy < 0.4 && next_peak)) && end - start > bar_len * 2.0;
            scans.push(Scan {
                start: *start,
                end: *end,
                sweep,
                origin: [lm.pos[0] + shift[0], lm.pos[1], lm.pos[2] + shift[1]],
                shift,
                blackout,
                kind: *kind,
                label: label.clone(),
                energy: *energy,
                shape,
                render,
                palette,
                heading,
            });
        }

        // カット: 小節頭にそろえる。セクションの頭では必ず切り替える
        let mut shots: Vec<Shot> = Vec::new();
        let mut prev: [Option<ShotKind>; 2] = [None, None];
        // 飛行ルート: カットなし。一曲まるごと一本のショット
        if flight.is_some() {
            shots.push(Shot { start: 0.0, end: dur.max(1.0) + 1.0, kind: ShotKind::Route, seed: hash_u32(seed ^ 0xDA77), scan: 0, pivot: 0.0, lift: 0.0 });
        }
        for (si, sc) in scans.iter().enumerate().filter(|_| flight.is_none()) {
            let mut t = if si == 0 { 0.0 } else { sc.start };
            // 山場の頭: 1 小節前から急降下し、頭の拍で地面すれすれに引き起こす
            if si > 0 && sc.kind.is_peak() && sc.end - sc.start > bar_len * 2.0 {
                // 急降下は 1 小節 (テンポが速く 1 小節が短い曲は 2 小節)
                let dive_bars = if bar_len < 1.6 { 2.0 } else { 1.0 };
                let dive_start = snap(sc.start - bar_len * dive_bars);
                if let Some(last) = shots.last_mut().filter(|l| l.start < dive_start - bar_len * 0.5 && sc.end - sc.start > bar_len * dive_bars * 2.0) {
                    last.end = dive_start;
                    let dive_end = snap(sc.start + bar_len).min(sc.end);
                    shots.push(Shot { start: dive_start, end: dive_end, kind: ShotKind::DiveBomb, seed: hash_u32(seed ^ 0xD1FE ^ si as u32), scan: si, pivot: sc.start, lift: 0.0 });
                    prev = [Some(ShotKind::DiveBomb), prev[0]];
                    t = dive_end;
                }
            }
            let end = if si + 1 == scans.len() { dur.max(sc.end) + 1.0 } else { sc.end };
            // ショットの長さ: セクションの小節数をフレーズ (2 / 4 / 8 小節) で等分する。
            // 例: 16 小節のサビで基準 2 小節なら 8 カット、12 小節の A メロで基準 4 小節なら 3 カット
            let nb = ((end - t) / bar_len).round().max(1.0);
            let base = shot_bars(sc.kind, sc.energy);
            let n_shots = (nb / base).round().max(1.0);
            let shot_len = (nb / n_shots).round().max(1.0) * bar_len;
            let mut k = 0u32;
            while t < end - 0.05 {
                let step = shot_len;
                let mut next = snap(t + step);
                if next <= t + bar_len * 0.5 {
                    next = t + step;
                }
                // 残りが短ければ区間の終わりまで伸ばす
                if next > end - bar_len * 0.75 {
                    next = end;
                }
                let h = hash01(seed ^ (si as u32).wrapping_mul(977), k);
                #[allow(unused_mut)]
                let mut kind = pick_shot(sc.kind, h, prev);
                // プレビュー用: 撮り方を固定して確かめる
                #[cfg(test)]
                if si > 0 && std::env::var("LUCID_SCAN_SHOT").is_ok_and(|v| v == "dolly") {
                    kind = ShotKind::DollyZoom;
                }
                shots.push(Shot { start: t, end: next, kind, seed: hash_u32(seed ^ (si as u32) << 8 ^ k), scan: si, pivot: t, lift: 0.0 });
                prev = [Some(kind), prev[0]];
                t = next;
                k += 1;
            }
        }
        // 夜明けの方角と、郊外が始まる位置 (旅立ちの地点の少し先)
        let route = flight.as_ref().map(|fl| {
            let d = fl.end_dir;
            let s0 = if depart.is_finite() {
                let (dd, _) = fl.sample(depart);
                let p = fl.pos(dd);
                p[0] * d[0] + p[1] * d[1] + 15.0
            } else {
                1e9
            };
            (d, s0)
        });
        let mut plan = Self { seed, route_on, route, depart, finale, flight: None, shots, scans, downbeats, bar_len, beats_per_bar: bpb, beat_times };
        if let Some(mut fl) = flight {
            fl.build_floor(geo, &|x, z| plan.suburb_scale(x, z));
            plan.flight = Some(fl);
        }
        // ショットの通り道でいちばん高い建物より上を飛ぶよう、ショットごとに持ち上げる量を決める
        // (動きの大きさの設定で経路の長さが変わるので、最小と最大の両方で調べる)
        let lifts: Vec<f32> = plan
            .shots
            .iter()
            .map(|sh| {
                if sh.kind.on_street() {
                    return 0.0;
                }
                // 上昇: 低い所を回るので、回る輪が周りのビルにかからない半径まで離す (lift は半径の足し分)
                if sh.kind == ShotKind::DroneRise {
                    for extra in [0.0f32, 6.0, 12.0, 18.0, 26.0, 36.0, 48.0] {
                        let mut s2 = sh.clone();
                        s2.lift = extra;
                        let clear = [0.0f32, 1.0].iter().all(|&motion| {
                            (0..=30).all(|k| {
                                let tt = sh.start + (sh.end - sh.start) * k as f64 / 30.0;
                                let (eye, ..) = plan.camera_raw(geo, &s2, tt, motion);
                                plan.ground(geo, eye[0], eye[2]) < eye[1] - 1.0
                            })
                        });
                        if clear {
                            return extra;
                        }
                    }
                    return 48.0;
                }
                let mut need = 0.0f32;
                for motion in [0.0f32, 0.5, 1.0] {
                    for k in 0..=40 {
                        let tt = sh.start + (sh.end - sh.start) * k as f64 / 40.0;
                        let (eye, look, ..) = plan.camera_raw(geo, sh, tt, motion);
                        // 真下の屋上より 5 (≒50m) 上、見ている方向の手前 (4〜16 先) の屋上より 3.5 上を飛ぶ
                        // (屋上すれすれだと黒い屋上の面が画面をふさぐ)
                        need = need.max(plan.ground(geo, eye[0], eye[2]) + 5.0 - eye[1]);
                        let f = sub(look, eye);
                        let fh = norm([f[0], 0.0, f[2]]);
                        let down = f[1] / len(f).max(1e-3);
                        for d in [4.0f32, 8.0, 12.0, 16.0] {
                            let p = add(eye, scale(fh, d));
                            // 見下ろす角度のぶん、前の点ではカメラより低い所を見ている
                            let ray_y = eye[1] + down * d;
                            need = need.max(plan.ground(geo, p[0], p[2]) + 3.5 - ray_y.min(eye[1]));
                        }
                    }
                }
                need
            })
            .collect();
        for (sh, l) in plan.shots.iter_mut().zip(lifts) {
            sh.lift = l;
        }
        plan
    }

    /// 山場で光を打ち直す時刻: (直前の打ち直し, 次までの長さ, 何回目か)。
    /// 1 小節ごと。エネルギーが特に高い区間で 1 小節が長ければ 2 拍ごと
    fn pulse_at(&self, t: f64, sc: &Scan) -> Option<(f64, f64, usize)> {
        let bpb = self.beats_per_bar.max(1) as usize;
        let step = if sc.energy > 0.78 && bpb.is_multiple_of(2) && self.bar_len > 1.6 { bpb / 2 } else { bpb };
        let bi = self.beat_times.partition_point(|&b| b <= t).checked_sub(1)?;
        // 小節頭の拍から数える
        let first_db = self.beat_times.iter().position(|&b| self.downbeats.first().is_some_and(|d| (d.0 - b).abs() < 1e-6)).unwrap_or(0);
        if bi < first_db {
            return None;
        }
        let k = (bi - first_db) / step;
        let i0 = first_db + k * step;
        let tp = self.beat_times[i0];
        if tp < sc.start - 0.05 {
            return None;
        }
        let next = self.beat_times.get(i0 + step).copied().unwrap_or(tp + self.bar_len * step as f64 / bpb as f64);
        Some((tp, (next - tp).max(0.2), k))
    }

    /// 走査の光が街の端と最も高い屋上まで届く距離 (形ごと)
    fn reach(&self, geo: &CityGeometry, shape: ScanShape) -> f32 {
        let hmax = geo.max_height.max(10.0);
        match shape {
            ScanShape::Radial => 175.0 + HEIGHT_WEIGHT * hmax,
            ScanShape::Linear => 80.0 + 175.0 + 0.8 * hmax,
            ScanShape::Rise => 4.0 * hmax + 0.06 * 175.0 + 6.0,
        }
    }

    /// 区間 `si` の、時刻 `t` での光。山場は拍ごとに打ち直した光 (1 拍の 1.6 倍の時間をかけて伸びきる)
    fn front_at(&self, geo: &CityGeometry, si: usize, t: f64) -> Option<Front> {
        let sc = self.scans.get(si)?;
        let loud = si > 0 && (sc.kind.is_peak() || sc.energy > 0.72);
        if loud && let Some((tp, period, n)) = self.pulse_at(t.min(sc.end - 1e-3), sc) {
            let mut f = self.pulse_front(geo, si, tp, period, n, t)?;
            // ひとつ前の打ち直し
            if n > 0 {
                let tp_prev = tp - period;
                if tp_prev >= sc.start - 0.05 {
                    f.prev = Some((si, tp_prev));
                }
            }
            return Some(f);
        }
        let u = ((t - sc.start).max(0.0) / sc.sweep).clamp(0.0, 1.0) as f32;
        let r = self.reach(geo, sc.shape);
        // 曲調で広がり方を変える: 落ち着いた区間はなめらかに、強い区間は勢いよく飛び出して減速する
        let k = 1.5 + 1.5 * sc.energy.clamp(0.0, 1.0);
        // 減速しても止まりきらず (最後まで秒速 r/4/sweep ほどで進む)、減速しはじめたら薄くなりはじめ、
        // 広がりきったあとも同じ速さで進みながら 1 小節ほどで消える (同じ所で止まった光の帯を建物に残さない)
        let v_end = r * END_SPEED / sc.sweep as f32;
        let (radius, fade) = if u >= 1.0 {
            let a = ((t - sc.start - sc.sweep) / self.front_fade_len()) as f32;
            if a >= 1.0 { (1e4, 0.0) } else { (r + v_end * (t - sc.start - sc.sweep) as f32, front_fade(1.0) * (1.0 - smooth(a))) }
        } else {
            (r * front_ease(u, k), front_fade(u))
        };
        Some(Front { origin: sc.origin, radius, heading: sc.heading, fade, prev: None })
    }

    /// 広がりきった光が消えるまでの秒数 (1 小節。極端に短く・長くはしない)
    fn front_fade_len(&self) -> f64 {
        self.bar_len.clamp(0.8, 3.0)
    }

    /// 区間 `si` の時刻 `tp` に打ち直した光の、時刻 `t` での姿 (伸びきっていれば None)
    fn front_at_pulse(&self, geo: &CityGeometry, si: usize, tp: f64, t: f64) -> Option<Front> {
        let sc = self.scans.get(si)?;
        let (tp2, period, n) = self.pulse_at(tp + 1e-4, sc)?;
        let f = self.pulse_front(geo, si, tp2, period, n, t)?;
        (f.radius < 1e3).then_some(f)
    }

    fn pulse_front(&self, geo: &CityGeometry, si: usize, tp: f64, period: f64, n: usize, t: f64) -> Option<Front> {
        let sc = self.scans.get(si)?;
        let p = ((t - tp) / (period * 1.6)).max(0.0) as f32;
        let r = self.reach(geo, sc.shape);
        let k = 2.0 + 1.5 * sc.energy.clamp(0.0, 1.0);
        // 伸びきったら、同じ速さで進みながら次の打ち直しまでの間に薄くなって消える (ひとつ前の光として描かれる間に消えきる)
        let (radius, fade) = if p >= 1.25 {
            (1e4, 0.0)
        } else if p >= 1.0 {
            let a = (p - 1.0) / 0.25;
            (r + r * END_SPEED * (p - 1.0), front_fade(1.0) * (1.0 - smooth(a)))
        } else {
            (r * front_ease(p, k), front_fade(p))
        };
        let lms = &geo.landmarks;
        let lp = lms[(hash_u32(self.seed ^ n as u32) as usize) % lms.len().min(5)].pos;
        let origin = [lp[0] + sc.shift[0], lp[1], lp[2] + sc.shift[1]];
        Some(Front { origin, radius, heading: sc.heading + n as f32 * 2.4, fade, prev: None })
    }

    /// 停電の暗さと、明かりが戻る前線 (カメラからの距離)。
    /// 停電の区間に入ると一斉に (少しちらついて) 消え、次の区間の頭で遠くの端から 2 拍で一気に点く
    fn power_at(&self, si: usize, t: f64) -> [f32; 4] {
        // 飛行ルートの終わり: カメラの真下から外へ、街の明かりが少しずつ落ちていく (境目は白く光る)
        if t >= self.finale {
            let a = ((t - self.finale) / FINALE_SECS) as f32;
            if a >= 1.0 {
                return [1.0, 1e4, 0.0, 0.0];
            }
            return [smooth(a / 0.1), 6.0 + 240.0 * a.powf(1.4), 0.0, 0.0];
        }
        let sc = &self.scans[si];
        if sc.blackout {
            let a = (t - sc.start) as f32;
            let mut dark = smooth(a / 0.3);
            if a < 0.6 && hash01(self.seed, (t * 24.0) as u32) < 0.35 {
                dark *= 0.3;
            }
            return [dark, 1e4, 0.0, 0.0];
        }
        if si > 0 && self.scans[si - 1].blackout {
            let beat = self.bar_len / self.beats_per_bar.max(1) as f64;
            let p = ((t - sc.start) / (beat * 2.0).max(0.2)) as f32;
            if p < 1.0 {
                return [1.0, 260.0 * (1.0 - p).powf(1.6), 0.0, 0.0];
            }
        }
        [0.0, 0.0, 0.0, 0.0]
    }

    /// 郊外で建物が低くなる倍率 (1 = そのまま)
    fn suburb_scale(&self, x: f32, z: f32) -> f32 {
        match self.route {
            Some((d, s0)) => 1.0 - 0.85 * smooth((x * d[0] + z * d[1] - (s0 - 60.0)) / 100.0),
            None => 1.0,
        }
    }

    /// (x, z) の建物の高さ (郊外で低くなるぶんも入れる)
    fn ground(&self, geo: &CityGeometry, x: f32, z: f32) -> f32 {
        geo.height_at(x, z) * self.suburb_scale(x, z)
    }

    fn scan_at(&self, t: f64) -> usize {
        self.scans.partition_point(|s| s.start <= t).saturating_sub(1)
    }

    /// カメラの位置・注視点・上方向・画角
    fn camera(&self, geo: &CityGeometry, shot: &Shot, t: f64, motion: f32) -> ([f32; 3], [f32; 3], [f32; 3], f32) {
        let (mut eye, mut look, up, fov) = self.camera_raw(geo, shot, t, motion);
        if !shot.kind.on_street() {
            if shot.kind != ShotKind::DroneRise {
                eye[1] += shot.lift;
                look[1] += shot.lift;
            }
            // 念のため、その場の建物より上に (高さ地図はなめらかなので急に跳ねない)
            let floor = self.ground(geo, eye[0], eye[2]) + 3.0;
            if eye[1] < floor {
                look[1] += floor - eye[1];
                eye[1] = floor;
            }
        }
        (eye, look, up, fov)
    }

    fn camera_raw(&self, geo: &CityGeometry, shot: &Shot, t: f64, motion: f32) -> ([f32; 3], [f32; 3], [f32; 3], f32) {
        let sc = &self.scans[shot.scan];
        let ts = (t - shot.start).max(0.0) as f32;
        let dur = (shot.end - shot.start).max(0.5) as f32;
        let u = (ts / dur).clamp(0.0, 1.0);
        let r = |k: u32| hash01(shot.seed, k);
        let mv = 0.35 + 0.9 * motion;
        // 飛行ルートで先の区画にいるときは、元の区画で組み立ててからずらす (通りの線は元の区画にしかない)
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
                // 通りすれすれを全速で。車線を縫うように左右へ振れ、強く傾く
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
                // 上空 → 急降下 → 山場の頭 (pivot) で地面すれすれに引き起こす → そのまま通りを抜ける
                let (center, dir, _) = street_near(geo, target, shot.seed, r(6) < 0.5);
                let t1 = (shot.pivot - shot.start).max(0.3) as f32;
                let top = 70.0 + 30.0 * r(2);
                let run = 55.0 + 25.0 * r(3);
                let floor = 1.8;
                // 地面に近づくまで: 高さは放物線 (底で水平になる)、前へは一定の速さ
                let v = run / t1;
                let pos = |tt: f32| -> [f32; 3] {
                    let x = -run + v * tt;
                    let y = if tt < t1 { floor + (top - floor) * (1.0 - tt / t1).powi(2) } else { floor + 0.3 * ((tt - t1) * 2.5).sin() };
                    add(add(center, scale(dir, x)), [0.0, y, 0.0])
                };
                let eye = pos(ts);
                // 進む向きを見る (急降下中は真下寄り、引き起こしで前へ)
                let ahead = pos(ts + 0.35);
                let tang = norm(sub(ahead, eye));
                let look = add(eye, scale(add(tang, [0.0, -0.08, 0.0]), 20.0));
                let side = [-dir[2], 0.0, dir[0]];
                let roll = 0.12 * (ts * 1.7).sin() * (1.0 - smooth(ts / t1));
                let up_v = if tang[1].abs() > 0.97 { dir } else { up };
                (eye, look, norm(add(up_v, scale(side, roll))), 1.2)
            }
            ShotKind::DroneLow => {
                // 目標に近い通りを選び、その上を目標へ向かって低く飛ぶ
                let st = geo
                    .streets
                    .iter()
                    .filter(|s| s.width > 1.5)
                    .min_by(|a, b| {
                        dist_seg([target[0], target[2]], a.a, a.b).total_cmp(&(dist_seg([target[0], target[2]], b.a, b.b) + 3.0 * hash01(shot.seed, 9)))
                    })
                    .copied()
                    .unwrap_or(Street { a: [-WORLD, 0.0], b: [WORLD, 0.0], width: 3.0 });
                let (dx, dz) = (st.b[0] - st.a[0], st.b[1] - st.a[1]);
                let l = (dx * dx + dz * dz).sqrt().max(1e-4);
                let mut dir = [dx / l, 0.0, dz / l];
                // 目標の手前から近づく向きに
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
                // 旋回に合わせて少し傾ける (バンク)
                let bank = 0.09 * (ts * 0.9 + r(7) * 6.0).cos();
                (eye, look, norm(add(up, scale(side, bank))), 1.15)
            }
            ShotKind::DroneRise => {
                let a = a0 + ts * (0.18 + 0.1 * r(3)) * mv;
                // 壁が画面いっぱいにならないよう、建物から離れて回る
                let radius = 14.0 + shot.lift + 0.8 * sc.origin[1].sqrt() + 5.0 * u;
                let top = target[1] + 10.0;
                let alt = 1.5 + (top - 1.5) * smooth(u * 1.1);
                let eye = [target[0] + a.cos() * radius, alt, target[2] + a.sin() * radius];
                let look = [target[0], (alt + 2.0).min(target[1] * 0.8), target[2]];
                (eye, look, up, 1.05)
            }
            ShotKind::Telephoto => {
                // 遠く低めから狭い画角で。ゆっくり左右に振る
                let dist = 150.0 + 40.0 * r(2);
                let eye = [target[0] + a0.cos() * dist, 10.0 + 14.0 * r(3), target[2] + a0.sin() * dist];
                let side = [-a0.sin(), 0.0, a0.cos()];
                let pan = (u - 0.5) * (14.0 + 10.0 * r(4)) * mv * if r(5) < 0.5 { 1.0 } else { -1.0 };
                let look = add([target[0], target[1] * 0.55, target[2]], scale(side, pan));
                (eye, look, up, 0.16 + 0.06 * r(6) - 0.03 * u)
            }
            ShotKind::LowAngle => {
                // 目標の建物の足元近くの通りから見上げる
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
                // 高い建物の足元の通りに立ち、ほぼ真上を見上げる。画面の上下の向きがゆっくり回る
                let (center, dir, width) = street_near(geo, target, shot.seed, r(6) < 0.5);
                let side = [-dir[2], 0.0, dir[0]];
                let eye = add(add(center, scale(side, width * 0.25 * (r(3) - 0.5))), [0.0, 0.6 + 0.4 * u, 0.0]);
                // 真上から少しだけ目標の側へ傾ける
                let to_t = norm([target[0] - eye[0], 0.0, target[2] - eye[2]]);
                let tilt = 0.25 + 0.15 * r(4);
                let look = add(eye, add([0.0, 30.0, 0.0], scale(to_t, 30.0 * tilt)));
                let spin = a0 + ts * (0.05 + 0.05 * r(5)) * mv * if r(7) < 0.5 { 1.0 } else { -1.0 };
                (eye, look, [spin.cos(), 0.0, spin.sin()], 1.2 + 0.25 * r(8))
            }
            ShotKind::DollyZoom => {
                // 目標の大きさを保つ: 距離 × tan(画角/2) を一定に
                let size = 22.0 + 0.4 * target[1];
                let fov = 1.3 - 1.0 * smooth(u);
                let dist = size / (fov * 0.5).tan();
                let a = a0 + 0.05 * ts * mv;
                let alt = target[1] * 0.5 + 6.0 + 8.0 * r(2);
                let eye = [target[0] + a.cos() * dist, alt + 0.04 * dist, target[2] + a.sin() * dist];
                (eye, [target[0], target[1] * 0.5, target[2]], up, fov)
            }
            ShotKind::Tracking => {
                // 進む向きに対して真横を見る (街並みが横に流れる)
                let dir = [a0.cos(), 0.0, a0.sin()];
                let side = [-dir[2], 0.0, dir[0]];
                let speed = (7.0 + 6.0 * r(2)) * mv;
                // 手前のビルに視界をふさがれないよう、目標の高さの半分より上を飛ぶ
                let alt = (target[1] * 0.55).max(10.0) + 10.0 * r(3);
                let off = 34.0 + 14.0 * r(4);
                let start = add(sub(target, scale(side, off)), scale(dir, -speed * dur * 0.5));
                let eye = add(add(start, scale(dir, speed * ts)), [0.0, alt - start[1], 0.0]);
                let look = add(add(eye, scale(side, off)), [0.0, target[1] * 0.4 - alt, 0.0]);
                (eye, look, up, 0.7 + 0.25 * r(5))
            }
            ShotKind::Fisheye => {
                // 屋上すれすれをとても広い画角で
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

    /// 再生位置 `t` の街の見え方。
    #[allow(clippy::too_many_arguments)]
    /// `level` は今の音量 (0..1)、`kick` はキックの減衰する脈 (0..1)。
    pub fn frame(&self, geo: &CityGeometry, t: f64, size: (f32, f32), motion: f32, light: f32, kick: f32, level: f32, art_on: bool) -> CityFrame {
        let (w, h) = (size.0.max(1.0), size.1.max(1.0));
        let si = self.scan_at(t);
        let sc = &self.scans[si];
        let shot = self.shot_at(t);
        let (mut eye, look, up, mut fov) = self.base_view(geo, &shot, t, motion);
        // 山場 (サビ・盛り上がり) の度合い。静かな区間は 0 で、今までどおりの落ち着いた見せ方
        let ts = (t - sc.start).max(0.0);
        let edge = (smooth((ts / 0.6) as f32) * smooth(((sc.end - t) / 0.6) as f32)).clamp(0.0, 1.0);
        let loud = si > 0 && (sc.kind.is_peak() || sc.energy > 0.72);
        let hot = if loud { edge * (0.6 + 0.4 * sc.energy.clamp(0.0, 1.0)) } else { 0.0 };
        // 山場ではキックでカメラが揺れ、画角が一瞬寄る
        if hot > 0.0 {
            let amp = (0.08 + 0.012 * len(sub(look, eye))) * kick * hot;
            let f = (t * 30.0).floor() as u32;
            eye = add(eye, [(hash01(f, 1) - 0.5) * amp, (hash01(f, 2) - 0.5) * amp, (hash01(f, 3) - 0.5) * amp]);
            fov *= 1.0 - 0.07 * kick * hot;
        }
        let proj = perspective(fov, w / h, 0.25, FAR);
        let view = look_at(eye, look, up);
        let vp = mat_mul(&proj, &view);

        // 走査の前線 (セクションの頭から広がる)。光は見えている街の端と最も高い屋上まで必ず届かせる
        let u = (ts / sc.sweep).clamp(0.0, 1.0) as f32;
        let mut band = 3.5 + 5.0 * light + 2.5 * kick;
        if loud {
            band *= 1.25 + 0.6 * hot;
            band += 4.0 * level * hot;
        }
        let cur = self.front_at(geo, si, t);
        let (origin, radius, heading, fade) = cur.map_or((sc.origin, 1e4, sc.heading, 0.0), |f| (f.origin, f.radius, f.heading, f.fade));
        let progress_w = if loud { 1.0 } else { u };
        // ひとつ前の光がまだ伸びきっていなければ、打ち切らずに最後まで伸ばす (同じ区間の前の拍、または前の区間の最後の光)
        let prev = cur.and_then(|f| f.prev).and_then(|(psi, pt)| self.front_at_pulse(geo, psi, pt, t)).or_else(|| {
            if si > 0 && t - sc.start < self.bar_len * 2.0 { self.front_at(geo, si - 1, t).filter(|f| f.radius < 1e3) } else { None }
        });
        // 最初の走査の前線が街を組み上げていく (層ごとに少し遅れて: 線路 → 道路 → 建物 → 人と車)
        let reveal = if si > 0 { 1e4 } else { radius + band * 1.5 + if u >= 1.0 { 1e4 } else { 0.0 } };
        // 小節頭のピン (山場は毎拍)
        let ping_src: Vec<(f64, f32)>;
        let pings: &[(f64, f32)] = if loud {
            ping_src = self.beat_times.iter().map(|&b| (b, 0.6 + 0.4 * hot)).collect();
            &ping_src
        } else {
            &self.downbeats
        };
        let ping = match pings.partition_point(|d| d.0 <= t).checked_sub(1) {
            Some(i) => {
                let (tb, s) = pings[i];
                let age = (t - tb) as f32;
                // 波紋は 1 小節で街を渡り、小節の長さに合わせて消える
                let bl = self.bar_len.max(0.3) as f32;
                let bl = if loud { bl / self.beats_per_bar.max(1) as f32 * 2.0 } else { bl };
                [origin[0], origin[2], age * 110.0 / bl, (-age * 3.2 / bl).exp() * s.clamp(0.3, 1.0)]
            }
            None => [0.0, 0.0, 0.0, 0.0],
        };
        // サーモ表示と投影は山場だけ
        let peak = sc.kind.is_peak();
        let thermal = if peak && sc.energy > 0.55 { edge } else { 0.0 };
        let art = if peak && art_on {
            let bars = ts / self.bar_len.max(0.3);
            let s = if bars < 0.08 {
                bars / 0.08
            } else if bars < 1.0 {
                1.0
            } else {
                (2.0 - bars).max(0.0)
            };
            s as f32
        } else {
            0.0
        };
        // 光の粒の入れ替わり: 16 分音符ごと (BPM に合わせる)
        let beat_hz = if self.bar_len > 0.0 { self.beats_per_bar.max(1) as f64 / self.bar_len } else { 2.0 };
        let flick = (t * (beat_hz * 4.0).clamp(4.0, 24.0)).floor() as f32;
        // 光の通ったあとの余韻: 遅い曲・静かな区間ほど長く残す
        let trail = (45.0 * (2.0 / beat_hz.max(0.5)) as f32 * (1.3 - 0.6 * sc.energy.clamp(0.0, 1.0))).clamp(20.0, 110.0);
        let uniform = CityUniform {
            view_proj: vp,
            cam: [eye[0], eye[1], eye[2], (h / 720.0).clamp(0.8, 2.4)],
            scan: [origin[0], origin[2], radius, band],
            reveal: [reveal, 28.0, t as f32, flick],
            ping,
            // 霞の距離: 高く飛ぶほど、望遠で遠くから撮るほど遠くまで見せる
            look: [1.0, kick, thermal, (75.0 + 1.2 * eye[1].clamp(0.0, 60.0)) * (0.95 / fov).clamp(1.0, 2.8)],
            art: [art, sc.origin[0], sc.origin[2], 34.0],
            col_line: [0.0; 4],
            col_scan: [0.0; 4],
            res: [w, h, (h / 720.0).clamp(0.8, 2.4) * 1.6, progress_w],
            style: [
                match sc.shape {
                    ScanShape::Radial => 0.0,
                    ScanShape::Linear => 1.0,
                    ScanShape::Rise => 2.0,
                },
                // 山場の強いキックの瞬間だけ面が透ける (鼓動に合わせて透ける・透けないを繰り返す)
                match if hot > 0.4 && kick > 0.72 && sc.render != RenderStyle::Lidar { RenderStyle::XRay } else { sc.render } {
                    RenderStyle::Solid => 0.0,
                    RenderStyle::XRay => 1.0,
                    RenderStyle::Lidar => 2.0,
                    RenderStyle::Contour => 3.0,
                    RenderStyle::Spectrum => 4.0,
                },
                heading,
                // 山場の派手さ: 音量とキックで線・面・粒が強く光る
                hot * (0.35 + 0.65 * level.clamp(0.0, 1.0)) + hot * kick,
            ],
            scan2: prev.map_or([0.0; 4], |f| [f.origin[0], f.origin[2], f.radius, band]),
            scan2b: [prev.map_or(0.0, |f| f.heading), prev.map_or(0.0, |f| f.fade), beat_hz as f32, trail],
            spec: [[0.0; 4]; SPEC_BANDS / 4],
            lyric: [0.0; 4],
            power: self.power_at(si, t),
            route: match self.route {
                // 夜明け: 最後のショットに入ってから 4 小節で明けていく
                Some((d, s0)) => [d[0], d[1], s0, smooth(((t - self.depart) / (self.bar_len * 4.0).max(2.0)) as f32)],
                None => [1.0, 0.0, 1e9, 0.0],
            },
            inv_view_proj: mat_inv(&vp),
            focus: {
                // 見ている点までの距離の 6 割 (最大 1 区画) だけ前へ。カメラのいる所は 5×5 の内側に残る
                let fwd = norm(sub(look, eye));
                let fh = norm([fwd[0], 0.0, fwd[2]]);
                let d = (len(sub(look, eye)) * 0.6).min(2.0 * WORLD) * (1.0 - fwd[1].abs()).clamp(0.0, 1.0);
                [eye[0] + fh[0] * d, eye[2] + fh[2] * d, fade, 0.0]
            },
            lyric_move: [0.0, 0.0, 0.0, 1.0],
            lyric_pivot: [0.0; 4],
        };
        let bi = self.beat_times.partition_point(|&b| b <= t);
        let bpb = self.beats_per_bar.max(1) as usize;
        let bar_beat = if bi == 0 { (0, 0) } else { ((bi - 1) / bpb + 1, (bi - 1) % bpb + 1) };
        CityFrame {
            uniform,
            shot: shot.kind,
            cam_pos: eye,
            scan_progress: u,
            scan_index: si,
            section_label: sc.label.clone(),
            section_kind: sc.kind,
            bar_beat,
            shape: sc.shape,
            render: sc.render,
            palette: sc.palette,
            fov,
            shot_start: shot.start,
        }
    }

    /// カットの時刻 (テスト用)
    #[cfg(test)]
    pub fn cut_times(&self) -> Vec<f64> {
        self.shots.iter().map(|s| s.start).collect()
    }

    #[cfg(test)]
    pub fn shot_kinds(&self) -> Vec<ShotKind> {
        self.shots.iter().map(|s| s.kind).collect()
    }
}

// ───────────────────────── 飛行ルート ─────────────────────────

/// 経路の点の間隔 (ワールド単位)
const FDS: f32 = 0.25;
/// 飛行ルートの終わりに、上昇しながら停電していく秒数
const FINALE_SECS: f64 = 6.0;
/// 時刻の表の間隔 (秒)
const FDT: f64 = 0.05;

/// 飛行ルート: 一曲を、カットなしの一本の飛行で撮る。
/// 大通りに沿って街を進み、セクションの切れ目の交差点で曲がる。高さ・速さ・見る角度はセクションでなめらかに変わる
struct Flight {
    /// 経路 (FDS ごとの xz。曲がり角は丸めてある)
    path: Vec<[f32; 2]>,
    /// 経路の各点で必要な最低の高さ (ビルの手前から上がり始め、越えたらゆっくり下りる)
    floor: Vec<f32>,
    /// 時刻 (FDT ごと) → 経路の上の距離
    dist: Vec<f32>,
    /// 時刻 (FDT ごと) → [望む高さ, 見上げる角度 (+ で上), 画角, 横揺れの幅]
    pose: Vec<[f32; 4]>,
    /// 最後に進む向き (夜明けの方角)
    end_dir: [f32; 2],
}

/// セクションごとの飛び方: (速さ, 高さ, 見上げる角度, 画角, 横揺れ)
fn flight_pose(kind: SectionKind, energy: f32, progress: f32) -> [f32; 5] {
    let e = energy.clamp(0.0, 1.0);
    match kind {
        SectionKind::Intro => [6.0, 58.0 - 18.0 * progress, -0.5, 0.8, 0.0],
        SectionKind::Verse => [9.0 + 7.0 * e, 14.0 + 4.0 * (1.0 - e), -0.16, 1.0, 0.25],
        SectionKind::Bridge => [8.0 + 4.0 * e, 24.0, -0.28, 0.9, 0.1],
        SectionKind::Build => [12.0 + 10.0 * e * progress, 12.0 + 30.0 * progress, -0.22, 1.0 + 0.1 * progress, 0.1],
        SectionKind::Chorus | SectionKind::Climax => [22.0 + 16.0 * e, 1.8, -0.04, 1.3, 0.7],
        // ブレイク: 谷間の通りをゆっくり、ビルを見上げながら
        SectionKind::Break => [3.5, 1.4, 0.3, 1.2, 0.0],
        SectionKind::Outro => [7.0, 30.0, -0.25, 0.9, 0.0],
    }
}

fn box_blur(v: &mut [f32], r: usize) {
    if r == 0 || v.len() < 2 {
        return;
    }
    let n = v.len();
    let mut pre = vec![0.0f64; n + 1];
    for i in 0..n {
        pre[i + 1] = pre[i] + v[i] as f64;
    }
    for (i, x) in v.iter_mut().enumerate() {
        let (a, b) = (i.saturating_sub(r), (i + r + 1).min(n));
        *x = ((pre[b] - pre[a]) / (b - a) as f64) as f32;
    }
}

/// 周期 span で繰り返す値の集合 set の中で、target にいちばん近いもの
fn snap_periodic(target: f32, set: &[f32], span: f32) -> f32 {
    let mut best = target;
    let mut bd = f32::INFINITY;
    for &a in set {
        let k = ((target - a) / span).round();
        for kk in [k - 1.0, k, k + 1.0] {
            let v = a + kk * span;
            if (v - target).abs() < bd {
                bd = (v - target).abs();
                best = v;
            }
        }
    }
    best
}

impl Flight {
    #[allow(clippy::too_many_arguments)]
    fn build(
        geo: &CityGeometry,
        seed: u32,
        sections: &[(f64, f64, SectionKind, String, f32)],
        dur: f64,
        bar_len: f64,
        bpm: f32,
        finale: f64,
        downbeat_snap: &dyn Fn(f64) -> f64,
        lyric_spans: &[(f64, f64)],
    ) -> Self {
        let span = 2.0 * WORLD;
        let n_t = ((dur + 4.0) / FDT).ceil() as usize + 1;
        let bpm_k = (bpm.max(40.0) / 120.0).clamp(0.7, 1.5).sqrt();
        // ── 時刻ごとの飛び方 ──
        let mut speed = vec![0.0f32; n_t];
        let mut alt = vec![0.0f32; n_t];
        let mut pitch = vec![0.0f32; n_t];
        let mut fov = vec![0.0f32; n_t];
        let mut sway = vec![0.0f32; n_t];
        for i in 0..n_t {
            let t = i as f64 * FDT;
            let si = sections.partition_point(|s| s.0 <= t).saturating_sub(1);
            let (s0, s1, kind, _, energy) = &sections[si.min(sections.len() - 1)];
            let prog = ((t - s0) / (s1 - s0).max(0.1)).clamp(0.0, 1.0) as f32;
            let mut p = flight_pose(*kind, *energy, prog);
            // 山場は 4 小節ごとに、通りすれすれ ↔ 屋上の上を交互に (急降下で通りへ入り、次の 4 小節で街の上へ抜ける)
            if kind.is_peak() && (((t - s0) / bar_len / 4.0).floor() as i64) % 2 == 1 {
                p[1] = 24.0;
                p[2] = -0.38;
                p[4] = 0.2;
            }
            // 最後の 6 秒: ゆっくりになりながら街の上へ昇り、停電していく街を見下ろす
            if t >= finale {
                let k = smooth(((t - finale) / FINALE_SECS) as f32);
                let d = [p[0] * 0.4, 80.0, -0.6, 1.0, 0.0];
                for (a, b) in p.iter_mut().zip(d) {
                    *a += (b - *a) * k;
                }
            }
            speed[i] = p[0] * bpm_k;
            alt[i] = p[1];
            pitch[i] = p[2];
            fov[i] = p[3];
            sway[i] = p[4];
        }
        // セクションの切れ目は 1 小節かけてなめらかに
        let r = ((bar_len * 0.5 / FDT).round() as usize).max(2);
        for v in [&mut speed, &mut alt, &mut pitch, &mut fov, &mut sway] {
            box_blur(v, r);
            box_blur(v, r);
        }
        // 山場の頭: 2 小節前から上昇し、1 小節前から急降下、頭の拍で通りすれすれに引き起こす
        for (i, (s0, s1, kind, _, _)) in sections.iter().enumerate() {
            if i == 0 || !kind.is_peak() || s1 - s0 < bar_len * 2.0 {
                continue;
            }
            let db = if bar_len < 1.6 { 2.0 } else { 1.0 } * bar_len;
            let (c0, c1) = (downbeat_snap(s0 - 2.0 * db), downbeat_snap(s0 - db));
            let i0 = (c0 / FDT).max(0.0) as usize;
            let base = alt.get(i0).copied().unwrap_or(20.0);
            let top = base.max(42.0 + 12.0 * hash01(seed ^ 0xD1FE, i as u32));
            let floor = 1.8;
            for (j, a) in alt.iter_mut().enumerate() {
                let t = j as f64 * FDT;
                if t >= c0 && t < c1 {
                    let u = smooth(((t - c0) / (c1 - c0).max(0.1)) as f32);
                    *a += (top - *a) * u;
                } else if t >= c1 && t < *s0 {
                    // 頂点では止まってから落ち始め、通りの手前で速さを殺して引き起こす (向きが急に反転しない)
                    let u = ((t - c1) / (s0 - c1).max(0.1)) as f32;
                    let e = u * u * u * (u * (u * 6.0 - 15.0) + 10.0);
                    *a = floor + (top - floor) * (1.0 - e);
                } else if t >= *s0 && t < s0 + bar_len {
                    let u = smooth(((t - s0) / bar_len) as f32);
                    *a = floor + (*a - floor) * u;
                }
            }
        }
        // 進んだ距離
        let mut dist = vec![0.0f32; n_t];
        for i in 1..n_t {
            dist[i] = dist[i - 1] + speed[i] * FDT as f32;
        }
        let total = dist[n_t - 1] + 200.0;

        // ── 経路: 大通りを進み、交差点で曲がる (x と z を交互に。全体として一方向へ進む階段状) ──
        let vert = |s: &&Street| (s.a[0] - s.b[0]).abs() < 1e-3;
        let pick = |v: bool, min_w: f32| -> Vec<f32> {
            geo.streets.iter().filter(|s| vert(s) == v && s.width >= min_w).map(|s| if v { s.a[0] } else { s.a[1] }).collect()
        };
        let mut ax = pick(true, 2.5);
        let mut az = pick(false, 2.5);
        if ax.is_empty() {
            ax = pick(true, 0.0);
        }
        if az.is_empty() {
            az = pick(false, 0.0);
        }
        if ax.is_empty() {
            ax.push(0.0);
        }
        if az.is_empty() {
            az.push(0.0);
        }
        let sx = if hash01(seed ^ 0x51A7, 1) < 0.5 { 1.0 } else { -1.0 };
        let sz = if hash01(seed ^ 0x51A7, 2) < 0.5 { 1.0 } else { -1.0 };
        let mut along_x = hash01(seed ^ 0x51A7, 3) < 0.5;
        let lm = geo.landmarks.first().map_or([0.0, 0.0, 0.0], |l| l.pos);
        // 歌詞の行の途中で曲がると、刻んだ歌詞がすぐ画面の外へ流れてしまう。
        // 曲がる時刻が行の途中なら、近いほうの行の切れ目へ寄せる (行の頭の 1.2 秒前に曲がるか、行の終わりの後)。
        // 寄せる幅は 1.5 小節まで (それより長い行は、曲の構成に合わせた位置のまま)
        let calm = |t: f64| -> f64 {
            let Some(&(a, b)) = lyric_spans.iter().find(|l| l.0 - 1.2 < t && t < l.1) else { return t };
            let (before, after) = (a - 1.2, b + 0.3);
            let c = if t - before <= after - t { before } else { after };
            if (c - t).abs() <= bar_len * 1.5 && lyric_spans.iter().all(|l| !(l.0 - 1.2 < c && c < l.1)) { c.max(0.0) } else { t }
        };
        // 曲がる時刻: セクションの切れ目 (山場の頭は急降下でまっすぐ入るので除く)、長い山場の途中。旅立ちのあとは曲がらない
        let mut turns: Vec<f32> = Vec::new();
        for (i, (s0, s1, kind, _, _)) in sections.iter().enumerate() {
            if i > 0 && !kind.is_peak() && *s0 < finale - bar_len * 4.0 {
                turns.push(dist[((calm(*s0) / FDT) as usize).min(n_t - 1)]);
            }
            if kind.is_peak() && s1 - s0 > bar_len * 8.0 {
                let m = calm(downbeat_snap((s0 + s1) * 0.5));
                if m < finale - bar_len * 4.0 {
                    turns.push(dist[((m / FDT) as usize).min(n_t - 1)]);
                }
            }
        }
        turns.sort_by(|a, b| a.total_cmp(b));
        let mut cur = if along_x {
            [lm[0] - sx * 40.0, snap_periodic(lm[2], &az, span)]
        } else {
            [snap_periodic(lm[0], &ax, span), lm[2] - sz * 40.0]
        };
        let mut way = vec![cur];
        let mut walked = 0.0f32;
        for ts in turns {
            let want = ts - walked;
            if want < 25.0 {
                continue;
            }
            // 曲がる交差点: 進む向きで want 先にいちばん近い大通り (近すぎれば次の大通り)
            let (c, set, sg) = if along_x { (cur[0], &ax, sx) } else { (cur[1], &az, sz) };
            let mut v = snap_periodic(c + sg * want, set, span);
            if (v - c) * sg < 20.0 {
                v = snap_periodic(c + sg * (want + 30.0), set, span);
            }
            if (v - c) * sg < 20.0 {
                continue;
            }
            walked += (v - c).abs();
            if along_x {
                cur[0] = v;
            } else {
                cur[1] = v;
            }
            way.push(cur);
            along_x = !along_x;
        }
        // 最後の道を曲の終わりまで伸ばす
        let rest = (total - walked).max(50.0);
        if along_x {
            cur[0] += sx * rest;
        } else {
            cur[1] += sz * rest;
        }
        way.push(cur);
        let end_dir = if along_x { [sx, 0.0] } else { [0.0, sz] };
        // 点に並べてから、曲がり角を丸める
        let mut path: Vec<[f32; 2]> = Vec::new();
        for w in way.windows(2) {
            let (a, b) = (w[0], w[1]);
            let l = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
            let n = (l / FDS).round().max(1.0) as usize;
            for k in 0..n {
                let q = k as f32 / n as f32;
                path.push([a[0] + (b[0] - a[0]) * q, a[1] + (b[1] - a[1]) * q]);
            }
        }
        path.push(cur);
        // 曲がり角は交差点の中で曲がりきる程度に丸める (大通りの幅は 3)
        let rad = (1.5 / FDS) as usize;
        let mut xs: Vec<f32> = path.iter().map(|p| p[0]).collect();
        let mut zs: Vec<f32> = path.iter().map(|p| p[1]).collect();
        box_blur(&mut xs, rad);
        box_blur(&mut zs, rad);
        let path: Vec<[f32; 2]> = xs.into_iter().zip(zs).collect::<Vec<_>>().into_iter().map(|(x, z)| [x, z]).collect();
        let mut fl = Self { path, floor: Vec::new(), dist, pose: Vec::new(), end_dir };
        fl.pose = (0..n_t).map(|i| [alt[i], pitch[i], fov[i], sway[i]]).collect();
        fl
    }

    /// 経路の各点で必要な最低の高さを決める (郊外で低くなるぶんは plan 側の倍率で)
    fn build_floor(&mut self, geo: &CityGeometry, suburb: &dyn Fn(f32, f32) -> f32) {
        let n = self.path.len();
        let mut need = vec![0.0f32; n];
        for (i, nd) in need.iter_mut().enumerate() {
            let p = self.path[i];
            let tg = self.tangent(i as f32 * FDS);
            let side = [-tg[1], tg[0]];
            let mut m = 0.0f32;
            for b in [0.0, 0.9, -0.9] {
                let q = [p[0] + side[0] * b, p[1] + side[1] * b];
                m = m.max(geo.roof_at(q[0], q[1]) * suburb(q[0], q[1]));
            }
            // 少し先 (経路に沿って。曲がり角の先も)
            for a in [2.5f32, 5.0, 8.0] {
                let q = self.pos(i as f32 * FDS + a);
                m = m.max(geo.roof_at(q[0], q[1]) * suburb(q[0], q[1]));
            }
            // 屋上の上を飛ぶときは屋上が画面をふさがないよう高めに
            *nd = if m > 0.05 { m + 4.5 } else { 0.0 };
        }
        // 手前から上がり始め (傾き 0.6)、越えたらゆっくり下りる (傾き 0.35)
        for i in (0..n.saturating_sub(1)).rev() {
            need[i] = need[i].max(need[i + 1] - 0.6 * FDS);
        }
        for i in 1..n {
            need[i] = need[i].max(need[i - 1] - 0.35 * FDS);
        }
        self.floor = need;
        // 時刻ごとの高さ = 望む高さと建物を越える高さの大きいほう。速く飛ぶと距離での傾きが時間では急になり、
        // ビルを越えるたびに跳ね上がって落ちるので、時間で丸める。
        // 先に幅 2r で最大値を取ってから半径 r の平均を 2 回かけるので、丸めたあとも建物より下へは行かない
        let r = (0.35 / FDT).round() as usize;
        let want: Vec<f32> = (0..self.pose.len()).map(|i| self.pose[i][0].max(self.floor_at(self.dist[i]))).collect();
        let mut y: Vec<f32> = (0..want.len())
            .map(|i| want[i.saturating_sub(2 * r)..(i + 2 * r + 1).min(want.len())].iter().fold(f32::MIN, |m, &v| m.max(v)))
            .collect();
        box_blur(&mut y, r);
        box_blur(&mut y, r);
        for (p, v) in self.pose.iter_mut().zip(y) {
            p[0] = v;
        }
    }

    fn at_s(&self, v: &[[f32; 2]], s: f32) -> [f32; 2] {
        let f = (s / FDS).clamp(0.0, (v.len() - 1) as f32);
        let i = (f.floor() as usize).min(v.len().saturating_sub(2));
        let k = f - i as f32;
        let (a, b) = (v[i], v[(i + 1).min(v.len() - 1)]);
        [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]
    }

    fn floor_at(&self, s: f32) -> f32 {
        if self.floor.is_empty() {
            return 0.0;
        }
        let f = (s / FDS).clamp(0.0, (self.floor.len() - 1) as f32);
        let i = (f.floor() as usize).min(self.floor.len().saturating_sub(2));
        let k = f - i as f32;
        self.floor[i] + (self.floor[(i + 1).min(self.floor.len() - 1)] - self.floor[i]) * k
    }

    fn pos(&self, s: f32) -> [f32; 2] {
        self.at_s(&self.path, s)
    }

    fn tangent(&self, s: f32) -> [f32; 2] {
        let (a, b) = (self.pos(s - 1.5), self.pos(s + 1.5));
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let l = (dx * dx + dz * dz).sqrt().max(1e-4);
        [dx / l, dz / l]
    }

    fn sample(&self, t: f64) -> (f32, [f32; 4]) {
        let f = (t.max(0.0) / FDT).min((self.dist.len() - 1) as f64);
        let i = (f.floor() as usize).min(self.dist.len().saturating_sub(2));
        let k = (f - i as f64) as f32;
        let j = (i + 1).min(self.dist.len() - 1);
        let d = self.dist[i] + (self.dist[j] - self.dist[i]) * k;
        let mut p = [0.0f32; 4];
        for (n, v) in p.iter_mut().enumerate() {
            *v = self.pose[i][n] + (self.pose[j][n] - self.pose[i][n]) * k;
        }
        (d, p)
    }

    /// 目の位置 (高さは建物を避けたあと)
    fn eye(&self, t: f64, motion: f32) -> [f32; 3] {
        let (s, p) = self.sample(t);
        let c = self.pos(s);
        let tg = self.tangent(s);
        let side = [-tg[1], tg[0]];
        // 山場は車線を縫うように左右へ
        let sw = p[3].min(0.7) * (0.5 + 0.5 * motion) * (s * 0.11).sin();
        let bob = 0.15 * (t as f32 * 0.9).sin() * (0.5 + motion);
        let y = p[0].max(self.floor_at(s)) + bob;
        [c[0] + side[0] * sw, y, c[1] + side[1] * sw]
    }

    /// 進む向き (時刻のまわりで平均する。曲がり角では少し先取りして、なめらかに向きを変える)
    fn heading(&self, t: f64) -> [f32; 2] {
        let mut h = [0.0f32; 2];
        // 前後 (先を多めに) 1.5 秒ほどで平均する。速く飛んでも曲がり角で首を急に振らない
        for k in -6..=10 {
            let (s, _) = self.sample(t + k as f64 * 0.1);
            let tg = self.tangent(s);
            h[0] += tg[0];
            h[1] += tg[1];
        }
        let l = (h[0] * h[0] + h[1] * h[1]).sqrt();
        if l < 1e-3 {
            let (s, _) = self.sample(t);
            return self.tangent(s);
        }
        [h[0] / l, h[1] / l]
    }

    /// カメラ: 位置・注視点・上方向・画角
    fn camera(&self, t: f64, motion: f32) -> ([f32; 3], [f32; 3], [f32; 3], f32) {
        let (s, p) = self.sample(t);
        let eye = self.eye(t, motion);
        let tg = self.heading(t);
        // 上下の動き (急降下では前へ落ちていくように見下ろす)
        let e2 = self.eye(t + 0.25, motion);
        let (s2, _) = self.sample(t + 0.25);
        let vh = (s2 - s).max(0.05);
        let climb = ((e2[1] - eye[1]) / vh).clamp(-3.0, 3.0);
        // 上がるときは見上げない (空しか映らなくなる)。下りるときだけ前へ落ちるように見下ろす
        let pitch = (p[1] + 0.8 * climb.min(0.0).atan()).clamp(-1.35, 1.2);
        let fwd = norm([tg[0] * pitch.cos(), pitch.sin(), tg[1] * pitch.cos()]);
        let look = add(eye, scale(fwd, 20.0));
        // 曲がるときは内側へ傾く (バンク)
        let (ta, tb) = (self.heading(t - 0.3), self.heading(t + 0.3));
        let turn = (ta[0] * tb[1] - ta[1] * tb[0]).clamp(-1.0, 1.0);
        let side = [-tg[1], 0.0, tg[0]];
        let roll = (turn * 0.35).clamp(-0.25, 0.25) + 0.06 * p[3] * (s * 0.11).cos();
        let up = if fwd[1].abs() > 0.97 { [tg[0], 0.0, tg[1]] } else { norm(add([0.0, 1.0, 0.0], scale(side, roll))) };
        (eye, look, up, p[2])
    }
}

// ───────────────────────── 歌詞の置き場所 ─────────────────────────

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

/// 歌詞の板の上の、見えるかを調べる点 (板の中の割合。横 12 × 縦 3。細いビルが文字の前に立っていても見逃さない間隔)
const PROBE_COLS: usize = 12;
const LYRIC_PROBES: [[f32; 2]; PROBE_COLS * 3] = {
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
struct ViewCheck {
    eye: [f32; 3],
    vp: [[f32; 4]; 4],
    w: f32,
    h: f32,
}

impl CityPlan {
    /// 撮り方 (ショット) とカメラ。画角や傾きのショットごとのばらつきまで入れる (キックの揺れは入れない)
    fn base_view(&self, geo: &CityGeometry, shot: &Shot, t: f64, motion: f32) -> ([f32; 3], [f32; 3], [f32; 3], f32) {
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

    fn shot_at(&self, t: f64) -> Shot {
        let i = self.shots.partition_point(|s| s.start <= t).saturating_sub(1);
        self.shots.get(i).cloned().unwrap_or(Shot { start: 0.0, end: 8.0, kind: ShotKind::Establish, seed: self.seed, scan: 0, pivot: 0.0, lift: 0.0 })
    }

    /// 板の上の調べる点 (投影の板は真下の屋上の高さ)
    fn lyric_probes(&self, geo: &CityGeometry, wall: &LyricWall) -> [[f32; 3]; PROBE_COLS * 3] {
        LYRIC_PROBES.map(|q| {
            let mut p = add(wall.origin, add(scale(wall.right, wall.width * q[0]), scale(wall.up, wall.height * q[1])));
            if wall.drape {
                p[1] = geo.roof_at(p[0], p[2]) * self.suburb_scale(p[0], p[2]) + 0.12;
            }
            p
        })
    }

    /// 目から点まで、手前の建物にさえぎられていないか (`skip`: 点の手前のこの長さは調べない。壁に刻むときの自分の壁)
    fn unblocked(&self, geo: &CityGeometry, eye: [f32; 3], p: [f32; 3], skip: f32) -> bool {
        let d = sub(p, eye);
        let l = len(d);
        if l < 1.5 {
            return true;
        }
        // 細いビルを飛ばさない細かさで (屋上の地図は 0.5 単位)
        let n = (l / 0.4).clamp(8.0, 256.0) as usize;
        for k in 1..n {
            let u = k as f32 / n as f32;
            // 板のすぐ手前 (自分の壁や屋上) は調べない
            if l * (1.0 - u) < skip {
                break;
            }
            let q = add(eye, scale(d, u));
            if geo.roof_at(q[0], q[2]) * self.suburb_scale(q[0], q[2]) > q[1] + 0.1 {
                return false;
            }
        }
        true
    }

    /// 1 つのカメラから見た読みやすさ (0..1)。文字の板がほぼ全部、画面の中に隠れずに見えていなければ 0
    fn lyric_score(&self, geo: &CityGeometry, wall: &LyricWall, probes: &[[f32; 3]; PROBE_COLS * 3], v: &ViewCheck) -> f32 {
        // 空中の幕は、ビルの中に食い込んでいたら使わない (食い込んだ所の文字はビルの面に隠れる)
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
            // 投影: 文字は目から見えている面に映るので隠れない。光が空へ抜けて (どこにも当たらず) 消えないこと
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
        // ほぼ全部 (1 つ欠けるまで) 見えていること
        if seen + 1 < LYRIC_PROBES.len() {
            return 0.0;
        }
        let at = |x: f32, y: f32| add(wall.origin, add(scale(wall.right, wall.width * x), scale(wall.up, wall.height * y)));
        let (Some(l), Some(r), Some(b), Some(t)) =
            (project(&v.vp, at(0.1, 0.5), v.w, v.h), project(&v.vp, at(0.9, 0.5), v.w, v.h), project(&v.vp, at(0.5, 0.2), v.w, v.h), project(&v.vp, at(0.5, 0.8), v.w, v.h))
        else {
            return 0.0;
        };
        let pw = ((r[0] - l[0]).powi(2) + (r[1] - l[1]).powi(2)).sqrt();
        let ph = ((t[0] - b[0]).powi(2) + (t[1] - b[1]).powi(2)).sqrt();
        // 文字が左右反転して見えないよう、右へ読める向きか
        // 小さすぎて読めない (画面の幅の 18% 未満) ものも使わない
        if r[0] < l[0] || pw < v.w * 0.18 || ph < v.h * 0.03 {
            return 0.0;
        }
        (pw / (v.w * 0.35)).min(1.0) * (ph / (v.h * 0.06)).min(1.0) * if seen == LYRIC_PROBES.len() { 1.0 } else { 0.85 }
    }

    fn view_check(&self, geo: &CityGeometry, t: f64, size: (f32, f32), motion: f32) -> (ViewCheck, [f32; 3], [f32; 3], f32) {
        let (w, h) = (size.0.max(1.0), size.1.max(1.0));
        let shot = self.shot_at(t);
        let (eye, look, up, fov) = self.base_view(geo, &shot, t, motion);
        let vp = mat_mul(&perspective(fov, w / h, 0.25, FAR), &look_at(eye, look, up));
        (ViewCheck { eye, vp, w, h }, norm(sub(look, eye)), up, fov)
    }

    /// 歌詞の行を刻む場所: 行の頭から (同じショットの間) カメラから見えていて、手前のビルに隠れず、読める大きさに映る壁か空中の幕。
    /// 長く見え続ける場所ほど優先し、1 秒も見えない場所は選ばない。どこも見えなければ None (見えない所には刻まない)
    pub fn lyric_place(&self, geo: &CityGeometry, t0: f64, t1: f64, size: (f32, f32), motion: f32) -> Option<LyricWall> {
        let shot = self.shot_at(t0);
        let t1 = t1.min(shot.end - 0.05).max(t0 + 0.05);
        // 0.5 秒ごと (4〜12 回) に、その時刻のカメラから見えるかを調べる
        let n = (((t1 - t0) / 0.5).ceil() as usize + 1).clamp(4, 12);
        let views: Vec<(ViewCheck, [f32; 3], [f32; 3], f32)> = (0..n).map(|k| self.view_check(geo, t0 + (t1 - t0) * k as f64 / (n - 1) as f64, size, motion)).collect();
        let (w, h) = (size.0.max(1.0), size.1.max(1.0));
        let span = 2.0 * WORLD;
        let mut cands: Vec<LyricWall> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (vi, (v, fwd, up, fov)) in views.iter().enumerate() {
            let cam = v.eye;
            // 見下ろしているとき: 画面の中ほどの街の上に、光の文字を水平に浮かべる (屋上より少し上なので手前のビルに隠れない)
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
            // 行く手の空に、こちらを向いた光の看板 (通りを低く飛ぶときなど、こちらを向いた壁が無いとき用)。
            // 足元は周りの屋上より上なので、近づくにつれて大きくなる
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
            // 行く手の空中に、カメラの方を向いた光の幕 (飛んでいる先は空いているので隠れにくい)。
            // 見下ろしていても、幕は進む向きの少し下に置く
            // ビルの谷間など、どこにも置けないとき用: カメラの前の仮の面から、壁と路面へ投影する。
            // 画面の中ほどより少し下 (路面と左右の壁に当たる所)、画面の幅の半分の大きさ
            if vi == 0 {
                cands.push(ProjCam { eye: cam, fwd: *fwd, up: *up, fov: *fov }.panel(w / h));
            }
            if vi == 0 {
                let fh = norm([fwd[0], 0.0, fwd[2]]);
                let mut spots: Vec<[f32; 3]> = [16.0f32, 22.0, 30.0].iter().map(|&dd| add(cam, add(scale(fh, dd), [0.0, (fwd[1] * dd).max(-dd * 0.2), 0.0]))).collect();
                // 視線の上、または画面の上寄り (前へ進むと画面の下へ流れていくので、上寄りに置くと長く見える)
                for lift in [0.0f32, 0.18, 0.32] {
                    let dir = norm(add(*fwd, scale(*up, lift)));
                    for dd in [16.0f32, 24.0, 34.0, 48.0, 66.0, 90.0] {
                        spots.push(add(cam, scale(dir, dd)));
                    }
                }
                let mut spots: Vec<([f32; 3], f32)> = spots.into_iter().map(|c| (c, 0.38)).collect();
                // 速く飛ぶとき用: 進む向きの遠くに小さめに (近づきながら大きくなり、くぐり抜ける)
                for dd in [50.0f32, 70.0, 95.0] {
                    spots.push((add(cam, add(scale(fh, dd), [0.0, (fwd[1] * dd).max(-dd * 0.12), 0.0])), 0.2));
                }
                for (c, k) in spots {
                    let nrm = norm(sub(cam, c));
                    let right = norm(cross(scale(nrm, -1.0), *up));
                    let upv = cross(right, scale(nrm, -1.0));
                    let dist = len(sub(cam, c));
                    // 近づくと大きくなるので、はじめは画面の 4 割弱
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
                // 郊外で低くなるぶんも入れた高さ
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
                    // 幅の広い面は、空中の看板と同じに扱う (いままでどおり)
                    cands.push(LyricWall { origin, right, up: upv, width, height, drape: false, on_wall: width < 20.0, project: false, vertical: false });
                }
            }
        }
        let mut best: Option<(f32, LyricWall)> = None;
        let mut proj: Option<LyricWall> = None;
        let eye0 = views[0].0.eye;
        for c in cands {
            let probes = self.lyric_probes(geo, &c);
            // 行の頭で見えていなければ使わない
            let first = self.lyric_score(geo, &c, &probes, &views[0].0);
            if first <= 0.0 {
                continue;
            }
            // 行の頭から続けて見えている長さ (カメラに合わせて少し動くぶんも入れて調べる)
            let mut sum = first;
            let mut run = 1;
            for (vi, v) in views.iter().enumerate().skip(1) {
                // 投影はカメラと一緒に動き向きを変えるので、そのときのカメラの前の面で調べる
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
            // 1 秒 (行が短ければ行の終わりまで) は見えていること
            if (run - 1) as f64 * step < 1.0f64.min(t1 - t0) - 1e-3 {
                continue;
            }
            let cover = run as f32 / n as f32;
            // 空中の幕より、ビルの壁に刻むほうを少し優先する。
            // 行の途中では刻み直さないので、行の終わりまで見え続ける場所をより強く優先する
            let on_wall = c.is_wall();
            let score = sum / n as f32 * cover * cover * if on_wall { 1.0 } else { 0.8 };
            if c.project {
                proj = Some(c);
            } else if cover >= 0.6 && best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, c));
            }
        }
        // 投影は、壁や空中に行の 6 割以上見え続ける所が無いときの控え (ビルの谷間など)
        best.map(|b| b.1).or(proj)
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

    /// 刻んだ歌詞の動き: (動かす量, 大きさの倍率)。動かす量は `lyric_offset` の説明のとおり。
    /// 空中の幕は、刻んだときより近づいたぶんだけ縮める (画面の上の大きさをほぼ保ち、画面からはみ出さない。最小 0.35 倍)
    pub fn lyric_motion(wall: &LyricWall, eye0: [f32; 3], eye: [f32; 3], dt: f64) -> ([f32; 3], f32) {
        let m = Self::lyric_offset(wall, eye0, eye, dt);
        if wall.drape || wall.is_wall() || wall.project {
            return (m, 1.0);
        }
        let c = wall.center();
        let (d0, d1) = (len(sub(c, eye0)), len(sub(add(c, m), eye)));
        (m, (d1 / d0.max(1e-3)).clamp(0.35, 1.0))
    }

    /// 刻んだ歌詞を、カメラの動きに合わせて動かす量 (刻んでから `dt` 秒で、目が `eye0` から `eye` へ動いたとき)。
    /// 空中の幕はカメラの動きの 3 割ほど付いてくる (通り過ぎるまでの時間が延びる)。
    /// 速く飛ぶほど多く付いてきて、近づく速さを秒速 12 ほどに抑える (サビの速い飛行でも行の間に読める)。
    /// ビルの壁の文字は壁の面に沿ってわずかにずれるだけ (壁からはみ出さない)
    fn lyric_offset(wall: &LyricWall, eye0: [f32; 3], eye: [f32; 3], dt: f64) -> [f32; 3] {
        if wall.drape {
            return [0.0; 3];
        }
        let d = sub(eye, eye0);
        // 投影: 投影の元はカメラと一緒に動く (文字は画面の同じ所に映ったまま、流れていく壁と路面の上を滑る)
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
    #[cfg(test)]
    pub fn lyric_visible(&self, geo: &CityGeometry, wall: &LyricWall, t: f64, size: (f32, f32), motion: f32) -> bool {
        let (v, ..) = self.view_check(geo, t, size, motion);
        let probes = self.lyric_probes(geo, wall);
        self.lyric_score(geo, wall, &probes, &v) > 0.0
    }
}

// ───────────────────────── HUD ─────────────────────────

/// HUD に出す値 (曲の実際の値)。
pub struct HudInput<'a> {
    pub score: &'a VisualScore,
    pub t: f64,
    pub title: &'a str,
    /// 今の音量 (0..1)
    pub level: f32,
    /// 画面左の余白 (Stage のナビゲーションが出ている間は右へずらす)
    pub left: f32,
    /// 左上が空いているか (解析 HUD を出していないとき)
    pub top_left_free: bool,
    /// 見せる量 (0..1)
    pub alpha: f32,
}

fn kind_label(k: SectionKind) -> &'static str {
    match k {
        SectionKind::Intro => "INTRO",
        SectionKind::Verse => "VERSE",
        SectionKind::Build => "BUILD",
        SectionKind::Climax => "CLIMAX",
        SectionKind::Chorus => "CHORUS",
        SectionKind::Bridge => "BRIDGE",
        SectionKind::Break => "BREAK",
        SectionKind::Outro => "OUTRO",
    }
}

/// スキャン都市の HUD (文字と枠)。値はすべて曲の解析結果と再生位置から。
pub fn hud(f: &CityFrame, inp: &HudInput, size: (f32, f32)) -> (Vec<crate::render::text::HudLabel>, Vec<crate::render::UiRect>) {
    use crate::render::UiRect;
    use crate::render::text::HudLabel;
    let (w, h) = size;
    let k = (h / 1080.0).clamp(0.7, 2.2);
    let a = (inp.alpha.clamp(0.0, 1.0) * 255.0) as u8;
    let fa = |x: f32| (x * a as f32) as u8;
    let white = [222u8, 236, 246, fa(0.85)];
    let dim = [170u8, 190, 205, fa(0.6)];
    let accent = [255u8, 138, 58, fa(0.95)];
    let m = 30.0 * k;
    let left = inp.left.max(m);
    let mut labels = Vec::new();
    let mut lab = |text: String, x: f32, y: f32, size: f32, color: [u8; 4], right: bool| labels.push(HudLabel { text, x, y, size, color, right });
    let music = &inp.score.music;
    let t = inp.t.max(0.0);

    // 左上: 区間
    if inp.top_left_free {
        lab(format!("SCAN // {} {}", kind_label(f.section_kind), f.section_label), left, m, 17.0 * k, accent, false);
        lab(
            format!("SEC-{:02}   PASS {:03}%", f.scan_index + 1, (f.scan_progress * 100.0).round() as u32),
            left,
            m + 24.0 * k,
            12.5 * k,
            white,
            false,
        );
    }
    // 右上: 経過時間・テンポ・小節
    let cs = ((t * 100.0) as u64) % 100;
    lab(format!("{:02}:{:02}.{:02}", (t as u64) / 60, (t as u64) % 60, cs), w - m, m - 4.0 * k, 28.0 * k, white, true);
    let bpm = if music.bpm > 0.0 { format!("{:.1} BPM", music.bpm) } else { "-- BPM".into() };
    lab(format!("{bpm}  ·  {}", music.key.name()), w - m, m + 32.0 * k, 12.5 * k, dim, true);
    lab(format!("BAR {:03}.{}", f.bar_beat.0, f.bar_beat.1), w - m, m + 50.0 * k, 12.5 * k, accent, true);

    // 左下: 解析値
    let chord = inp.score.chord_at(t).map(|(_, c)| c.name()).unwrap_or_else(|| "--".into());
    let n = (inp.level.clamp(0.0, 1.0) * 10.0).round() as usize;
    let meter = format!("{}{}", "▮".repeat(n), "▯".repeat(10 - n));
    let rows = [
        format!("KEY    {}", music.key.name()),
        format!("CHORD  {chord}"),
        format!("LEVEL  {meter}"),
        format!("SHOT   {}", f.shot.hud_label()),
        format!("LENS   {:03.0} MM", 12.0 / (f.fov * 0.5).tan()),
        format!("MODE   {} / {} / {}", f.render.hud_label(), f.shape.hud_label(), f.palette.hud_label()),
        format!("ALT    {:05.1} M", (f.cam_pos[1] * 10.0).max(0.0)),
    ];
    let lh = 17.0 * k;
    let base = h - m - lh * rows.len() as f32;
    for (i, r) in rows.into_iter().enumerate() {
        lab(r, left, base + lh * i as f32, 12.0 * k, if i == 3 { accent } else { white }, false);
    }

    // 右下: 曲名と進み
    let dur = music.duration.max(1.0);
    let title: String = inp.title.chars().take(36).collect::<String>().to_uppercase();
    lab(format!("SRC  {title}"), w - m, h - m - 30.0 * k, 12.0 * k, dim, true);
    lab(format!("{} / {}", mmss(t), mmss(dur)), w - m, h - m - 13.0 * k, 12.0 * k, white, true);

    let mut rects = Vec::new();
    let clip = [0.0, 0.0, w, h];
    let rgba = |c: [u8; 4]| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, c[3] as f32 / 255.0];
    // 画面の四隅の枠
    let fm = 16.0 * k;
    rects.push(UiRect {
        rect: [fm, fm, w - 2.0 * fm, h - 2.0 * fm],
        clip,
        fill: [0.0; 4],
        border: rgba([200, 220, 235, fa(0.35)]),
        params: [0.0, 1.2 * k, -1.0, 0.0],
    });
    // 進みのバー
    let bw = 220.0 * k;
    let (bx, by) = (w - m - bw, h - m + 6.0 * k);
    rects.push(UiRect { rect: [bx, by, bw, 2.0 * k], clip, fill: rgba([200, 220, 235, fa(0.25)]), border: [0.0; 4], params: [0.0; 4] });
    rects.push(UiRect { rect: [bx, by, bw * (t / dur).clamp(0.0, 1.0) as f32, 2.0 * k], clip, fill: rgba(accent), border: [0.0; 4], params: [0.0; 4] });
    (labels, rects)
}

fn mmss(t: f64) -> String {
    let s = t.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_city() {
        let a = CityGeometry::generate(42, &CityProfile::default());
        let b = CityGeometry::generate(42, &CityProfile::default());
        assert_eq!(a.segs.len(), b.segs.len());
        assert_eq!(a.points.len(), b.points.len());
        let c = CityGeometry::generate(43, &CityProfile::default());
        assert_ne!(a.segs.len() + a.points.len(), c.segs.len() + c.points.len());
    }

    /// 電車はときどき (20 秒ごとに 1 回、13 秒ほど) 走り、走っていない時間もある
    #[test]
    fn trains_run_now_and_then() {
        let g = CityGeometry::generate(7, &CityProfile::default());
        let frames: Vec<usize> = (0..1200).map(|i| g.train_segs(i as f64 * 0.1).len()).collect();
        let running = frames.iter().filter(|&&n| n > 0).count();
        assert!(running > 300 && running < 1000, "電車の走る割合 {running}/1200");
        assert!(frames.iter().all(|&n| n == 0 || n == 7 * 14));
        // 走っている間は少しずつ進む (飛ばない)
        let a = g.train_segs(frames.iter().position(|&n| n > 0).unwrap() as f64 * 0.1 + 1.0);
        let b = g.train_segs(frames.iter().position(|&n| n > 0).unwrap() as f64 * 0.1 + 1.05);
        let d = ((a[0].a[0] - b[0].a[0]).powi(2) + (a[0].a[2] - b[0].a[2]).powi(2)).sqrt();
        assert!(d > 0.3 && d < 2.0, "1 コマの移動 {d}");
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
        // 高い所から +x の遠くを見る: 霞が遠いので 2 区画より先まで敷き、背後 (-x) の区画は描かない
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
