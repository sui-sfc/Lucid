//! ワイヤーの「絵コンテ」: 部品 (球・輪・木・鳥…) の組み合わせで 1 場面の線画を表す。
//!
//! ローカル LLM に座標を直接書かせると小さいモデルでは形が崩れやすいので、
//! LLM には「どの部品を・どこに・どの大きさで・いくつ・どう動かすか」だけを選ばせ、
//! 実際の線はアプリ側 (`lucid` クレートの `wire_shapes::compose`) が組み立てる。

use serde::{Deserialize, Serialize};

/// 部品の種類。名前は LLM に渡す語彙そのもの (小文字の英単語)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Prim {
    Sphere,
    Ring,
    Spiral,
    Wave,
    Star,
    Heart,
    Cube,
    Pyramid,
    Cylinder,
    Rays,
    Grid,
    Flower,
    Drop,
    Moon,
    Rain,
    Sparkles,
    Mountain,
    Tree,
    Bird,
    Knot,
    Blade,
    Circuit,
    Gear,
    Prism,
}

/// 部品の動き。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    #[default]
    None,
    Rotate,
    Pulse,
    Fall,
    Rise,
    Drift,
    Sway,
    Orbit,
    Scatter,
    Bloom,
}

impl Prim {
    pub const ALL: [Prim; 24] = [
        Prim::Sphere,
        Prim::Ring,
        Prim::Spiral,
        Prim::Wave,
        Prim::Star,
        Prim::Heart,
        Prim::Cube,
        Prim::Pyramid,
        Prim::Cylinder,
        Prim::Rays,
        Prim::Grid,
        Prim::Flower,
        Prim::Drop,
        Prim::Moon,
        Prim::Rain,
        Prim::Sparkles,
        Prim::Mountain,
        Prim::Tree,
        Prim::Bird,
        Prim::Knot,
        Prim::Blade,
        Prim::Circuit,
        Prim::Gear,
        Prim::Prism,
    ];

    pub fn name(self) -> &'static str {
        NAMES_P[Self::ALL.iter().position(|p| *p == self).unwrap_or(0)]
    }

    /// 名前から部品を引く。LLM がよく使う言い換え (circle, ball, wave(s) …) も受け付ける。
    pub fn parse(s: &str) -> Option<Prim> {
        let s = s.trim().to_ascii_lowercase();
        let s = s.trim_end_matches('s');
        if let Some(i) = NAMES_P.iter().position(|n| n.trim_end_matches('s') == s) {
            return Some(Self::ALL[i]);
        }
        Some(match s {
            "ball" | "orb" | "planet" | "globe" | "bubble" => Prim::Sphere,
            "circle" | "halo" | "loop" => Prim::Ring,
            "swirl" | "vortex" | "galaxy" | "whirl" => Prim::Spiral,
            "sea" | "ocean" | "water" | "river" | "line" => Prim::Wave,
            "sun" | "burst" | "light" | "beam" | "laser" => Prim::Rays,
            "box" | "building" | "house" | "city" => Prim::Cube,
            "triangle" | "cone" => Prim::Pyramid,
            "tower" | "pillar" | "column" | "tube" => Prim::Cylinder,
            "floor" | "plane" | "net" | "road" => Prim::Grid,
            "petal" | "blossom" | "rose" => Prim::Flower,
            "tear" | "teardrop" | "raindrop" => Prim::Drop,
            "crescent" => Prim::Moon,
            "snow" | "particle" | "dust" | "glitter" | "firefly" => Prim::Sparkles,
            "hill" | "peak" => Prim::Mountain,
            "plant" | "branch" | "forest" => Prim::Tree,
            "wing" | "butterfly" | "feather" => Prim::Bird,
            "chain" | "rope" | "tangle" => Prim::Knot,
            "sword" | "katana" | "knife" | "bolt" | "lightning" | "slash" => Prim::Blade,
            "cyber" | "chip" | "hex" | "hexagon" | "matrix" | "data" | "node" => Prim::Circuit,
            "clock" | "cog" | "wheel" | "watch" | "time" => Prim::Gear,
            "crystal" | "diamond" | "glass" | "mirror" | "shard" | "gem" => Prim::Prism,
            _ => return None,
        })
    }
}

const NAMES_P: [&str; 24] = [
    "sphere", "ring", "spiral", "wave", "star", "heart", "cube", "pyramid", "cylinder", "rays", "grid", "flower", "drop", "moon", "rain",
    "sparkles", "mountain", "tree", "bird", "knot", "blade", "circuit", "gear", "prism",
];

impl Motion {
    pub const ALL: [Motion; 10] =
        [Motion::None, Motion::Rotate, Motion::Pulse, Motion::Fall, Motion::Rise, Motion::Drift, Motion::Sway, Motion::Orbit, Motion::Scatter, Motion::Bloom];

    pub fn name(self) -> &'static str {
        NAMES_M[Self::ALL.iter().position(|p| *p == self).unwrap_or(0)]
    }

    pub fn parse(s: &str) -> Option<Motion> {
        let s = s.trim().to_ascii_lowercase();
        if let Some(i) = NAMES_M.iter().position(|n| *n == s) {
            return Some(Self::ALL[i]);
        }
        Some(match s.as_str() {
            "spin" | "rotating" | "turn" => Motion::Rotate,
            "beat" | "throb" | "pulsing" => Motion::Pulse,
            "falling" | "drop" | "sink" => Motion::Fall,
            "rising" | "float" | "ascend" => Motion::Rise,
            "drifting" | "flow" | "wander" => Motion::Drift,
            "swing" | "swaying" | "wave" => Motion::Sway,
            "circle" | "orbiting" => Motion::Orbit,
            "explode" | "shatter" | "spread" => Motion::Scatter,
            "grow" | "open" | "blooming" => Motion::Bloom,
            "static" | "still" | "" => Motion::None,
            _ => return None,
        })
    }
}

const NAMES_M: [&str; 10] = ["none", "rotate", "pulse", "fall", "rise", "drift", "sway", "orbit", "scatter", "bloom"];

/// 絵コンテの部品 1 つ。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WirePrim {
    pub shape: Prim,
    /// 画面上の位置 (-1..1、y は上が正)
    pub x: f32,
    pub y: f32,
    /// 大きさ (0.1..1)
    pub size: f32,
    /// 同じ部品を散らす数 (1..12)
    pub count: u8,
    pub motion: Motion,
}

impl WirePrim {
    /// 値を範囲内に収める (LLM の出力はときどき範囲を外れる)。
    pub fn clamped(self) -> Self {
        let f = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        WirePrim { x: f(self.x, -1.0, 1.0, 0.0), y: f(self.y, -1.0, 1.0, 0.0), size: f(self.size, 0.1, 1.0, 0.5), count: self.count.clamp(1, 12), ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for p in Prim::ALL {
            assert_eq!(Prim::parse(p.name()), Some(p));
            assert_eq!(serde_json::to_string(&p).unwrap(), format!("\"{}\"", p.name()));
        }
        for m in Motion::ALL {
            assert_eq!(Motion::parse(m.name()), Some(m));
        }
        assert_eq!(Prim::parse("Waves"), Some(Prim::Wave));
        assert_eq!(Prim::parse("circle"), Some(Prim::Ring));
        assert_eq!(Prim::parse("dragon"), None);
    }
}
