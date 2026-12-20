//! 歌詞とテレメトリ HUD + UI ラベル表示 (glyphon = cosmic-text + wgpu)。
//!
//! - 曲解析 (`LyricCue`) に基づいて、左右サイバーカットイン帯・中央スラムインパクト・
//!   人称別サイドテロップ・浮上フローティング・下部字幕を切り替えて描画する
//! - 拡張 LRC の単語タイミングがあれば、歌った部分からネオン発光する (カラオケ風)
//! - 情景 (シアン/アクセント)・動き (ネオンピンク)・感情 (サイバーゴールド) で強調語を色分け
//! - カットイン帯の GPU プレート (`lyric_cutin_rects`) とテキスト座標を共有して完全同期させる

use crate::render::UiRect;
use glyphon::cosmic_text::Align;
use glyphon::{
    Attrs, Buffer, Cache, Color, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache, TextArea, TextAtlas, TextBounds,
    TextRenderer, Viewport, Weight,
};
use lucid_core::VisualScore;
use lucid_core::lyrics::HighlightKind;
use lucid_core::score::{LyricMotion, LyricStyle, index_at};

/// 1 フレームぶんの表示内容。
#[derive(Default)]
pub struct TextFrame {
    pub lyric: Option<LyricView>,
    pub next_line: Option<String>,
    pub hud: Option<String>,
    /// 画面中央のメッセージ (読み込み中・エラー・ファイル待ち)
    pub center: Option<String>,
    /// Stage HUD の Y オフセット (0 のとき既定 22px)
    pub hud_top: f32,
    /// HUD の左端 (0 なら既定の 26px)。Stage のナビゲーションが出ている間は右へずらす
    pub hud_left: f32,
    pub beat_pulse: f32,
    pub beat_phase: f32,
    pub time: f32,
    pub main_col: [f32; 3],
    pub accent: [f32; 3],
    /// 映像の一部として置く小さな文字 (スキャン都市の HUD)
    pub labels: Vec<HudLabel>,
}

/// 画面の好きな位置に置く 1 行の文字 (等幅)。
#[derive(Clone, PartialEq, Debug)]
pub struct HudLabel {
    pub text: String,
    /// 左端 (右寄せなら右端) と上端 (px)
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub color: [u8; 4],
    pub right: bool,
}

#[derive(Clone, PartialEq)]
pub struct LyricView {
    pub text: String,
    /// 歌い終わった部分の末尾 (バイト位置)。単語タイミングが無ければ None
    pub sung: Option<usize>,
    /// 0..1 の不透明度 (行の出入りのフェード)
    pub alpha: f32,
    /// 登場時の浮き上がり (0..1)
    pub rise: f32,
    /// 強調する語 (情景・動き・感情) のバイト範囲と種類
    pub highlights: Vec<(usize, usize, HighlightKind)>,
    /// 曲解析で決定されたカットイン・配置スタイル
    pub style: LyricStyle,
    /// 曲解析・歌詞の動きで決定されたキネティックモーション
    pub motion: LyricMotion,
    /// 縦方向の配置帯 (0.0=上 .. 1.0=下)
    pub lane_y: f32,
    /// 演出の強さ (0..1)
    pub emphasis: f32,
    /// 行開始からの経過時間 (秒)
    pub age: f32,
    /// 下部表示の行を画面中央に置く (設定「歌詞の位置」)
    pub center: bool,
    /// 行内の進行度 (0..1)
    pub life: f32,
    /// 退場フェード度 (0=通常 .. 1=消滅)
    pub exit: f32,
    /// マイクログリッチ等のシード
    pub seed: u32,
}

