//! スキャン都市の飛行ルート (`Flight`): 一曲をカットなしの一本の飛行で撮る。
//!
//! 大通りに沿って街を進み、セクションの切れ目の交差点で曲がる。
//! 高さ・速さ・見る角度はセクションでなめらかに変わり、ビルの上を飛ぶときは手前から余裕を持って上昇する。

use super::geometry::CityGeometry;
use super::math::{add, box_blur, hash01, norm, scale, smooth, snap_periodic};
use super::{Street, WORLD};
use lucid_core::score::SectionKind;

/// 経路の点の間隔 (ワールド単位)
const FDS: f32 = 0.25;
/// 飛行ルートの終わりに、上昇しながら停電していく秒数
pub(crate) const FINALE_SECS: f64 = 6.0;
/// 時刻の表の間隔 (秒)
const FDT: f64 = 0.05;

/// 飛行ルート: 一曲を、カットなしの一本の飛行で撮る。
pub(crate) struct Flight {
    /// 経路 (FDS ごとの xz。曲がり角は丸めてある)
    path: Vec<[f32; 2]>,
    /// 経路の各点で必要な最低の高さ (ビルの手前から上がり始め、越えたらゆっくり下りる)
    floor: Vec<f32>,
    /// 時刻 (FDT ごと) → 経路の上の距離
    dist: Vec<f32>,
    /// 時刻 (FDT ごと) → [望む高さ, 見上げる角度 (+ で上), 画角, 横揺れの幅]
    pose: Vec<[f32; 4]>,
    /// 時刻 (FDT ごと) → 前後 1.5 秒で平滑化した進行方向 (毎フレームの 51 回サンプルを O(1) 補間にする)
    headings: Vec<[f32; 2]>,
    /// 最後に進む向き (夜明けの方角)
    pub(crate) end_dir: [f32; 2],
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

impl Flight {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build(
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
        let path: Vec<[f32; 2]> = xs.into_iter().zip(zs).map(|(x, z)| [x, z]).collect();
        let pose: Vec<[f32; 4]> = (0..n_t).map(|i| [alt[i], pitch[i], fov[i], sway[i]]).collect();
        let mut fl = Self { path, floor: Vec::new(), dist, pose, headings: Vec::new(), end_dir };
        // 進行方向 (前後 1.5 秒の平滑化) を前計算し、毎フレームのサンプリングを O(1) にする
        let mut headings = Vec::with_capacity(n_t);
        for i in 0..n_t {
            let t = i as f64 * FDT;
            let mut h = [0.0f32; 2];
            for k in -6..=10 {
                let (s, _) = fl.sample(t + k as f64 * 0.1);
                let tg = fl.tangent(s);
                h[0] += tg[0];
                h[1] += tg[1];
            }
            let l = (h[0] * h[0] + h[1] * h[1]).sqrt();
            headings.push(if l < 1e-3 {
                fl.tangent(fl.dist[i])
            } else {
                [h[0] / l, h[1] / l]
            });
        }
        fl.headings = headings;
        fl
    }

    /// 経路の各点で必要な最低の高さを決める (郊外で低くなるぶんは plan 側の倍率で)
    pub(crate) fn build_floor(&mut self, geo: &CityGeometry, suburb: &dyn Fn(f32, f32) -> f32) {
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

    pub(crate) fn pos(&self, s: f32) -> [f32; 2] {
        self.at_s(&self.path, s)
    }

    pub(crate) fn tangent(&self, s: f32) -> [f32; 2] {
        let (a, b) = (self.pos(s - 1.5), self.pos(s + 1.5));
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let l = (dx * dx + dz * dz).sqrt().max(1e-4);
        [dx / l, dz / l]
    }

    pub(crate) fn sample(&self, t: f64) -> (f32, [f32; 4]) {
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

    /// 進む向き (前計算テーブルから O(1) 線形補間 + 正規化)
    fn heading(&self, t: f64) -> [f32; 2] {
        let f = (t.max(0.0) / FDT).min((self.headings.len() - 1) as f64);
        let i = (f.floor() as usize).min(self.headings.len().saturating_sub(2));
        let k = (f - i as f64) as f32;
        let j = (i + 1).min(self.headings.len() - 1);
        let a = self.headings[i];
        let b = self.headings[j];
        let h = [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k];
        let l = (h[0] * h[0] + h[1] * h[1]).sqrt();
        if l < 1e-3 { a } else { [h[0] / l, h[1] / l] }
    }

    /// カメラ: 位置・注視点・上方向・画角
    pub(crate) fn camera(&self, t: f64, motion: f32) -> ([f32; 3], [f32; 3], [f32; 3], f32) {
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
