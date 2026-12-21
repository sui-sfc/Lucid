//! シーン・リング・前景の種類と、曲の性格からの選び方。

use super::*;

/// Scene Layer のシーン。`AbstractVoid` は情景を描かず、既存の抽象背景だけにする。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneId {
    RainyCity,
    DeepOcean,
    NightSky,
    Forest,
    Mountain,
    Sunset,
    /// 線画の都市を光の前線が走査していく (SF のブリーフィング風)
    ScanCity,
    AbstractVoid,
}

impl SceneId {
    pub const ALL: [SceneId; N] = [
        SceneId::RainyCity,
        SceneId::DeepOcean,
        SceneId::NightSky,
        SceneId::Forest,
        SceneId::Mountain,
        SceneId::Sunset,
        SceneId::ScanCity,
        SceneId::AbstractVoid,
    ];

    pub fn key(self) -> &'static str {
        match self {
            SceneId::RainyCity => "rainy_city",
            SceneId::DeepOcean => "deep_ocean",
            SceneId::NightSky => "night_sky",
            SceneId::Forest => "forest",
            SceneId::Mountain => "mountain",
            SceneId::Sunset => "sunset",
            SceneId::ScanCity => "scan_city",
            SceneId::AbstractVoid => "abstract_void",
        }
    }

    pub fn label_ja(self) -> &'static str {
        match self {
            SceneId::RainyCity => "雨の都市",
            SceneId::DeepOcean => "深海",
            SceneId::NightSky => "星空",
            SceneId::Forest => "森林",
            SceneId::Mountain => "山岳",
            SceneId::Sunset => "夕景",
            SceneId::ScanCity => "スキャン都市",
            SceneId::AbstractVoid => "抽象空間",
        }
    }

    /// 未知の ID は None (呼び出し側で既定値にする。LLM の出力でクラッシュしない)。
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "rainy_city" | "rain" | "city" => Some(SceneId::RainyCity),
            "deep_ocean" | "ocean" | "sea" | "underwater" => Some(SceneId::DeepOcean),
            "night_sky" | "sky" | "stars" | "starry_sky" => Some(SceneId::NightSky),
            "forest" | "woods" | "trees" => Some(SceneId::Forest),
            "mountain" | "mountains" | "peaks" => Some(SceneId::Mountain),
            "sunset" | "dusk" | "evening" => Some(SceneId::Sunset),
            "scan_city" | "scan" | "surveillance" | "briefing" | "map" => Some(SceneId::ScanCity),
            "abstract_void" | "abstract" | "void" => Some(SceneId::AbstractVoid),
            _ => None,
        }
    }

    /// シェーダーに渡す番号。
    pub fn shader_id(self) -> f32 {
        self as u8 as f32
    }

    /// 曲ごとの自動選択・情景の一覧に出すか。スキャン都市は映像モード (SCAN CITY) で選ぶので出さない
    pub fn auto_selectable(self) -> bool {
        self != SceneId::ScanCity
    }

    pub(super) fn idx(self) -> usize {
        self as usize
    }
}

/// 背景の円形リングの型 (Abstract Layer)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RingStyle {
    /// 鏡像スペクトルリング (v0.3 までの形)
    #[default]
    Spectrum,
    /// 内=低音の太い弧 / 外=高音の細い目盛りが逆回転する二重リング
    Twin,
    /// 音の波形を閉じた輪で描き、残像が外へ広がる
    Wave,
    /// 同心円に並んだ光の粒
    Dots,
    /// 黒い円盤の縁から光条が伸びる日食
    Corona,
    /// 入れ子の多角形がコードで回る
    Geometric,
    /// 年輪: 直前 4 秒の音量を同心円に刻む (外ほど古い)
    TreeRings,
}

impl RingStyle {
    pub const ALL: [RingStyle; 7] =
        [RingStyle::Spectrum, RingStyle::Twin, RingStyle::Wave, RingStyle::Dots, RingStyle::Corona, RingStyle::Geometric, RingStyle::TreeRings];

    pub fn key(self) -> &'static str {
        match self {
            RingStyle::Spectrum => "spectrum",
            RingStyle::Twin => "twin",
            RingStyle::Wave => "wave",
            RingStyle::Dots => "dots",
            RingStyle::Corona => "corona",
            RingStyle::Geometric => "geometric",
            RingStyle::TreeRings => "tree_rings",
        }
    }

    pub fn label_ja(self) -> &'static str {
        match self {
            RingStyle::Spectrum => "スペクトル",
            RingStyle::Twin => "二重反転",
            RingStyle::Wave => "波形サークル",
            RingStyle::Dots => "粒子リング",
            RingStyle::Corona => "日食コロナ",
            RingStyle::Geometric => "幾何学",
            RingStyle::TreeRings => "年輪",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        RingStyle::ALL.into_iter().find(|r| r.key() == s.trim().to_ascii_lowercase())
    }

    pub fn shader_id(self) -> f32 {
        self as u8 as f32
    }
}

/// 最前面の表現 (ワイヤーの代わりに選べる)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForegroundStyle {
    /// 歌詞の 3D ワイヤーフレーム
    #[default]
    Wire,
    /// 主旋律の高さに沿って流れる光の帯
    Ribbon,
    /// 歌詞のモチーフを光の粒と細い線で結ぶ星座
    Constellation,
    /// 手前を漂うぼけた光の玉
    Bokeh,
    /// コードと拍で組み変わる光の万華鏡
    Kaleidoscope,
    /// 墨流し: 音で流れる模様に、強拍ごとに墨が落ちて押し広げる
    Ink,
    /// 波紋: 強拍ごとに水面へ輪が広がり、重なって干渉する
    Ripple,
    /// 光跡: コードで形が変わる軌道を、長時間露光のように光が描く
    Trails,
}