/// 再生位置 t での歌詞の表示状態を作る。`kinetic == false` のときは従来の下部固定表示。
pub fn lyric_at(score: &VisualScore, t: f64, kinetic: bool) -> (Option<LyricView>, Option<String>) {
    let Some(l) = &score.lyrics else { return (None, None) };
    let Some(i) = index_at(&l.lines, t, |x| x.start) else {
        return (None, l.lines.first().filter(|f| f.start - t < 3.0).map(|f| f.text.clone()));
    };
    let line = &l.lines[i];
    let next = l.lines.get(i + 1).map(|n| n.text.clone());
    if t >= line.end {
        return (None, next.filter(|_| l.lines[i + 1].start - t < 3.0));
    }
    let age = (t - line.start).max(0.0) as f32;
    let dur = (line.end - line.start).max(0.25) as f32;
    let life = (age / dur).clamp(0.0, 1.0);
    let fade_in = (age / 0.16).clamp(0.0, 1.0);
    let fade_out = (((line.end - t) / 0.26) as f32).clamp(0.0, 1.0);

    let sung = (!line.words.is_empty()).then(|| {
        let mut bytes = 0;
        for (k, w) in line.words.iter().enumerate() {
            if t < w.t {
                break;
            }
            let wend = line.words.get(k + 1).map(|n| n.t).unwrap_or(line.end);
            let p = ((t - w.t) / (wend - w.t).max(1e-3)).clamp(0.0, 1.0);
            let chars: Vec<(usize, char)> = w.text.char_indices().collect();
            let n = (chars.len() as f64 * p).round() as usize;
            bytes += if n >= chars.len() { w.text.len() } else { chars[n].0 };
            if p < 1.0 {
                break;
            }
        }
        let mut b = bytes.min(line.text.len());
        while !line.text.is_char_boundary(b) {
            b -= 1;
        }
        b
    });
    let highlights = line
        .highlights
        .iter()
        .map(|h| (h.start, h.end, h.kind))
        .filter(|&(a, b, _)| a < b && b <= line.text.len())
        .collect();

    let (style, motion, lane_y, emphasis) = if kinetic {
        match score.lyric_cue_for(i) {
            Some(c) => (c.style, c.motion, c.lane_y, c.emphasis),
            None => (LyricStyle::Bottom, LyricMotion::Gentle, 0.72, line.intensity),
        }
    } else {
        (LyricStyle::Bottom, LyricMotion::Gentle, 0.70, line.intensity)
    };
    let seed = line
        .text
        .bytes()
        .fold(0x811c_9dc5u32 ^ (i as u32), |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));

    (
        Some(LyricView {
            text: line.text.clone(),
            sung,
            alpha: fade_in.min(fade_out),
            rise: 1.0 - fade_in,
            highlights,
            style,
            motion,
            lane_y,
            emphasis,
            age,
            life,
            exit: 1.0 - fade_out,
            seed,
            center: false,
        }),
        next,
    )
}

struct LyricPlacement {
    box_left: f32,
    box_width: f32,
    text_left: f32,
    text_top: f32,
    scale: f32,
    font_size: f32,
    align: Align,
    enter: f32,
    banner_x: f32,
    banner_y: f32,
    banner_w: f32,
    banner_h: f32,
}

fn ease_out_expo(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    if t >= 0.999 { 1.0 } else { 1.0 - 2.0f32.powf(-10.0 * t) }
}

fn ease_out_back(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0) - 1.0;
    let c1 = 1.4;
    let c3 = c1 + 1.0;
    1.0 + c3 * t * t * t + c1 * t * t
}

/// 太字で描いたときの幅の見積もり。はみ出しを防ぐため少し大きめに見積もる。
fn est_text_width(text: &str, font_size: f32) -> f32 {
    text.chars()
        .map(|c| if c == ' ' { font_size * 0.32 } else if c.is_ascii() { font_size * 0.62 } else { font_size * 1.04 })
        .sum()
}

/// 帯 (枠) の中に収めるための文字の大きさと行数。
/// まず 1 行に収まるまで小さくし (元の 62% まで)、それでも入らなければ折り返して行数を増やす。
fn fit_text(text: &str, font_size: f32, shape_w: f32) -> (f32, usize) {
    // 拍に合わせた拡大 (最大 3%) でもはみ出さないよう、幅に少し余裕を残す
    let room = shape_w * 0.93;
    let w = est_text_width(text, font_size);
    if w <= room {
        return (font_size, 1);
    }
    let size = font_size * (room / w).max(0.62);
    let lines = (est_text_width(text, size) / room).ceil().max(1.0) as usize;
    (size, lines)
}

