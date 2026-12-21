//! SCAN CITY の歌詞を、壁や路面に並ぶ光の点にする (縦書き・刻み継ぎ)。

use super::text::TextLayer;

/// 歌詞の行を、壁の面に並ぶ光の点にする (左から現れるよう、横の位置 0..1 を持たせる)。
pub(super) fn lyric_points(text_layer: &mut TextLayer, text: &str, wall: &crate::city::LyricWall, geo: &crate::city::CityGeometry) -> Vec<crate::city::CityPoint> {
    let step = 3;
    let (dots, tw, th) = if wall.vertical {
        // 縦書き: 1 字ずつ点にして、上から下へ積む
        let px = 64.0f32;
        let adv = px * 1.08;
        let mut all = Vec::new();
        let mut n = 0usize;
        for ch in text.chars().filter(|c| !c.is_whitespace()) {
            let (d, cw, _) = text_layer.rasterize_dots(&ch.to_string(), px, step);
            let dx = (px - cw).max(0.0) * 0.5;
            let d = vertical_form(ch, &d, dx, px);
            // 字の上端が 0 付近から始まるよう、行の上の余白 (px * 0.25 ほど) を詰める
            all.extend(d.iter().map(|q| [q[0], q[1] - px * 0.12 + adv * n as f32]));
            n += 1;
        }
        (all, px, adv * n.max(1) as f32)
    } else {
        text_layer.rasterize_dots(text, 64.0, step)
    };
    // 壁に収まる大きさ (横幅いっぱいか高さいっぱいの小さいほう)
    let s = (wall.width / tw.max(1.0)).min(wall.height / th.max(1.0));
    let (ox, oy) = ((wall.width - tw * s) * 0.5, (wall.height - th * s) * 0.5);
    let mut seed = 0x9E37_79B9u32;
    dots.iter()
        .map(|d| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let rnd = (seed >> 8) as f32 / (1u32 << 24) as f32;
            let x = ox + d[0] * s;
            let y = oy + (th - d[1]) * s;
            let mut p = [
                wall.origin[0] + wall.right[0] * x + wall.up[0] * y,
                wall.origin[1] + wall.right[1] * x + wall.up[1] * y,
                wall.origin[2] + wall.right[2] * x + wall.up[2] * y,
            ];
            // 投影: 真下の屋上か地面に置く
            if wall.drape {
                p[1] = geo.roof_at(p[0], p[2]) + 0.12;
            }
            // v.x = 読む順の位置 (0..1。横書きは左から、縦書きは上から)。この順に字が現れる
            let read = if wall.vertical { d[1] / th.max(1.0) } else { d[0] / tw.max(1.0) };
            crate::city::CityPoint { p: [p[0], p[1], p[2], 5.0], v: [read.clamp(0.0, 1.0), s, rnd, crate::city::LAYER_BUILDING] }
        })
        .collect()
}