impl ForegroundStyle {
    pub const ALL: [ForegroundStyle; 8] = [
        ForegroundStyle::Wire,
        ForegroundStyle::Ribbon,
        ForegroundStyle::Constellation,
        ForegroundStyle::Bokeh,
        ForegroundStyle::Kaleidoscope,
        ForegroundStyle::Ink,
        ForegroundStyle::Ripple,
        ForegroundStyle::Trails,
    ];

    pub fn key(self) -> &'static str {
        match self {
            ForegroundStyle::Wire => "wire",
            ForegroundStyle::Ribbon => "ribbon",
            ForegroundStyle::Constellation => "constellation",
            ForegroundStyle::Bokeh => "bokeh",
            ForegroundStyle::Kaleidoscope => "kaleidoscope",
            ForegroundStyle::Ink => "ink",
            ForegroundStyle::Ripple => "ripple",
            ForegroundStyle::Trails => "trails",
        }
    }

    pub fn label_ja(self) -> &'static str {
        match self {
            ForegroundStyle::Wire => "ワイヤー",
            ForegroundStyle::Ribbon => "光の帯",
            ForegroundStyle::Constellation => "星座",
            ForegroundStyle::Bokeh => "前ボケ",
            ForegroundStyle::Kaleidoscope => "万華鏡",
            ForegroundStyle::Ink => "墨流し",
            ForegroundStyle::Ripple => "波紋",
            ForegroundStyle::Trails => "光跡",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        ForegroundStyle::ALL.into_iter().find(|r| r.key() == s.trim().to_ascii_lowercase())
    }

    /// 歌詞の線画 (ワイヤーの形) を使う表現か
    pub fn uses_wire_geometry(self) -> bool {
        matches!(self, ForegroundStyle::Wire | ForegroundStyle::Constellation)
    }
}

/// 曲の性格からリングの型を選ぶ (曲ごとの「ホーム」と、山場で切り替える型)。
pub fn ring_for_song(music: &MusicFeatures, home_scene: SceneId, seed: u32) -> (RingStyle, RingStyle) {
    let s = &music.summary;
    let tempo = if music.bpm > 0.0 { ((music.bpm - 70.0) / 100.0).clamp(0.0, 1.0) } else { 0.3 };
    let j = track_jitter(seed.rotate_left(7));
    let mut v = [
        0.3,                                                              // Spectrum
        0.25 + 0.35 * s.percussiveness + 0.2 * tempo,                     // Twin
        0.2 + 0.35 * s.vocal_presence + 0.2 * (1.0 - s.percussiveness),   // Wave
        0.2 + 0.3 * (1.0 - s.noisiness) + 0.1 * (1.0 - tempo),            // Dots
        0.15 + 0.35 * s.dynamic_range,                                    // Corona
        0.2 + 0.35 * s.harmonic_complexity + 0.15 * s.noisiness,          // Geometric
        0.15 + 0.25 * (1.0 - tempo) + 0.3 * s.dynamic_range,              // TreeRings
    ];
    // 情景との相性
    match home_scene {
        SceneId::NightSky => v[3] += 0.2,
        SceneId::DeepOcean => v[2] += 0.2,
        SceneId::Sunset | SceneId::Mountain => v[4] += 0.2,
        SceneId::RainyCity | SceneId::AbstractVoid => v[5] += 0.15,
        SceneId::ScanCity => {
            v[1] += 0.15;
            v[5] += 0.1;
        }
        SceneId::Forest => {
            v[3] += 0.1;
            v[6] += 0.2;
        }
    }
    for (x, y) in v.iter_mut().zip(j) {
        *x += y * 1.5;
    }
    let best = |v: &[f32; 7]| (0..v.len()).max_by(|&a, &b| v[a].total_cmp(&v[b])).unwrap_or(0);
    let home = best(&v);
    // 山場は「開く」型 (コロナ・二重反転・幾何学) からホームと違うもの
    let mut w = v;
    w[home] = f32::MIN;
    w[1] += 0.25;
    w[4] += 0.3;
    w[5] += 0.15;
    let peak = best(&w);
    (RingStyle::ALL[home], RingStyle::ALL[peak])
}

/// 曲ごとの前景の型 (設定が「自動」のとき)。歌詞の情景があれば線画、無ければ抽象的な光。
pub fn foreground_for_song(lyrics: Option<&LyricsAnalysis>, music: &MusicFeatures, seed: u32) -> ForegroundStyle {
    let lyric_lines = lyrics.map(|l| l.lines.len()).unwrap_or(0);
    let pick = seed.rotate_left(13) % 4;
    let s = &music.summary;
    if lyric_lines > 0 {
        if pick == 0 { ForegroundStyle::Constellation } else { ForegroundStyle::Wire }
    } else if s.vocal_presence > 0.45 {
        // 歌はあるが歌詞が無い: 旋律を追う表現
        if pick.is_multiple_of(2) { ForegroundStyle::Ribbon } else { ForegroundStyle::Trails }
    } else if s.percussiveness > 0.55 {
        // 打楽器が主役: 拍が形になる表現
        if pick.is_multiple_of(2) { ForegroundStyle::Ripple } else { ForegroundStyle::Kaleidoscope }
    } else {
        match pick {
            0 => ForegroundStyle::Ink,
            1 => ForegroundStyle::Trails,
            2 => ForegroundStyle::Kaleidoscope,
            _ => ForegroundStyle::Bokeh,
        }
    }
}