fn compute_placement(l: &LyricView, wf: f32, hf: f32, beat_pulse: f32, beat_phase: f32, time: f32) -> LyricPlacement {
    let base_size = (hf * 0.052).clamp(22.0, 88.0);
    let full_size = match l.style {
        LyricStyle::CenterImpact => base_size * 1.14,
        LyricStyle::CutInLeft | LyricStyle::CutInRight => base_size * 1.02,
        LyricStyle::SideLeft | LyricStyle::SideRight => base_size * 0.90,
        _ => base_size,
    };
    let enter_dur = match l.style {
        LyricStyle::CutInLeft | LyricStyle::CutInRight => 0.28,
        LyricStyle::CenterImpact => 0.24,
        _ => 0.34,
    };
    let enter = ease_out_expo(l.age / enter_dur);
    let exit_e = l.exit * l.exit;

    // 帯の最大幅に収まる文字の大きさと行数
    let max_box = match l.style {
        LyricStyle::CutInLeft | LyricStyle::CutInRight => wf * 0.70,
        LyricStyle::SideLeft | LyricStyle::SideRight => wf * 0.62,
        LyricStyle::Bottom => wf * 0.90,
        _ => wf * 0.88,
    };
    let (font_size, n_lines) = fit_text(&l.text, full_size, (max_box - 36.0).max(120.0));

    // テキストボックスの幅と整列
    let (align, box_width, base_left, mut base_top) = match l.style {
        LyricStyle::CutInLeft => {
            let bw = (wf * 0.70).min((est_text_width(&l.text, font_size) + 72.0).max(wf * 0.34));
            let top = hf * l.lane_y.clamp(0.18, 0.76);
            (Align::Left, bw, wf * 0.055, top)
        }
        LyricStyle::CutInRight => {
            let bw = (wf * 0.70).min((est_text_width(&l.text, font_size) + 72.0).max(wf * 0.34));
            let top = hf * l.lane_y.clamp(0.18, 0.76);
            (Align::Right, bw, wf * 0.945 - bw, top)
        }
        LyricStyle::CenterImpact => {
            let bw = wf * 0.88;
            (Align::Center, bw, wf * 0.06, hf * l.lane_y.clamp(0.38, 0.56))
        }
        LyricStyle::SideLeft => {
            let bw = wf * 0.62;
            (Align::Left, bw, wf * 0.075, hf * l.lane_y.clamp(0.60, 0.76))
        }
        LyricStyle::SideRight => {
            let bw = wf * 0.62;
            (Align::Right, bw, wf * 0.925 - bw, hf * l.lane_y.clamp(0.60, 0.76))
        }
        LyricStyle::FloatRise => {
            let bw = wf * 0.88;
            (Align::Center, bw, wf * 0.06, hf * l.lane_y.clamp(0.56, 0.68))
        }
        LyricStyle::Bottom => {
            let bw = wf * 0.90;
            (Align::Center, bw, wf * 0.05, hf * if l.center { 0.45 } else { 0.69 })
        }
    };

    // スタイル固有の進入・退場オフセット
    let mut dx = 0.0f32;
    let mut dy = 0.0f32;
    let mut scale = 1.0 + 0.032 * beat_pulse;

    match l.style {
        LyricStyle::CutInLeft => {
            dx -= (1.0 - enter) * wf * 0.36;
            dx += exit_e * wf * 0.10;
        }
        LyricStyle::CutInRight => {
            dx += (1.0 - enter) * wf * 0.36;
            dx -= exit_e * wf * 0.10;
        }
        LyricStyle::CenterImpact => {
            let slam = 1.0 + 0.32 * (1.0 - enter);
            scale *= slam;
            dy -= exit_e * 18.0;
        }
        LyricStyle::SideLeft => {
            dx -= (1.0 - enter) * 44.0;
            dx -= exit_e * 18.0;
        }
        LyricStyle::SideRight => {
            dx += (1.0 - enter) * 44.0;
            dx += exit_e * 18.0;
        }
        LyricStyle::FloatRise => {
            dy += (1.0 - enter) * 28.0 - l.life * 22.0;
        }
        LyricStyle::Bottom => {
            dy += 16.0 * l.rise;
        }
    }

    // キネティックモーション (動きの語・感情・リズム連動)
    match l.motion {
        LyricMotion::Slash => {
            let dir = if l.style == LyricStyle::CutInRight { -1.0 } else { 1.0 };
            dx += dir * (l.life * 14.0 - 7.0);
        }
        LyricMotion::Bounce => {
            dy -= 7.5 * (beat_phase * std::f32::consts::PI).sin().abs();
            dx += 5.5 * (beat_phase * std::f32::consts::TAU).sin();
        }
        LyricMotion::GlitchSnap => {
            // 登場直後の 0.24 秒間だけ鋭く震えてビタ止めする (歌唱中の可読性を損なわない)
            if l.age < 0.24 {
                let env = 1.0 - l.age / 0.24;
                let step = (time * 48.0) as u32 ^ l.seed;
                let h = ((step.wrapping_mul(0x27d4_eb2d)) >> 16) as f32 / 65535.0;
                dx += (h - 0.5) * 22.0 * env;
            }
        }
        LyricMotion::Bloom => {
            let b = ease_out_back((l.age / 0.38).clamp(0.0, 1.0));
            scale *= 0.88 + 0.12 * b;
        }
        LyricMotion::DriftDown => {
            dy += l.life * 16.0 - 6.0;
        }
        LyricMotion::Gentle => {}
    }

    // 複数行になったら帯を高くし、画面の下からはみ出さないよう持ち上げる
    let banner_h = font_size * (1.28 * n_lines as f32 + 0.28);
    base_top = base_top.min(hf * 0.94 - banner_h);
    base_top += dy;
    let banner_y = base_top - font_size * 0.16;

    // テキストボックスの実座標 (Buffer 幅は box_width - 36.0 なので左右・中央を正確に内接させる)
    let box_left = base_left + dx;
    let shape_w = (box_width - 36.0).max(120.0);
    let pad_x = match l.style {
        LyricStyle::CutInLeft => 24.0,
        LyricStyle::CutInRight => 12.0,
        LyricStyle::SideLeft => 18.0,
        LyricStyle::SideRight => 18.0,
        _ => 18.0,
    };
    let text_left = box_left + pad_x + shape_w * (1.0 - scale) * 0.5;
    let text_top = base_top - font_size * 1.3 * (scale - 1.0) * 0.5;

    let (banner_x, banner_w) = match l.style {
        LyricStyle::CenterImpact => {
            let bw = wf * (0.42 + 0.52 * enter);
            ((wf - bw) * 0.5, bw)
        }
        _ => (box_left, box_width),
    };

    LyricPlacement {
        box_left,
        box_width,
        text_left,
        text_top,
        scale,
        font_size,
        align,
        enter,
        banner_x,
        banner_y,
        banner_w,
        banner_h,
    }
}

