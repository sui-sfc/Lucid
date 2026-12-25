//! スキャン都市の 1 曲ぶんの演出計画 (`CityPlan`): 走査・カメラ・停電・歌詞配置。

use super::flight::{FINALE_SECS, Flight};
use super::geometry::CityGeometry;
use super::math::{add, cross, dist_seg, dot, hash_u32, hash01, len, lerp3, look_at, mat_inv, mat_mul, norm, perspective, project, rotate_hue_rgb, scale, smooth, sub};
use super::{
    CityAudioInput, CityFrame, CityPalette, CityUniform, FAR, HEIGHT_WEIGHT, LyricWall, ProjCam, RenderStyle, SPEC_BANDS, ScanShape, ShotKind, Street, WORLD,
};
use lucid_core::VisualScore;
use lucid_core::score::SectionKind;

mod camera;
mod lyric;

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
    /// `beat_times` 内で最初の小節頭に対応するインデックス (前計算して毎フレームの線形探索を無くす)
    first_downbeat_idx: usize,
    bar_len: f64,
    beats_per_bar: u8,
    beat_times: Vec<f64>,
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
    // 最初の走査は街を組み上げるので、引き締まった監視モノクロ＋1点オレンジで開始
    if i == 0 {
        let _ = minor;
        return (S::Radial, R::Solid, P::Surveillance);
    }
    // 0: Radial, 1: Linear, 2: Rise, 3: Grid (直交する大通り沿いの格子走査)
    let shape = match kind {
        SectionKind::Build => pick(&[(0.52, 2), (0.20, 1), (0.16, 3), (0.12, 0)], h[0]),
        SectionKind::Chorus | SectionKind::Climax => pick(&[(0.50, 0), (0.20, 1), (0.18, 3), (0.12, 2)], h[0]),
        SectionKind::Break | SectionKind::Bridge => pick(&[(0.42, 1), (0.22, 2), (0.20, 0), (0.16, 3)], h[0]),
        _ => pick(&[(0.38, 0), (0.28, 1), (0.18, 3), (0.16, 2)], h[0]),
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
    // 監視モノクロ (5) を軸に、曲調に応じて標準・青焼き・暗視・警戒色を織り交ぜる
    let palette = match kind {
        SectionKind::Chorus | SectionKind::Climax => {
            pick(if minor { &[(0.38, 5), (0.30, 0), (0.20, 3), (0.12, 2)] } else { &[(0.35, 5), (0.38, 0), (0.15, 2), (0.12, 3)] }, h[2])
        }
        SectionKind::Break | SectionKind::Bridge | SectionKind::Outro => {
            pick(if minor { &[(0.42, 5), (0.24, 1), (0.20, 4), (0.14, 2)] } else { &[(0.42, 5), (0.24, 2), (0.20, 4), (0.14, 1)] }, h[2])
        }
        _ => pick(if minor { &[(0.45, 5), (0.25, 0), (0.16, 1), (0.14, 2)] } else { &[(0.45, 5), (0.28, 0), (0.17, 2), (0.10, 4)] }, h[2]),
    };
    let shape = [S::Radial, S::Linear, S::Rise, S::Grid][shape as usize];
    let render = [R::Solid, R::XRay, R::Lidar, R::Contour, R::Spectrum][render as usize];
    let palette = [P::Standard, P::NightVision, P::Blueprint, P::Crimson, P::Mono, P::Surveillance][palette as usize];
    (shape, render, palette)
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
        SectionKind::Break => &[(Overhead, 0.28), (LowAngle, 0.24), (LookUp, 0.18), (Telephoto, 0.12), (Establish, 0.10), (DroneLow, 0.08)],
        SectionKind::Verse | SectionKind::Bridge => &[
            (LowAngle, 0.24),
            (Overhead, 0.16),
            (LookUp, 0.16),
            (DroneLow, 0.12),
            (Tracking, 0.10),
            (Orbit, 0.08),
            (DroneFlyover, 0.06),
            (Telephoto, 0.04),
            (Fisheye, 0.04),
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

/// 目標に近い広めの通り: 目標の真横の通り上の点, 進む向き, 幅
fn street_near(geo: &CityGeometry, target: [f32; 3], seed: u32, flip: bool) -> ([f32; 3], [f32; 3], f32) {
    let p = [target[0], target[2]];
    let st = geo
        .streets
        .iter()
        .filter(|s| s.width > 1.5)
        .min_by(|a, b| {
            (dist_seg(p, a.a, a.b) + 4.0 * hash01(seed, a.a[0].to_bits() ^ a.a[1].to_bits()))
                .total_cmp(&(dist_seg(p, b.a, b.b) + 4.0 * hash01(seed, b.a[0].to_bits() ^ b.a[1].to_bits())))
        })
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

impl CityPlan {
    pub fn new(score: &VisualScore, geo: &CityGeometry, route_on: bool) -> Self {
        let m = &score.music;
        let dur = m.duration.max(1.0);
        let bpb = m.beats_per_bar.max(1);
        let bar_len = if m.bpm > 0.0 { 60.0 / m.bpm as f64 * bpb as f64 } else { 2.0 };
        let downbeats: Vec<(f64, f32)> = m.beats.iter().filter(|b| b.downbeat).map(|b| (b.t, b.strength)).collect();
        let beat_times: Vec<f64> = m.beats.iter().map(|b| b.t).collect();
        let first_downbeat_idx = beat_times
            .iter()
            .position(|&b| downbeats.first().is_some_and(|d| (d.0 - b).abs() < 1e-6))
            .unwrap_or(0);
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
            #[cfg(any(test, feature = "test-hooks"))]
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
                    shots.push(Shot {
                        start: dive_start,
                        end: dive_end,
                        kind: ShotKind::DiveBomb,
                        seed: hash_u32(seed ^ 0xD1FE ^ si as u32),
                        scan: si,
                        pivot: sc.start,
                        lift: 0.0,
                    });
                    prev = [Some(ShotKind::DiveBomb), prev[0]];
                    t = dive_end;
                }
            }
            let end = if si + 1 == scans.len() { dur.max(sc.end) + 1.0 } else { sc.end };
            // ショットの長さ: セクションの小節数をフレーズ (2 / 4 / 8 小節) で等分する。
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
                #[cfg(any(test, feature = "test-hooks"))]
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
        let mut plan = Self {
            seed,
            route_on,
            route,
            depart,
            finale,
            flight: None,
            shots,
            scans,
            downbeats,
            first_downbeat_idx,
            bar_len,
            beats_per_bar: bpb,
            beat_times,
        };
        if let Some(mut fl) = flight {
            fl.build_floor(geo, &|x, z| plan.suburb_scale(x, z));
            plan.flight = Some(fl);
        }
        // ショットの通り道でいちばん高い建物より上を飛ぶよう、ショットごとに持ち上げる量を決める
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
                        need = need.max(plan.ground(geo, eye[0], eye[2]) + 5.0 - eye[1]);
                        let f = sub(look, eye);
                        let fh = norm([f[0], 0.0, f[2]]);
                        let down = f[1] / len(f).max(1e-3);
                        for d in [4.0f32, 8.0, 12.0, 16.0] {
                            let p = add(eye, scale(fh, d));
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
        let first_db = self.first_downbeat_idx;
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
            ScanShape::Grid => 175.0 + 1.4 * hmax,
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
        let k = 1.5 + 1.5 * sc.energy.clamp(0.0, 1.0);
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

    /// セクション境界でパレットをなめらかに補間する (Drop / 転調時は瞬時に切替)。
    /// さらにコードの色相ずらし (`chord_hue`) で繊細に呼吸させる。
    pub fn palette_colors_at(&self, si: usize, t: f64, drop: f32, mod_pulse: f32, chord_hue: f32) -> ([f32; 3], [f32; 3]) {
        let cur = self.scans[si].palette.colors();
        let (mut line, mut scan) = if si > 0 && drop < 0.35 && mod_pulse < 0.35 {
            let elapsed = (t - self.scans[si].start).max(0.0) as f32;
            let blend_secs = 0.65f32;
            if elapsed < blend_secs {
                let k = smooth(elapsed / blend_secs);
                let prev = self.scans[si - 1].palette.colors();
                (lerp3(prev.0, cur.0, k), lerp3(prev.1, cur.1, k))
            } else {
                cur
            }
        } else {
            cur
        };
        // コード進行に連動した繊細な色相呼吸 (Mono / Surveillance は無彩色の線を維持)
        if !matches!(self.scans[si].palette, CityPalette::Mono | CityPalette::Surveillance) {
            let shift = (chord_hue * 0.16).clamp(-0.22, 0.22);
            line = rotate_hue_rgb(line, shift);
            scan = rotate_hue_rgb(scan, shift * 0.6 + mod_pulse * 0.45);
        }
        (line, scan)
    }

    /// 再生位置 `t` の街の見え方 (ヒープ確保なし)。
    #[allow(clippy::too_many_arguments)]
    pub fn frame(&self, geo: &CityGeometry, t: f64, size: (f32, f32), motion: f32, light: f32, audio: &CityAudioInput, art_on: bool) -> CityFrame {
        let (w, h) = (size.0.max(1.0), size.1.max(1.0));
        let si = self.scan_at(t);
        let sc = &self.scans[si];
        let shot = self.shot_at(t);
        let (mut eye, look, up, mut fov) = self.base_view(geo, &shot, t, motion);
        let kick = audio.kick;
        let level = audio.level;
        let build = audio.build;
        let drop = audio.drop;
        let mod_pulse = audio.mod_pulse;

        // 山場 (サビ・盛り上がり) の度合い。静かな区間は 0 で、落ち着いた見せ方
        let ts = (t - sc.start).max(0.0);
        let edge = (smooth((ts / 0.6) as f32) * smooth(((sc.end - t) / 0.6) as f32)).clamp(0.0, 1.0);
        let loud = si > 0 && (sc.kind.is_peak() || sc.energy > 0.72);
        let hot = if loud { edge * (0.6 + 0.4 * sc.energy.clamp(0.0, 1.0)) } else { 0.0 };

        // BuildUp では画角をじわっと締めて緊張感を高め、Drop / 転調で一気に開放する
        fov *= (1.0 - 0.06 * build + 0.08 * drop + 0.05 * mod_pulse).clamp(0.75, 1.25);

        // 山場またはドロップ・転調ではキックでカメラが揺れ、画角が一瞬寄る
        let impact = (hot * kick).max(drop * 0.85).max(mod_pulse * 0.5);
        if impact > 0.01 {
            let amp = (0.08 + 0.012 * len(sub(look, eye))) * impact;
            let f = (t * 30.0).floor() as u32;
            eye = add(eye, [(hash01(f, 1) - 0.5) * amp, (hash01(f, 2) - 0.5) * amp, (hash01(f, 3) - 0.5) * amp]);
            fov *= 1.0 - 0.07 * impact;
        }
        let proj = perspective(fov, w / h, 0.25, FAR);
        let view = look_at(eye, look, up);
        let vp = mat_mul(&proj, &view);

        // 走査の前線 (セクションの頭から広がる)
        let u = (ts / sc.sweep).clamp(0.0, 1.0) as f32;
        let mut band = 3.5 + 5.0 * light + 2.5 * kick + 3.5 * drop + 2.5 * mod_pulse;
        // BuildUp 中は走査帯をやや鋭く絞って溜めを強調
        band *= 1.0 - 0.22 * build;
        if loud {
            band *= 1.25 + 0.6 * hot;
            band += 4.0 * level * hot;
        }
        let cur = self.front_at(geo, si, t);
        let (origin, radius, heading, fade) = cur.map_or((sc.origin, 1e4, sc.heading, 0.0), |f| (f.origin, f.radius, f.heading, f.fade));
        let progress_w = if loud { 1.0 } else { u };
        let prev = cur.and_then(|f| f.prev).and_then(|(psi, pt)| self.front_at_pulse(geo, psi, pt, t)).or_else(|| {
            if si > 0 && t - sc.start < self.bar_len * 2.0 {
                self.front_at(geo, si - 1, t).filter(|f| f.radius < 1e3)
            } else {
                None
            }
        });
        let reveal = if si > 0 { 1e4 } else { radius + band * 1.5 + if u >= 1.0 { 1e4 } else { 0.0 } };

        // 小節頭のピン (山場は毎拍、ヒープ確保なしで二分探索)
        let ping_hit = if loud {
            self.beat_times.partition_point(|&b| b <= t).checked_sub(1).map(|i| (self.beat_times[i], 0.6 + 0.4 * hot))
        } else {
            self.downbeats.partition_point(|d| d.0 <= t).checked_sub(1).map(|i| self.downbeats[i])
        };
        let ping = match ping_hit {
            Some((tb, s)) => {
                let age = (t - tb) as f32;
                let bl = self.bar_len.max(0.3) as f32;
                let bl = if loud { bl / self.beats_per_bar.max(1) as f32 * 2.0 } else { bl };
                let boost = 1.0 + 0.8 * drop + 0.5 * mod_pulse;
                [origin[0], origin[2], age * 110.0 / bl, (-age * 3.2 / bl).exp() * s.clamp(0.3, 1.0) * boost]
            }
            None => [0.0, 0.0, 0.0, 0.0],
        };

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
        let beat_hz = if self.bar_len > 0.0 { self.beats_per_bar.max(1) as f64 / self.bar_len } else { 2.0 };
        let flick = (t * (beat_hz * 4.0).clamp(4.0, 24.0)).floor() as f32;
        let trail = (45.0 * (2.0 / beat_hz.max(0.5)) as f32 * (1.3 - 0.6 * sc.energy.clamp(0.0, 1.0))).clamp(20.0, 110.0);

        let uniform = CityUniform {
            view_proj: vp,
            cam: [eye[0], eye[1], eye[2], (h / 720.0).clamp(0.8, 2.4)],
            scan: [origin[0], origin[2], radius, band],
            reveal: [reveal, 28.0, t as f32, flick],
            ping,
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
                    ScanShape::Grid => 3.0,
                },
                match if hot > 0.4 && kick > 0.72 && sc.render != RenderStyle::Lidar {
                    RenderStyle::XRay
                } else {
                    sc.render
                } {
                    RenderStyle::Solid => 0.0,
                    RenderStyle::XRay => 1.0,
                    RenderStyle::Lidar => 2.0,
                    RenderStyle::Contour => 3.0,
                    RenderStyle::Spectrum => 4.0,
                },
                heading,
                hot * (0.35 + 0.65 * level.clamp(0.0, 1.0)) + hot * kick + 0.4 * drop,
            ],
            scan2: prev.map_or([0.0; 4], |f| [f.origin[0], f.origin[2], f.radius, band]),
            scan2b: [prev.map_or(0.0, |f| f.heading), prev.map_or(0.0, |f| f.fade), beat_hz as f32, trail],
            spec: [[0.0; 4]; SPEC_BANDS / 4],
            lyric: [0.0; 4],
            power: self.power_at(si, t),
            route: match self.route {
                Some((d, s0)) => [d[0], d[1], s0, smooth(((t - self.depart) / (self.bar_len * 4.0).max(2.0)) as f32)],
                None => [1.0, 0.0, 1e9, 0.0],
            },
            inv_view_proj: mat_inv(&vp),
            focus: {
                let fwd = norm(sub(look, eye));
                let fh = norm([fwd[0], 0.0, fwd[2]]);
                let d = (len(sub(look, eye)) * 0.6).min(2.0 * WORLD) * (1.0 - fwd[1].abs()).clamp(0.0, 1.0);
                [eye[0] + fh[0] * d, eye[2] + fh[2] * d, fade, 0.0]
            },
            lyric_move: [0.0, 0.0, 0.0, 1.0],
            lyric_pivot: [0.0; 4],
            fx_audio: [audio.snare, build, drop, mod_pulse],
            fx_music: [audio.vocal, audio.tension, 0.0, 0.0],
        };
        let bi = self.beat_times.partition_point(|&b| b <= t);
        let bpb = self.beats_per_bar.max(1) as usize;
        let bar_beat = if bi == 0 { (0, 0) } else { ((bi - 1) / bpb + 1, (bi - 1) % bpb + 1) };
        CityFrame {
            uniform,
            shot: shot.kind,
            shot_label: self.flight.as_ref().and_then(|fl| fl.move_kind(t)).filter(|_| shot.kind == ShotKind::Route).map_or(shot.kind.hud_label(), |m| m.hud_label()),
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
            callout_anchor: Some([origin[0], geo.height_at(origin[0], origin[2]).max(1.2), origin[2]]),
        }
    }

    /// カットの時刻 (テスト用)
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn cut_times(&self) -> Vec<f64> {
        self.shots.iter().map(|s| s.start).collect()
    }

    #[cfg(any(test, feature = "test-hooks"))]
    pub fn shot_kinds(&self) -> Vec<ShotKind> {
        self.shots.iter().map(|s| s.kind).collect()
    }
}
