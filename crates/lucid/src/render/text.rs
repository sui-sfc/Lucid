//! 歌詞とテレメトリ HUD 表示 (glyphon = cosmic-text + wgpu)。
//!
//! - 現在の行を大きく、次の行を小さく表示する
//! - 拡張 LRC の単語タイミングがあれば、歌った部分からネオン発光する (カラオケ風)
//! - 情景 (シアン/アクセント)・動き (ネオンピンク)・感情 (サイバーゴールド) で強調語を色分け
//! - ネオングロー背光 + 濃コントラスト影でサイバーパンク字幕風に浮かび上がらせる

use glyphon::cosmic_text::Align;
use glyphon::{
    Attrs, Buffer, Cache, Color, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache, TextArea, TextAtlas, TextBounds,
    TextRenderer, Viewport, Weight,
};
use lucid_core::VisualScore;
use lucid_core::lyrics::HighlightKind;
use lucid_core::score::index_at;

/// 1 フレームぶんの表示内容。
#[derive(Default)]
pub struct TextFrame {
    pub lyric: Option<LyricView>,
    pub next_line: Option<String>,
    pub hud: Option<String>,
    /// 画面中央のメッセージ (読み込み中・エラー・ファイル待ち)
    pub center: Option<String>,
    /// サイバーパンク GUI パネル・ライブラリ・設定画面のラベル群
    pub ui_labels: Vec<UiLabel>,
    /// Stage HUD の Y オフセット (0 のとき既定 22px)
    pub hud_top: f32,
    pub beat_pulse: f32,
    pub main_col: [f32; 3],
    pub accent: [f32; 3],
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum UiAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// GUI 上に配置するテキストラベル (スクロール等のクリップ境界付き)。
#[derive(Clone, PartialEq)]
pub struct UiLabel {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub size: f32,
    pub color: [u8; 4],
    pub bold: bool,
    pub align: UiAlign,
    /// ピクセル単位のクリップ境界 [left, top, right, bottom]
    pub clip: [i32; 4],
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
}

/// 再生位置 t での歌詞の表示状態を作る。
pub fn lyric_at(score: &VisualScore, t: f64) -> (Option<LyricView>, Option<String>) {
    let Some(l) = &score.lyrics else { return (None, None) };
    let Some(i) = index_at(&l.lines, t, |x| x.start) else {
        return (None, l.lines.first().filter(|f| f.start - t < 3.0).map(|f| f.text.clone()));
    };
    let line = &l.lines[i];
    let next = l.lines.get(i + 1).map(|n| n.text.clone());
    if t >= line.end {
        return (None, next.filter(|_| l.lines[i + 1].start - t < 3.0));
    }
    let fade_in = (((t - line.start) / 0.18) as f32).clamp(0.0, 1.0);
    let fade_out = (((line.end - t) / 0.28) as f32).clamp(0.0, 1.0);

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
    (Some(LyricView { text: line.text.clone(), sung, alpha: fade_in.min(fade_out), rise: 1.0 - fade_in, highlights }), next)
}

type LayoutKey = (Option<(String, Option<usize>)>, Option<String>, Option<String>, Option<String>, u32, u32, [u8; 3], [u8; 3]);

#[derive(Clone, PartialEq, Eq)]
struct UiShapeKey {
    text: String,
    width_q: i32,
    size_q: i32,
    bold: bool,
    align: UiAlign,
}

struct UiSlot {
    key: UiShapeKey,
    buf: Buffer,
}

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
    ui_slots: Vec<UiSlot>,
    key: LayoutKey,
}

const FONT_CANDIDATES: [&str; 6] = ["BIZ UDPGothic", "Yu Gothic UI", "Yu Gothic", "Meiryo", "Noto Sans CJK JP", "Noto Sans JP"];