/// 歌詞のカットイン帯・インパクトフラッシュ・サイドアクセントバーを `UiRect` として生成する。
/// テキスト描画と全く同じ配置計算を共有するため、1 ピクセルのズレもなく同期して動く。
#[allow(clippy::too_many_arguments)]
pub fn lyric_cutin_rects(
    l: &LyricView,
    wf: f32,
    hf: f32,
    main_col: [f32; 3],
    accent_col: [f32; 3],
    beat_pulse: f32,
    beat_phase: f32,
    time: f32,
) -> Vec<UiRect> {
    let mut out = Vec::new();
    if l.alpha <= 0.02 {
        return out;
    }
    let p = compute_placement(l, wf, hf, beat_pulse, beat_phase, time);
    let clip = [0.0, 0.0, wf, hf];
    let to_srgb = |rgb: [f32; 3]| rgb.map(|v| v.clamp(0.0, 1.0).powf(1.0 / 2.2));
    let m = to_srgb(main_col);
    let ac = to_srgb(accent_col);
    let a = l.alpha;

    match l.style {
        LyricStyle::CutInLeft | LyricStyle::CutInRight => {
            let is_left = l.style == LyricStyle::CutInLeft;
            let bar_col = if is_left { ac } else { m };
            let edge_col = if is_left { m } else { ac };
            // 1) 斜め面取りの半透明ダークグラス・カットイン帯
            out.push(UiRect {
                rect: [p.banner_x, p.banner_y, p.banner_w, p.banner_h],
                clip,
                fill: [0.025, 0.04, 0.09, 0.72 * a],
                border: [edge_col[0], edge_col[1], edge_col[2], 0.85 * a],
                params: [12.0, 1.4, 0.65, 10.0],
            });
            // 2) 進入側の極太ネオンスラッシュ縦バー
            let sx = if is_left { p.banner_x + 2.0 } else { p.banner_x + p.banner_w - 9.0 };
            out.push(UiRect {
                rect: [sx, p.banner_y + 4.0, 7.0, p.banner_h - 8.0],
                clip,
                fill: [bar_col[0], bar_col[1], bar_col[2], 0.96 * a],
                border: [1.0, 1.0, 1.0, 0.55 * a],
                params: [2.0, 0.8, 0.0, 10.0],
            });
            // 3) 進入直後だけ尾を引く高速レーザー線
            let trail = (1.0 - (l.age / 0.55).clamp(0.0, 1.0)) * a;
            if trail > 0.02 {
                let lw = wf * 0.24 * trail;
                let lx = if is_left { (p.banner_x - lw).max(0.0) } else { p.banner_x + p.banner_w };
                out.push(UiRect {
                    rect: [lx, p.banner_y + p.banner_h * 0.5 - 1.5, lw, 3.0],
                    clip,
                    fill: [bar_col[0], bar_col[1], bar_col[2], 0.85 * trail],
                    border: [bar_col[0], bar_col[1], bar_col[2], 0.9 * trail],
                    params: [0.0, 0.0, 0.0, 8.0],
                });
            }
        }
        LyricStyle::CenterImpact => {
            // ワイド展開するインパクト帯 + 上下ネオンレーザー
            let flash = (1.0 - (l.age / 0.42).clamp(0.0, 1.0)) * a;
            out.push(UiRect {
                rect: [p.banner_x, p.banner_y - 4.0, p.banner_w, p.banner_h + 8.0],
                clip,
                fill: [0.02 + ac[0] * 0.14 * flash, 0.03 + m[1] * 0.12 * flash, 0.08 + m[2] * 0.16 * flash, (0.62 + 0.18 * flash) * a],
                border: [ac[0], ac[1], ac[2], (0.78 + 0.20 * flash) * a],
                params: [14.0, 1.6, 0.75, 14.0],
            });
            // 上下の極細シネマティックライン
            let lw = wf * (0.65 + 0.28 * p.enter);
            let lx = (wf - lw) * 0.5;
            out.push(UiRect {
                rect: [lx, p.banner_y - 9.0, lw, 2.0],
                clip,
                fill: [m[0], m[1], m[2], 0.80 * a],
                border: [m[0], m[1], m[2], 0.85 * a],
                params: [0.0, 0.0, 0.0, 6.0],
            });
            out.push(UiRect {
                rect: [lx, p.banner_y + p.banner_h + 10.0, lw, 2.0],
                clip,
                fill: [ac[0], ac[1], ac[2], 0.80 * a],
                border: [ac[0], ac[1], ac[2], 0.85 * a],
                params: [0.0, 0.0, 0.0, 6.0],
            });
        }
        LyricStyle::SideLeft | LyricStyle::SideRight => {
            let is_left = l.style == LyricStyle::SideLeft;
            let bar_col = if is_left { m } else { ac };
            let bx = if is_left { p.box_left } else { p.box_left + p.box_width - 4.0 };
            // 控えめなエディトリアル縦アクセントライン + 極薄バック
            out.push(UiRect {
                rect: [bx, p.banner_y + 4.0, 4.0, p.banner_h - 8.0],
                clip,
                fill: [bar_col[0], bar_col[1], bar_col[2], 0.90 * a],
                border: [bar_col[0], bar_col[1], bar_col[2], 0.9 * a],
                params: [0.0, 0.0, 0.0, 7.0],
            });
        }
        LyricStyle::Bottom | LyricStyle::FloatRise => {}
    }
    out
}

