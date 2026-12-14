//! 歌詞と情報表示 (glyphon = cosmic-text + wgpu)。
//!
//! - 現在の行を大きく、次の行を小さく表示する
//! - 拡張 LRC の単語タイミングがあれば、歌った部分から色が変わる (カラオケ風)
//! - 拍に合わせて文字がわずかに脈打つ
//!
//! 日本語フォントは Windows 標準のもの (BIZ UDPゴシック / 游ゴシック / メイリオ) を優先して使う。

use glyphon::cosmic_text::Align;
use glyphon::{
    Attrs, Buffer, Cache, Color, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache, TextArea, TextAtlas, TextBounds,
    TextRenderer, Viewport, Weight,
};
use lucid_core::VisualScore;
use lucid_core::score::index_at;

/// 1 フレームぶんの表示内容。
#[derive(Default)]
pub struct TextFrame {
    pub lyric: Option<LyricView>,
    pub next_line: Option<String>,
    pub hud: Option<String>,
    /// 画面中央のメッセージ (読み込み中・エラー・ファイル待ち)
    pub center: Option<String>,
    pub beat_pulse: f32,
    pub accent: [f32; 3],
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
    /// 強調する語 (情景・動き・感情) のバイト範囲
    pub highlights: Vec<(usize, usize)>,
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
        // 行と行の間: 次の行を予告だけする
        return (None, next.filter(|_| l.lines[i + 1].start - t < 3.0));
    }
    let fade_in = (((t - line.start) / 0.2) as f32).clamp(0.0, 1.0);
    let fade_out = (((line.end - t) / 0.3) as f32).clamp(0.0, 1.0);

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
        // 単語を連結した長さが表示テキストと違う場合 (空白の扱い) に備えて丸める
        let mut b = bytes.min(line.text.len());
        while !line.text.is_char_boundary(b) {
            b -= 1;
        }
        b
    });
    let highlights = line.highlights.iter().map(|h| (h.start, h.end)).filter(|&(a, b)| a < b && b <= line.text.len()).collect();
    (Some(LyricView { text: line.text.clone(), sung, alpha: fade_in.min(fade_out), rise: 1.0 - fade_in, highlights }), next)
}

/// 前回レイアウトした内容 (歌詞と歌った位置, 次の行, 情報, 中央, 幅, 高さ)。変わったときだけ整形し直す
type LayoutKey = (Option<(String, Option<usize>)>, Option<String>, Option<String>, Option<String>, u32, u32, [u8; 3]);