/// 縦書きの字形 (字の点を、横書きの位置 `dx` から縦書きの 1 マスに置き直す)。
/// 長音・波線・ダッシュ・三点リーダー・括弧類は 90 度回してマスの真ん中に、句読点は右上に、
/// 小書きのかな (ぁぃぅぇぉっゃゅょゎ など) は少し右上に寄せる (縦書きの組版の決まり)
pub(super) fn vertical_form(ch: char, dots: &[[f32; 2]], dx: f32, px: f32) -> Vec<[f32; 2]> {
    const ROTATE: &str = "ー－-‐―—–〜～~…‥＝=（）()［］[]｛｝{}「」『』【】〈〉《》〔〕＜＞<>→←";
    const CORNER: &str = "、。，．,.";
    const SMALL: &str = "ぁぃぅぇぉっゃゅょゎゕゖァィゥェォッャュョヮヵヶㇰㇱㇲㇳㇴㇵㇶㇷㇸㇹㇺㇻㇼㇽㇾㇿ";
    // 1 マス (横 px、縦は行の高さ 1.25px) の真ん中
    let (cx, cy) = (px * 0.5, px * 0.625);
    if ROTATE.contains(ch) && !dots.is_empty() {
        let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for q in dots {
            x0 = x0.min(q[0]);
            x1 = x1.max(q[0]);
            y0 = y0.min(q[1]);
            y1 = y1.max(q[1]);
        }
        let (gx, gy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        // 時計回りに 90 度 (横の線が縦に、「 が ﹁ に)
        return dots.iter().map(|q| [cx - (q[1] - gy), cy + (q[0] - gx)]).collect();
    }
    let (ox, oy) = if CORNER.contains(ch) {
        (px * 0.55, -px * 0.55)
    } else if SMALL.contains(ch) {
        (px * 0.1, -px * 0.1)
    } else {
        (0.0, 0.0)
    };
    dots.iter().map(|q| [q[0] + dx + ox, q[1] + oy]).collect()
}

/// 刻み継ぐ語が読む順に現れきるまでの秒
const RELAY_SWEEP: f32 = 0.35;

/// 平面 (面の上の点, 法線)
type Plane = ([f32; 3], [f32; 3]);

/// 刻み継ぐ歌詞: 語ごとに、そのカメラの前の仮の面に並べた字の点を、カメラから見て語の真ん中が当たる壁・屋上・路面の
/// 平面 (斜めすぎるか隠れるときは壁の手前のカメラに向けた平面) へ刻む。
/// 点は v = [現れる時刻, 点の間隔, 乱数, 消える時刻] (時刻は行の頭からの秒)
pub(super) fn relay_points(text_layer: &mut TextLayer, words: &[crate::visual::RelayWord], geo: &crate::city::CityGeometry) -> Vec<crate::city::CityPoint> {
    let mut out: Vec<crate::city::CityPoint> = Vec::new();
    // 直前に刻んだ語 (同じ字・同じ遠くの平面なら刻み直さず、前の刻みを長く残す)
    let mut last: Option<(String, Plane, std::ops::Range<usize>)> = None;
    for w in words {
        let plane = geo.relay_plane(&w.cam, &w.panel);
        if let Some((text, (o, n), range)) = &last {
            let far = crate::city::dist3(o, &w.cam.eye) > 25.0;
            let same = *text == w.text && n.iter().zip(plane.1.iter()).all(|(a, b)| (a - b).abs() < 1e-3) && crate::city::plane_gap(*o, *n, plane.0) < 0.5;
            if far && same {
                for p in &mut out[range.clone()] {
                    p.v[3] = w.t1;
                }
                continue;
            }
        }
        let start = out.len();
        // 1 語は 1 枚の平面に刻む (壁や段差にまたがって字が割れない)
        let pts: Vec<_> = lyric_points(text_layer, &w.text, &w.panel, geo)
            .into_iter()
            .filter_map(|b| crate::city::CityGeometry::project_on_plane(&w.cam, plane, [b.p[0], b.p[1], b.p[2]]).map(|(q, k)| (q, k, b)))
            .collect();
        // 縦書きは地面から浮かせる: 字の下端を、地面から 3 m か字の高さの 2 割の高いほうまで持ち上げる
        // (谷間の低空や奥の地面に字の下が埋もれない)。立った面の上でまっすぐ上へずらすので、面からは外れない
        let lift = if w.panel.vertical && plane.1[1].abs() < 0.5 && !pts.is_empty() {
            let ymin = pts.iter().map(|p| p.0[1]).fold(f32::MAX, f32::min);
            let ymax = pts.iter().map(|p| p.0[1]).fold(f32::MIN, f32::max);
            (3.0f32.max((ymax - ymin) * 0.2) - ymin).max(0.0)
        } else {
            0.0
        };
        for (mut q, k, b) in pts {
            q[1] += lift;
            if q[1] >= 0.05 {
                // 語の最初の刻みは読む順に流れるように現れる (横書きも縦書きも同じ出方)。刻み直しは重ねて入れ替える
                let t0 = if w.sweep { w.t0 + b.v[0] * RELAY_SWEEP } else { w.t0 };
                // 刻み直しは白く焼き付かせない (v.z に 2 を足して知らせる。光ると入れ替わりがちらつく)
                let rnd = if w.sweep { b.v[2] } else { b.v[2] + 2.0 };
                out.push(crate::city::CityPoint { p: [q[0], q[1], q[2], b.p[3]], v: [t0, b.v[1] * k, rnd, w.t1] });
            }
        }
        last = Some((w.text.clone(), plane, start..out.len()));
    }
    out
}