type LayoutKey = (
    Option<(String, Option<usize>, LyricStyle)>,
    Option<String>,
    Option<String>,
    Option<String>,
    u32,
    u32,
    [u8; 3],
    [u8; 3],
);

pub struct TextLayer {
    font_system: FontSystem,
    swash: SwashCache,
    viewport: Viewport,
    atlas: TextAtlas,
    renderer: TextRenderer,
    family: String,
    lyric: Buffer,
    glow: Buffer,
    shadow: Buffer,
    next: Buffer,
    hud: Buffer,
    center: Buffer,
    key: LayoutKey,
    /// HUD ラベルの文字 (前のフレームと同じ文字なら組み直さない)
    labels: Vec<(String, f32, Buffer, f32)>,
}

const FONT_CANDIDATES: [&str; 6] = ["BIZ UDPGothic", "Yu Gothic UI", "Yu Gothic", "Meiryo", "Noto Sans CJK JP", "Noto Sans JP"];

/// 操作画面 (egui) 用の日本語フォント候補。UI 向けの字形を優先する
const UI_FONT_CANDIDATES: [&str; 7] =
    ["Yu Gothic UI", "BIZ UDPGothic", "Meiryo UI", "Meiryo", "Noto Sans CJK JP", "Noto Sans JP", "Yu Gothic"];

/// フォントファイルの中身と、.ttc の中での番号。
pub struct FontBytes {
    pub data: Vec<u8>,
    pub index: u32,
}

impl TextLayer {
    /// 1 行の文字を太字で組み、字の形を `step` px 間隔の点に分ける (スキャン都市の壁の歌詞)。
    /// 戻り値: 点 (左上が原点の px), 文字全体の幅, 高さ
    pub fn rasterize_dots(&mut self, text: &str, px: f32, step: usize) -> (Vec<[f32; 2]>, f32, f32) {
        let fs = &mut self.font_system;
        let mut buf = Buffer::new(fs, Metrics::new(px, px * 1.25));
        buf.set_size(None, None);
        buf.set_text(text, &attrs(&self.family).weight(Weight::BOLD), Shaping::Advanced, None);
        buf.shape_until_scroll(fs, false);
        let mut dots = Vec::new();
        let (mut w, mut h) = (1.0f32, px * 1.25);
        let step = step.max(1);
        for run in buf.layout_runs() {
            w = w.max(run.line_w);
            h = h.max(run.line_top + run.line_height);
            for g in run.glyphs.iter() {
                let pg = g.physical((0.0, run.line_y), 1.0);
                let Some(img) = self.swash.get_image_uncached(fs, pg.cache_key) else { continue };
                let (iw, ih) = (img.placement.width as usize, img.placement.height as usize);
                let bpp = if img.data.len() >= iw * ih * 4 { 4 } else { 1 };
                // 字ごとに格子の位相をそろえる (どの字も同じ細かさに)
                let (gx, gy) = (pg.x + img.placement.left, pg.y - img.placement.top);
                for y in 0..ih {
                    if (gy + y as i32).rem_euclid(step as i32) != 0 {
                        continue;
                    }
                    for x in 0..iw {
                        if (gx + x as i32).rem_euclid(step as i32) != 0 {
                            continue;
                        }
                        let a = img.data[(y * iw + x) * bpp + bpp - 1];
                        if a > 110 {
                            dots.push([(gx + x as i32) as f32, (gy + y as i32) as f32]);
                        }
                    }
                }
            }
        }
        (dots, w, h)
    }

