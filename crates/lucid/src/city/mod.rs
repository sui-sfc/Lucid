//! スキャン都市。街の生成・演出・描画は共有ライブラリ `lucid-city`、HUD だけ本体側に置く。

mod hud;

pub use hud::{HudInput, hud};
pub use lucid_city::*;