pub struct TextLayer {
    font_system: FontSystem,
    swash: SwashCache,
    viewport: Viewport,
    atlas: TextAtlas,
    renderer: TextRenderer,
    family: String,
    lyric: Buffer,
    shadow: Buffer,
    next: Buffer,
    hud: Buffer,
    center: Buffer,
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
        let (lyric, shadow, next, hud, center) = (mk(), mk(), mk(), mk(), mk());
        Self { font_system, swash: SwashCache::new(), viewport, atlas, renderer, family, lyric, shadow, next, hud, center, key: Default::default() }
    }

    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, w: u32, h: u32, f: &TextFrame) {
        let (wf, hf) = (w as f32, h as f32);
        let lyric_size = (hf * 0.055).clamp(22.0, 96.0);
        let small = (hf * 0.018).clamp(12.0, 22.0);

        // 内容かサイズが変わったときだけレイアウトし直す (毎フレームの整形は重い)
        let key = (
            f.lyric.as_ref().map(|l| (l.text.clone(), l.sung)),
            f.next_line.clone(),
            f.hud.clone(),
            f.center.clone(),
            w,
            h,
            f.accent.map(|v| (v * 16.0) as u8),
        );
        if key != self.key {
            let base = attrs(&self.family);
            let bold = base.clone().weight(Weight::BOLD);
            let fs = &mut self.font_system;

            if let Some(l) = &f.lyric {
                let m = Metrics::new(lyric_size, lyric_size * 1.3);
                for b in [&mut self.lyric, &mut self.shadow] {
                    b.set_metrics_and_size(m, Some(wf * 0.9), None);
                }
                // 区切り: 歌った位置と強調語の境目。各区間を「歌ったか」「強調語か」で色分けする
                let hl = f.accent.map(|v| (v.powf(1.0 / 2.2) * 255.0).clamp(0.0, 255.0) as u8);
                let hl = [hl[0].max(120), hl[1].max(120), hl[2].max(120)];
                let sung_end = l.sung.unwrap_or(l.text.len());
                let mut cuts = vec![0, sung_end, l.text.len()];
                for &(a, b) in &l.highlights {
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
                        let lit = l.highlights.iter().any(|&(x, y)| c[0] >= x && c[1] <= y);
                        let col = if lit { Color::rgba(hl[0], hl[1], hl[2], a) } else { Color::rgba(255, 255, 255, a) };
                        (&l.text[c[0]..c[1]], bold.clone().color(col))
                    })
                    .collect();
                self.lyric.set_rich_text(spans, &bold, Shaping::Advanced, Some(Align::Center));
                self.shadow.set_text(&l.text, &bold.clone().color(Color::rgba(0, 0, 0, 160)), Shaping::Advanced, Some(Align::Center));
                self.lyric.shape_until_scroll(fs, false);
                self.shadow.shape_until_scroll(fs, false);
            }
            let simple = |b: &mut Buffer, fs: &mut FontSystem, text: &str, size: f32, width: f32, align: Option<Align>, attrs: &Attrs| {
                b.set_metrics_and_size(Metrics::new(size, size * 1.35), Some(width), None);
                b.set_text(text, attrs, Shaping::Advanced, align);
                b.shape_until_scroll(fs, false);
            };
            if let Some(n) = &f.next_line {
                simple(&mut self.next, fs, n, lyric_size * 0.55, wf * 0.9, Some(Align::Center), &base);
            }
            if let Some(hud) = &f.hud {
                simple(&mut self.hud, fs, hud, small, wf * 0.6, None, &base);
            }
            if let Some(c) = &f.center {
                simple(&mut self.center, fs, c, (hf * 0.03).clamp(16.0, 36.0), wf * 0.8, Some(Align::Center), &base);
            }
            self.key = key;
        }

        let mut areas: Vec<TextArea> = Vec::new();
        let full = TextBounds { left: 0, top: 0, right: w as i32, bottom: h as i32 };
        let lyric_top = hf * 0.70;
        if let Some(l) = &f.lyric {
            // 拍で少し拡大。拡大の中心が画面中央に来るよう left を補正する
            let scale = 1.0 + 0.035 * f.beat_pulse;
            let left = wf * 0.05 + wf * 0.9 * (1.0 - scale) / 2.0;
            let top = lyric_top + 18.0 * l.rise - lyric_size * 1.3 * (scale - 1.0) / 2.0;
            let a = (l.alpha * 255.0) as u8;
            areas.push(TextArea { buffer: &self.shadow, left: left + 2.0, top: top + 3.0, scale, bounds: full, default_color: Color::rgba(0, 0, 0, a), custom_glyphs: &[] });
            areas.push(TextArea { buffer: &self.lyric, left, top, scale, bounds: full, default_color: Color::rgba(255, 255, 255, a), custom_glyphs: &[] });
        }
        if f.next_line.is_some() {
            let top = lyric_top + lyric_size * 1.3 * (lines(&self.lyric).max(1) as f32) + lyric_size * 0.35;
            let c = f.accent.map(|v| (v.powf(1.0 / 2.2) * 255.0) as u8);
            areas.push(TextArea { buffer: &self.next, left: wf * 0.05, top, scale: 1.0, bounds: full, default_color: Color::rgba(c[0].max(150), c[1].max(150), c[2].max(150), 150), custom_glyphs: &[] });
        }
        if f.hud.is_some() {
            areas.push(TextArea { buffer: &self.hud, left: 20.0, top: 16.0, scale: 1.0, bounds: full, default_color: Color::rgba(235, 235, 245, 210), custom_glyphs: &[] });
        }
        if f.center.is_some() {
            let top = hf * 0.5 - lines(&self.center) as f32 * (hf * 0.03).clamp(16.0, 36.0) * 0.7;
            areas.push(TextArea { buffer: &self.center, left: wf * 0.1, top, scale: 1.0, bounds: full, default_color: Color::rgba(240, 240, 250, 230), custom_glyphs: &[] });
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
