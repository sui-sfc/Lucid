//! 動画の書き出し: 設定のダイアログと、書き出し中の進み具合 (Library や Visual Score の画面だけに出す)。

use super::{Gui, Pal, accent_button, bold, card_frame};
use crate::config::{EXPORT_HEIGHTS, ExportConfig};
use crate::i18n::tr;
use crate::ui::UiAction;
use egui::{Align2, RichText, Vec2};
use std::path::PathBuf;

/// 書き出し中の様子。
pub struct ExportStatus<'a> {
    pub title: &'a str,
    pub progress: f32,
    /// 残りのおおよその秒数
    pub eta: Option<f64>,
}

impl Gui {
    pub fn open_export(&mut self, path: PathBuf, title: String, cfg: ExportConfig) {
        self.export_dialog = Some((path, title, cfg));
    }

    pub(super) fn export_dialog(&mut self, ui: &mut egui::Ui, pal: &Pal, out: &mut Vec<UiAction>) {
        let Some((path, title, cfg)) = &mut self.export_dialog else { return };
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::unique("export-dialog")).show(ui.ctx(), |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new(tr("動画を書き出す")).family(bold()).size(18.0).color(pal.text));
            ui.label(RichText::new(title.as_str()).color(pal.dim));
            ui.add_space(10.0);
            egui::Grid::new("export-grid").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                ui.label(tr("解像度"));
                ui.horizontal(|ui| {
                    for (h, label) in EXPORT_HEIGHTS {
                        ui.radio_value(&mut cfg.height, h, label);
                    }
                });
                ui.end_row();
                ui.label(tr("フレームレート"));
                ui.horizontal(|ui| {
                    ui.radio_value(&mut cfg.fps, 60, "60 fps");
                    ui.radio_value(&mut cfg.fps, 30, "30 fps");
                });
                ui.end_row();
                ui.label(tr("形式"));
                ui.horizontal(|ui| {
                    ui.radio_value(&mut cfg.codec, "h264".to_string(), "H.264").on_hover_text(tr("どこでも再生できる"));
                    ui.radio_value(&mut cfg.codec, "hevc".to_string(), "HEVC (H.265)").on_hover_text(tr("同じ画質でファイルが小さい。再生できない環境もある"));
                });
                ui.end_row();
                ui.label(tr("ビットレート"));
                ui.horizontal(|ui| {
                    let mut auto = cfg.bitrate_mbps == 0;
                    if ui.checkbox(&mut auto, tr("自動")).changed() {
                        cfg.bitrate_mbps = if auto { 0 } else { cfg.auto_bitrate() };
                    }
                    if auto {
                        ui.label(RichText::new(format!("{} Mbps", cfg.auto_bitrate())).color(pal.dim));
                    } else {
                        ui.add(egui::DragValue::new(&mut cfg.bitrate_mbps).range(2..=200).suffix(" Mbps"));
                    }
                });
                ui.end_row();
                ui.label(tr("重ねるもの"));
                ui.horizontal(|ui| {
                    ui.checkbox(&mut cfg.lyrics, tr("歌詞"));
                    ui.checkbox(&mut cfg.hud, tr("計器表示 (HUD)"));
                });
                ui.end_row();
            });
            ui.add_space(8.0);
            ui.label(
                RichText::new(tr("見た目は今の設定 (表示モード・テーマ・情景・前景など) で描きます。1 コマずつ描くのでコマ落ちはありませんが、曲の長さより時間がかかることがあります。"))
                    .size(12.0)
                    .color(pal.dim),
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(accent_button(pal, tr("保存先を選んで書き出す"))).clicked() {
                    out.push(UiAction::StartExport(path.clone(), cfg.clone()));
                    close = true;
                }
                if ui.button(tr("キャンセル")).clicked() {
                    close = true;
                }
            });
        });
        if close || modal.should_close() {
            self.export_dialog = None;
        }
    }
}

/// 右上に出す、書き出しの進み具合と中止ボタン。
pub(super) fn progress_card(ui: &mut egui::Ui, pal: &Pal, e: &ExportStatus, out: &mut Vec<UiAction>) {
    egui::Area::new(egui::Id::unique("export-progress")).anchor(Align2::RIGHT_BOTTOM, Vec2::new(-20.0, -110.0)).show(ui.ctx(), |ui| {
        card_frame(pal).show(ui, |ui| {
            ui.set_width(300.0);
            ui.label(RichText::new(trf!("動画を書き出し中: {}", e.title)).color(pal.text));
            let pct = (e.progress * 100.0).floor();
            let text = match e.eta {
                Some(s) => trf!("{}% ・残り約 {}", pct, mmss(s)),
                None => format!("{pct}%"),
            };
            ui.add(egui::ProgressBar::new(e.progress).text(text));
            if ui.button(tr("中止")).clicked() {
                out.push(UiAction::CancelExport);
            }
        });
    });
}

fn mmss(s: f64) -> String {
    let s = s.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