impl TextLayer {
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
            ui_slots: Vec::with_capacity(96),
            key: Default::default(),
        }
    }

    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, w: u32, h: u32, f: &TextFrame) {
        let (wf, hf) = (w as f32, h as f32);
        let lyric_size = (hf * 0.054).clamp(22.0, 94.0);
        let small = (hf * 0.017).clamp(11.5, 20.0);

        let key = (
            f.lyric.as_ref().map(|l| (l.text.clone(), l.sung)),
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

            if let Some(l) = &f.lyric {
                let m = Metrics::new(lyric_size, lyric_size * 1.3);
                for b in [&mut self.lyric, &mut self.glow, &mut self.shadow] {
                    b.set_metrics_and_size(m, Some(wf * 0.9), None);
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
                // 全テーマで白飛びせず鮮明に区別できるネオン強調色 (情景=シアン系, 動き=ピンク系, 感情=ゴールド)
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
                self.lyric.set_rich_text(spans, &bold, Shaping::Advanced, Some(Align::Center));
                self.glow.set_text(&l.text, &bold.clone().color(Color::rgba(acc_u[0].max(90), acc_u[1].max(90), acc_u[2].max(130), 115)), Shaping::Advanced, Some(Align::Center));
                self.shadow.set_text(&l.text, &bold.clone().color(Color::rgba(0, 0, 8, 200)), Shaping::Advanced, Some(Align::Center));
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
                simple(&mut self.next, fs, n, lyric_size * 0.52, wf * 0.9, Some(Align::Center), &base);
            }
            if let Some(hud) = &f.hud {
                simple(&mut self.hud, fs, hud, small, wf * 0.72, None, &base);
            }
            if let Some(c) = &f.center {
                simple(&mut self.center, fs, c, (hf * 0.028).clamp(16.0, 34.0), wf * 0.8, Some(Align::Center), &base);
            }
            self.key = key;
        }

        // UI ラベル群: 各スロットごとにシェイプ結果をキャッシュし、変更された行だけ再シェイプする
        if self.ui_slots.len() < f.ui_labels.len() {
            let need = f.ui_labels.len() - self.ui_slots.len();
            for _ in 0..need {
                let buf = Buffer::new(&mut self.font_system, Metrics::new(14.0, 18.0));
                self.ui_slots.push(UiSlot {
                    key: UiShapeKey { text: String::new(), width_q: 0, size_q: 0, bold: false, align: UiAlign::Left },
                    buf,
                });
            }
        }
        let ui_base = attrs(&self.family);
        let ui_bold = ui_base.clone().weight(Weight::BOLD);
        for (slot, lbl) in self.ui_slots.iter_mut().zip(f.ui_labels.iter()) {
            let shape_key = UiShapeKey {
                text: lbl.text.clone(),
                width_q: (lbl.width * 2.0).round() as i32,
                size_q: (lbl.size * 4.0).round() as i32,
                bold: lbl.bold,
                align: lbl.align,
            };
            if slot.key != shape_key {
                let sz = lbl.size.max(8.0);
                let a = if lbl.bold { &ui_bold } else { &ui_base };
                let align = match lbl.align {
                    UiAlign::Left => Some(Align::Left),
                    UiAlign::Center => Some(Align::Center),
                    UiAlign::Right => Some(Align::Right),
                };
                slot.buf.set_metrics_and_size(Metrics::new(sz, sz * 1.28), Some(lbl.width.max(12.0)), None);
                slot.buf.set_text(&lbl.text, a, Shaping::Advanced, align);
                slot.buf.shape_until_scroll(&mut self.font_system, false);
                slot.key = shape_key;
            }
        }

        let mut areas: Vec<TextArea> = Vec::with_capacity(6 + f.ui_labels.len());
        let full = TextBounds { left: 0, top: 0, right: w as i32, bottom: h as i32 };
        let lyric_top = hf * 0.69;
        if let Some(l) = &f.lyric {
            let scale = 1.0 + 0.038 * f.beat_pulse;
            let left = wf * 0.05 + wf * 0.9 * (1.0 - scale) / 2.0;
            let top = lyric_top + 18.0 * l.rise - lyric_size * 1.3 * (scale - 1.0) / 2.0;
            let a = (l.alpha * 255.0) as u8;
            // 1) 濃黒影 2) ネオン背光 3) 本体テキスト
            areas.push(TextArea { buffer: &self.shadow, left: left + 2.5, top: top + 3.5, scale, bounds: full, default_color: Color::rgba(0, 0, 8, a), custom_glyphs: &[] });
            areas.push(TextArea { buffer: &self.glow, left: left - 1.5, top: top - 1.0, scale, bounds: full, default_color: Color::rgba(120, 220, 255, a / 2), custom_glyphs: &[] });
            areas.push(TextArea { buffer: &self.lyric, left, top, scale, bounds: full, default_color: Color::rgba(255, 255, 255, a), custom_glyphs: &[] });
        }
        if f.next_line.is_some() {
            let top = lyric_top + lyric_size * 1.3 * (lines(&self.lyric).max(1) as f32) + lyric_size * 0.30;
            let c = f.main_col.map(|v| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8);
            areas.push(TextArea { buffer: &self.next, left: wf * 0.05, top, scale: 1.0, bounds: full, default_color: Color::rgba(c[0].max(140), c[1].max(190), c[2].max(210), 155), custom_glyphs: &[] });
        }
        if f.hud.is_some() {
            let top = if f.hud_top > 0.0 { f.hud_top } else { 22.0 };
            areas.push(TextArea { buffer: &self.hud, left: 26.0, top, scale: 1.0, bounds: full, default_color: Color::rgba(205, 245, 255, 220), custom_glyphs: &[] });
        }
        if f.center.is_some() {
            let top = hf * 0.48 - lines(&self.center) as f32 * (hf * 0.028).clamp(16.0, 34.0) * 0.7;
            areas.push(TextArea { buffer: &self.center, left: wf * 0.1, top, scale: 1.0, bounds: full, default_color: Color::rgba(220, 248, 255, 235), custom_glyphs: &[] });
        }
        for (slot, lbl) in self.ui_slots.iter().zip(f.ui_labels.iter()) {
            if lbl.color[3] == 0 || lbl.clip[2] <= lbl.clip[0] || lbl.clip[3] <= lbl.clip[1] {
                continue;
            }
            areas.push(TextArea {
                buffer: &slot.buf,
                left: lbl.x,
                top: lbl.y,
                scale: 1.0,
                bounds: TextBounds {
                    left: lbl.clip[0].max(0),
                    top: lbl.clip[1].max(0),
                    right: lbl.clip[2].min(w as i32),
                    bottom: lbl.clip[3].min(h as i32),
                },
                default_color: Color::rgba(lbl.color[0], lbl.color[1], lbl.color[2], lbl.color[3]),
                custom_glyphs: &[],
            });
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