    /// egui に渡す日本語 UI フォントを、システムに入っているものから探す (標準と太字)。
    pub fn ui_fonts(&self) -> (Option<FontBytes>, Option<FontBytes>) {
        use glyphon::fontdb::{Family as DbFamily, Query, Weight as DbWeight};
        let db = self.font_system.db();
        let find = |weight: u16| {
            UI_FONT_CANDIDATES.iter().find_map(|name| {
                let id = db.query(&Query { families: &[DbFamily::Name(name)], weight: DbWeight(weight), ..Default::default() })?;
                db.with_face_data(id, |data, index| FontBytes { data: data.to_vec(), index })
            })
        };
        (find(400), find(700))
    }

    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let mut font_system = FontSystem::new();
        let family = FONT_CANDIDATES
            .iter()
            .find(|name| font_system.db().faces().any(|f| f.families.iter().any(|(n, _)| n == *name)))
            .map(|s| s.to_string())
            .unwrap_or_default();
        let cache = Cache::new(device);
        let viewport = Viewport::new(device, &cache);
        let mut atlas = TextAtlas::new(device, queue, &cache, format);
        let renderer = TextRenderer::new(&mut atlas, device, wgpu::MultisampleState::default(), None);
        let mut mk = || Buffer::new(&mut font_system, Metrics::new(16.0, 20.0));
        let (lyric, glow, shadow, next, hud, center) = (mk(), mk(), mk(), mk(), mk(), mk());
        Self {
            font_system,
            swash: SwashCache::new(),
            viewport,
            atlas,
            renderer,
            family,
            lyric,
            glow,
            shadow,
            next,
            hud,
            center,
            key: Default::default(),
            labels: Vec::new(),
        }
    }

    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, w: u32, h: u32, f: &TextFrame) {
        let (wf, hf) = (w as f32, h as f32);
        let base_lyric_size = (hf * 0.052).clamp(22.0, 88.0);
        let small = (hf * 0.017).clamp(11.5, 20.0);
        let placement = f
            .lyric
            .as_ref()
            .map(|l| compute_placement(l, wf, hf, f.beat_pulse, f.beat_phase, f.time));

        let key = (
            f.lyric.as_ref().map(|l| (l.text.clone(), l.sung, l.style)),
            f.next_line.clone(),
            f.hud.clone(),
            f.center.clone(),
            w,
            h,
            f.main_col.map(|v| (v * 16.0) as u8),
            f.accent.map(|v| (v * 16.0) as u8),
        );
        if key != self.key {
            let base = attrs(&self.family);
            let bold = base.clone().weight(Weight::BOLD);
            let fs = &mut self.font_system;

            if let (Some(l), Some(p)) = (&f.lyric, &placement) {
                let m = Metrics::new(p.font_size, p.font_size * 1.28);
                let shape_w = (p.box_width - 36.0).max(120.0);
                for b in [&mut self.lyric, &mut self.glow, &mut self.shadow] {
                    b.set_metrics_and_size(m, Some(shape_w), None);
                }
                let to_u8 = |rgb: [f32; 3]| rgb.map(|v| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).clamp(0.0, 255.0) as u8);
                let main_u = to_u8(f.main_col);
                let acc_u = to_u8(f.accent);
                let blend_u8 = |a: [u8; 3], b: [u8; 3]| -> [u8; 3] {
                    [
                        ((a[0] as u16 * 55 + b[0] as u16 * 45) / 100) as u8,
                        ((a[1] as u16 * 55 + b[1] as u16 * 45) / 100) as u8,
                        ((a[2] as u16 * 55 + b[2] as u16 * 45) / 100) as u8,
                    ]
                };
                let motif_rgb = blend_u8([75, 240, 255], main_u);
                let action_rgb = blend_u8([255, 85, 205], acc_u);
                let emo_rgb = [255u8, 218u8, 92u8];

                let sung_end = l.sung.unwrap_or(l.text.len());
                let mut cuts = vec![0, sung_end, l.text.len()];
                for &(a, b, _) in &l.highlights {
                    cuts.push(a);
                    cuts.push(b);
                }
                cuts.sort_unstable();
                cuts.dedup();
                let spans: Vec<(&str, Attrs)> = cuts
                    .windows(2)
                    .filter(|c| c[0] < c[1] && l.text.is_char_boundary(c[0]) && l.text.is_char_boundary(c[1]))
                    .map(|c| {
                        let sung = c[0] < sung_end;
                        let a = if sung { 255 } else { 150 };
                        let hl = l.highlights.iter().find(|&&(x, y, _)| c[0] >= x && c[1] <= y).map(|x| x.2);
                        let col = match hl {
                            Some(HighlightKind::Motif) => Color::rgba(motif_rgb[0], motif_rgb[1], motif_rgb[2], a),
                            Some(HighlightKind::Action) => Color::rgba(action_rgb[0], action_rgb[1], action_rgb[2], a),
                            Some(HighlightKind::Emotion) => Color::rgba(emo_rgb[0], emo_rgb[1], emo_rgb[2], a),
                            None => Color::rgba(246, 250, 255, a),
                        };
                        (&l.text[c[0]..c[1]], bold.clone().color(col))
                    })
                    .collect();
                self.lyric.set_rich_text(spans, &bold, Shaping::Advanced, Some(p.align));
                self.glow.set_text(
                    &l.text,
                    &bold.clone().color(Color::rgba(acc_u[0].max(90), acc_u[1].max(90), acc_u[2].max(130), 120)),
                    Shaping::Advanced,
                    Some(p.align),
                );
                self.shadow
                    .set_text(&l.text, &bold.clone().color(Color::rgba(0, 0, 8, 215)), Shaping::Advanced, Some(p.align));
                self.lyric.shape_until_scroll(fs, false);
                self.glow.shape_until_scroll(fs, false);
                self.shadow.shape_until_scroll(fs, false);
            }
            let simple = |b: &mut Buffer, fs: &mut FontSystem, text: &str, size: f32, width: f32, align: Option<Align>, attrs: &Attrs| {
                b.set_metrics_and_size(Metrics::new(size, size * 1.35), Some(width), None);
                b.set_text(text, attrs, Shaping::Advanced, align);
                b.shape_until_scroll(fs, false);
            };
            if let Some(n) = &f.next_line {
                simple(&mut self.next, fs, n, base_lyric_size * 0.48, wf * 0.88, Some(Align::Center), &base);
            }
            if let Some(hud) = &f.hud {
                simple(&mut self.hud, fs, hud, small, wf * 0.72, None, &base);
            }
            if let Some(c) = &f.center {
                simple(&mut self.center, fs, c, (hf * 0.028).clamp(16.0, 34.0), wf * 0.8, Some(Align::Center), &base);
            }
            self.key = key;
        }

        let mut areas: Vec<TextArea> = Vec::with_capacity(16);
        let full = TextBounds { left: 0, top: 0, right: w as i32, bottom: h as i32 };
        if let (Some(l), Some(p)) = (&f.lyric, &placement) {
            let a = (l.alpha * 255.0) as u8;
            let glow_a = if l.motion == LyricMotion::Bloom || l.style == LyricStyle::CenterImpact {
                (a as u16 * 3 / 4).min(255) as u8
            } else {
                a / 2
            };
            // 1) 濃黒影 2) ネオン背光 3) 本体テキスト
            areas.push(TextArea { buffer: &self.shadow, left: p.text_left + 2.5, top: p.text_top + 3.5, scale: p.scale, bounds: full, default_color: Color::rgba(0, 0, 8, a), custom_glyphs: &[] });
            areas.push(TextArea { buffer: &self.glow, left: p.text_left - 1.5, top: p.text_top - 1.0, scale: p.scale, bounds: full, default_color: Color::rgba(120, 220, 255, glow_a), custom_glyphs: &[] });
            areas.push(TextArea { buffer: &self.lyric, left: p.text_left, top: p.text_top, scale: p.scale, bounds: full, default_color: Color::rgba(255, 255, 255, a), custom_glyphs: &[] });
        }
        if f.next_line.is_some() {
            // 上寄りカットインや中央インパクト中は画面下部定位置に先読みを置いて干渉しないようにする
            let top = match (&f.lyric, &placement) {
                (Some(l), Some(_)) if l.style == LyricStyle::CenterImpact || l.lane_y < 0.50 => hf * 0.84,
                (Some(_), Some(p)) => (p.text_top + p.font_size * 1.28 * (lines(&self.lyric).max(1) as f32) + p.font_size * 0.28).min(hf * 0.86),
                _ => hf * 0.80,
            };
            let c = f.main_col.map(|v| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8);
            // 字はテーマ色を白へ半分寄せて明るく (縁取りとの差で読ませる)
            let lift = |v: u8, lo: u8| ((v.max(lo) as u16 + 255) / 2) as u8;
            let ink = Color::rgba(lift(c[0], 140), lift(c[1], 190), lift(c[2], 210), 235);
            // 縁取り: 同じ字を濃い色で 8 方向にずらして先に敷き、明るい背景の上でも字の形が読めるようにする
            let r = (base_lyric_size * 0.48 * 0.12).clamp(1.5, 4.0);
            let d = r * std::f32::consts::FRAC_1_SQRT_2;
            let edge = Color::rgba(0, 2, 10, 235);
            for (dx, dy) in [(-r, 0.0), (r, 0.0), (0.0, -r), (0.0, r), (-d, -d), (d, -d), (-d, d), (d, d)] {
                areas.push(TextArea { buffer: &self.next, left: wf * 0.06 + dx, top: top + dy, scale: 1.0, bounds: full, default_color: edge, custom_glyphs: &[] });
            }
            areas.push(TextArea { buffer: &self.next, left: wf * 0.06, top, scale: 1.0, bounds: full, default_color: ink, custom_glyphs: &[] });
        }
        if f.hud.is_some() {
            let top = if f.hud_top > 0.0 { f.hud_top } else { 22.0 };
            areas.push(TextArea { buffer: &self.hud, left: if f.hud_left > 0.0 { f.hud_left } else { 26.0 }, top, scale: 1.0, bounds: full, default_color: Color::rgba(205, 245, 255, 220), custom_glyphs: &[] });
        }
        if f.center.is_some() {
            let top = hf * 0.48 - lines(&self.center) as f32 * (hf * 0.028).clamp(16.0, 34.0) * 0.7;
            areas.push(TextArea { buffer: &self.center, left: wf * 0.1, top, scale: 1.0, bounds: full, default_color: Color::rgba(220, 248, 255, 235), custom_glyphs: &[] });
        }
        // HUD ラベル (等幅)。文字か大きさが変わったものだけ組み直す
        while self.labels.len() < f.labels.len() {
            self.labels.push((String::new(), 0.0, Buffer::new(&mut self.font_system, Metrics::new(12.0, 15.0)), 0.0));
        }
        for (l, slot) in f.labels.iter().zip(self.labels.iter_mut()) {
            if slot.0 != l.text || (slot.1 - l.size).abs() > 0.01 {
                slot.2.set_metrics_and_size(Metrics::new(l.size, l.size * 1.25), None, None);
                slot.2.set_text(&l.text, &Attrs::new().family(Family::Monospace), Shaping::Advanced, None);
                slot.2.shape_until_scroll(&mut self.font_system, false);
                slot.3 = slot.2.layout_runs().map(|r| r.line_w).fold(0.0, f32::max);
                slot.0 = l.text.clone();
                slot.1 = l.size;
            }
        }
        for (l, slot) in f.labels.iter().zip(self.labels.iter()) {
            let left = if l.right { l.x - slot.3 } else { l.x };
            let [r, g, b, a] = l.color;
            areas.push(TextArea { buffer: &slot.2, left, top: l.y, scale: 1.0, bounds: full, default_color: Color::rgba(r, g, b, a), custom_glyphs: &[] });
        }
        self.viewport.update(queue, Resolution { width: w, height: h });
        if let Err(e) = self.renderer.prepare(device, queue, &mut self.font_system, &mut self.atlas, &self.viewport, areas, &mut self.swash) {
            eprintln!("文字の準備に失敗: {e}");
        }
    }

    pub fn render(&self, pass: &mut wgpu::RenderPass) {
        let _ = self.renderer.render(&self.atlas, &self.viewport, pass);
    }

    pub fn trim(&mut self) {
        self.atlas.trim();
    }
}

