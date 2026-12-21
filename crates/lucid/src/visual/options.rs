//! 描画モード・テーマ・エフェクト量の選択肢。

/// 描画モード (V キーで切替)。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VisualMode {
    /// サイバー空間グリッド + 歌詞の 3D ワイヤーフレームが主役 (既定)
    CyberWire,
    /// フルパワーのサイバーパンク空間 (3D グリッド・EQ 都市・サイバーサン + 控えめワイヤー)
    CyberGrid,
    /// オーロラ流体 + スペクトルリング (HDR ブルーム対応)
    Aurora,
    /// 線画の街を光が走査する SF ブリーフィング風 (情景をスキャン都市に固定する)
    ScanCity,
}

impl VisualMode {
    pub fn next(self) -> Self {
        match self {
            VisualMode::CyberWire => VisualMode::CyberGrid,
            VisualMode::CyberGrid => VisualMode::Aurora,
            VisualMode::Aurora => VisualMode::ScanCity,
            VisualMode::ScanCity => VisualMode::CyberWire,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            VisualMode::CyberWire => "CYBER WIRE",
            VisualMode::CyberGrid => "CYBER GRID",
            VisualMode::Aurora => "AURORA",
            VisualMode::ScanCity => "SCAN CITY",
        }
    }

    pub fn shader_id(self) -> f32 {
        match self {
            VisualMode::CyberWire => 0.0,
            VisualMode::CyberGrid => 1.0,
            VisualMode::Aurora => 2.0,
            // 背景は街が覆うので CYBER WIRE と同じ抽象背景を使う
            VisualMode::ScanCity => 0.0,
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
            VisualMode::ScanCity => "scancity",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cyberwire" | "wire" => Some(VisualMode::CyberWire),
            "cybergrid" | "grid" | "cyber" => Some(VisualMode::CyberGrid),
            "aurora" => Some(VisualMode::Aurora),
            "scancity" | "scan_city" | "scan" => Some(VisualMode::ScanCity),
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
