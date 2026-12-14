//! 色の計算。配色は OKLCH 色空間で決める。
//!
//! OKLCH は「明るさ・鮮やかさ・色相」が人間の見え方に近い形で独立しているので、
//! 「色相だけ回す」「同じ明るさのまま鮮やかさを上げる」といった操作で色が濁りにくい。
//! 参考: Björn Ottosson, "A perceptual color space for image processing" (2020)
//! https://bottosson.github.io/posts/oklab/

/// OKLCH (L: 0..1, C: 0..~0.37, h: 度) をリニア sRGB に変換する。範囲外は切り詰める。
pub fn oklch(l: f32, c: f32, h_deg: f32) -> [f32; 3] {
    let h = h_deg.to_radians();
    let (a, b) = (c * h.cos(), c * h.sin());
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        (4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_).clamp(0.0, 1.0),
        (-1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_).clamp(0.0, 1.0),
        (-0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_).clamp(0.0, 1.0),
    ]
}

/// 色相 a から b へ、近い方向に t だけ寄せる (度)。
pub fn mix_hue(a: f32, b: f32, t: f32) -> f32 {
    let d = ((b - a + 540.0) % 360.0) - 180.0;
    (a + d * t).rem_euclid(360.0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn white_and_black() {
        let w = super::oklch(1.0, 0.0, 0.0);
        assert!(w.iter().all(|v| (v - 1.0).abs() < 1e-3));
        let k = super::oklch(0.0, 0.0, 0.0);
        assert!(k.iter().all(|v| v.abs() < 1e-6));
    }
    #[test]
    fn hue_mix_wraps() {
        assert!((super::mix_hue(350.0, 10.0, 0.5) - 0.0).abs() < 1e-3);
    }
}