fn attrs(family: &str) -> Attrs<'_> {
    let a = Attrs::new();
    if family.is_empty() { a.family(Family::SansSerif) } else { a.family(Family::Name(family)) }
}

fn lines(b: &Buffer) -> usize {
    b.layout_runs().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(text: &str, style: LyricStyle) -> LyricView {
        LyricView {
            text: text.into(),
            sung: None,
            alpha: 1.0,
            rise: 0.0,
            highlights: Vec::new(),
            style,
            motion: LyricMotion::Gentle,
            lane_y: 0.7,
            emphasis: 0.5,
            age: 2.0,
            center: false,
            life: 0.5,
            exit: 0.0,
            seed: 0,
        }
    }

    /// 長い歌詞でも、文字は帯の幅に収まり、帯は全行を覆い、画面の下からはみ出さない。
    #[test]
    fn long_lyrics_stay_inside_the_banner() {
        let long = "どこまでも続くこの夜の向こう側で君の名前を何度も呼び続けているよ たとえ世界が終わっても";
        let latin = "I keep on calling out your name across the endless night until the morning comes again";
        for (wf, hf) in [(1280.0, 720.0), (1920.0, 1080.0), (3840.0, 2160.0), (720.0, 480.0)] {
            for text in [long, latin, "短い歌詞"] {
                for style in [
                    LyricStyle::CutInLeft,
                    LyricStyle::CutInRight,
                    LyricStyle::CenterImpact,
                    LyricStyle::SideLeft,
                    LyricStyle::SideRight,
                    LyricStyle::FloatRise,
                    LyricStyle::Bottom,
                ] {
                    let l = view(text, style);
                    let p = compute_placement(&l, wf, hf, 1.0, 0.0, 0.0);
                    let shape_w = (p.box_width - 36.0).max(120.0);
                    let lines = (est_text_width(text, p.font_size) * p.scale / shape_w).ceil().max(1.0);
                    assert!(p.banner_h >= p.font_size * (1.28 * lines + 0.2), "{style:?} {wf} {text}: 帯が行数に足りない");
                    assert!(p.banner_y + p.banner_h <= hf, "{style:?} {wf} {text}: 画面の下からはみ出す");
                }
            }
        }
    }
}
