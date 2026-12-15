//! ワイヤーの「絵コンテ」: 既製部品 (球・輪・木・鳥・刃・歯車…) と、
//! ローカル LLM が自由に描くカスタム 3D 線画 (`Prim::Custom` + [`CustomGeom`]) の組み合わせで 1 場面を表す。
//!
//! 既製部品は LLM に「どれを・どこに・どの大きさで・いくつ・どう動かすか」を選ばせ、
//! 既製部品に無い具体的なモチーフ (傘・翼・砂時計・鍵・鳥居・魔法陣・ギター等) は、
//! 少ない 2D/3D 制御点 (`paths`) と立体化モディファイア (`mirror_x` / `lathe` / `radial` / `extrude`) ＋
//! スプライン曲線補間 (`smooth`) で破綻なく美しい 3D ワイヤーフレームを自由に生成できる。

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
    /// LLM が `paths` で自由に描くカスタム図形
    Custom,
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

/// カスタム自由図形の対称化・3D 立体化モード。
/// LLM が少ない制御点から破綻のない美しい 3D ワイヤーを作るためのモディファイア。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Symmetry {
    /// そのまま描く (わずかな奥行きカーブ付き)
    #[default]
    None,
    /// X 軸左右対称ミラー (翼・蝶・鳥居・王冠・仮面・ヘッドホン等に最適)
    MirrorX,
    /// Y 軸回転体 3D メッシュ (砂時計・杯・ランタン・東京タワー・ロケット等に最適)
    Lathe,
    /// Z 軸 6 回放射対称 (魔法陣・観覧車・花火・曼荼羅・結晶等に最適)
    Radial,
    /// 前後に奥行き厚みと繋ぎ辺を自動生成 (鍵・十字架・ギター・音符・傘・電車等に最適)
    Extrude,
}

impl Symmetry {
    pub const ALL: [Symmetry; 5] = [Symmetry::None, Symmetry::MirrorX, Symmetry::Lathe, Symmetry::Radial, Symmetry::Extrude];

    pub fn name(self) -> &'static str {
        NAMES_S[Self::ALL.iter().position(|s| *s == self).unwrap_or(0)]
    }

    pub fn parse(s: &str) -> Option<Symmetry> {
        let s = s.trim().to_ascii_lowercase().replace('-', "_");
        if let Some(i) = NAMES_S.iter().position(|n| *n == s) {
            return Some(Self::ALL[i]);
        }
        Some(match s.as_str() {
            "mirror" | "bilateral" | "flip_x" | "symmetric" | "sym" => Symmetry::MirrorX,
            "revolve" | "spin" | "vase" | "3d" | "rotational" => Symmetry::Lathe,
            "mandala" | "star" | "hex" | "circular" => Symmetry::Radial,
            "depth" | "thick" | "prism" | "3d_flat" => Symmetry::Extrude,
            "flat" | "plain" | "" => Symmetry::None,
            _ => return None,
        })
    }
}

const NAMES_S: [&str; 5] = ["none", "mirror_x", "lathe", "radial", "extrude"];

/// LLM が自由に記述するカスタム 3D ワイヤー図形の定義。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomGeom {
    /// 図形の名前 (例: "umbrella", "wings", "hourglass" — HUD 表示用)
    pub label: String,
    /// 対称化・3D 立体化モディファイア
    pub symmetry: Symmetry,
    /// true のとき制御点列を Catmull-Rom スプラインで滑らかな曲線へ補間する
    pub smooth: bool,
    /// 折れ線ストローク群: 各ストロークは `[x, y, z]` の点列 (-1..1 空間、2D 指定時は z=0)
    pub paths: Vec<Vec<[f32; 3]>>,
}

impl CustomGeom {
    /// 異常値・過大な点数・空ストロークを安全に除去し、描画可能な図形だけ残す。
    pub fn sanitized(mut self) -> Option<Self> {
        const MAX_PATHS: usize = 12;
        const MAX_PTS: usize = 32;
        self.label = self.label.trim().chars().take(24).collect();
        let mut clean_paths: Vec<Vec<[f32; 3]>> = Vec::new();
        for path in self.paths.into_iter().take(MAX_PATHS) {
            let pts: Vec<[f32; 3]> = path
                .into_iter()
                .filter(|p| p[0].is_finite() && p[1].is_finite() && p[2].is_finite())
                .map(|p| [p[0].clamp(-1.5, 1.5), p[1].clamp(-1.5, 1.5), p[2].clamp(-1.5, 1.5)])
                .take(MAX_PTS)
                .collect();
            if pts.len() >= 2 {
                clean_paths.push(pts);
            }
        }
        if clean_paths.is_empty() {
            return None;
        }
        self.paths = clean_paths;
        Some(self)
    }
}

impl Prim {
    pub const ALL: [Prim; 25] = [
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
        Prim::Custom,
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
            "free" | "freeform" | "path" | "drawing" | "polygon" | "polyline" => Prim::Custom,
            _ => return None,
        })
    }
}

const NAMES_P: [&str; 25] = [
    "sphere", "ring", "spiral", "wave", "star", "heart", "cube", "pyramid", "cylinder", "rays", "grid", "flower", "drop", "moon", "rain",
    "sparkles", "mountain", "tree", "bird", "knot", "blade", "circuit", "gear", "prism", "custom",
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

/// 絵コンテの部品 1 つ (既製部品 24 種または自由図形 `Prim::Custom`)。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// `shape == Prim::Custom` のときの自由線画データ
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<CustomGeom>,
}

impl WirePrim {
    /// 値を範囲内に収める (LLM の出力はときどき範囲を外れる)。
    pub fn clamped(self) -> Self {
        let f = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        let custom = self.custom.and_then(CustomGeom::sanitized);
        WirePrim {
            x: f(self.x, -1.0, 1.0, 0.0),
            y: f(self.y, -1.0, 1.0, 0.0),
            size: f(self.size, 0.1, 1.0, 0.5),
            count: self.count.clamp(1, 12),
            custom,
            ..self
        }
    }

    /// HUD や CLI 表示用の部品名 (`custom` にラベルがあればそれを返す)。
    pub fn display_name(&self) -> &str {
        if let Some(c) = &self.custom
            && !c.label.is_empty()
        {
            return &c.label;
        }
        self.shape.name()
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
        for s in Symmetry::ALL {
            assert_eq!(Symmetry::parse(s.name()), Some(s));
            assert_eq!(serde_json::to_string(&s).unwrap(), format!("\"{}\"", s.name()));
        }
        assert_eq!(Prim::parse("Waves"), Some(Prim::Wave));
        assert_eq!(Prim::parse("circle"), Some(Prim::Ring));
        assert_eq!(Prim::parse("freeform"), Some(Prim::Custom));
        assert_eq!(Prim::parse("dragon"), None);
    }

    #[test]
    fn custom_geom_sanitizes_and_displays_label() {
        let g = CustomGeom {
            label: "umbrella".into(),
            symmetry: Symmetry::Extrude,
            smooth: true,
            paths: vec![
                vec![[-2.0, 0.0, 0.0], [0.0, 1.0, 0.0], [2.0, 0.0, 0.0]],
                vec![[f32::NAN, 0.0, 0.0]], // 無効ストロークは落ちる
            ],
        };
        let wp = WirePrim { shape: Prim::Custom, x: 0.0, y: 0.1, size: 0.6, count: 1, motion: Motion::Sway, custom: Some(g) }.clamped();
        assert_eq!(wp.display_name(), "umbrella");
        let cg = wp.custom.unwrap();
        assert_eq!(cg.paths.len(), 1);
        assert_eq!(cg.paths[0][0][0], -1.5);
    }
}
