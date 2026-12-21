//! ライブラリ画面 (一覧・グリッド・アルバム) と曲の行の操作。

use super::*;

impl Gui {
    // ───────────────────────── Library ─────────────────────────

    pub(super) fn library(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, out: &mut Vec<UiAction>) {
        if self.show_queue {
            egui::Panel::right("queue")
                .exact_size(300.0)
                .frame(egui::Frame::NONE.fill(pal.panel).inner_margin(Margin::same(16)).stroke(Stroke::new(1.0, pal.line)))
                .show(ui, |ui| queue_panel(ui, input, pal, out));
        }
        egui::CentralPanel::no_frame()
            .frame(egui::Frame::NONE.fill(pal.panel).inner_margin(Margin { left: 24, right: 24, top: 20, bottom: 8 }))
            .show(ui, |ui| {
                // 見出しと操作
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("ライブラリ")).family(bold()).size(24.0).color(pal.text));
                    ui.label(RichText::new(trf!("{} 曲", input.tracks.len())).color(pal.dim));
                    if input.scanning {
                        ui.spinner();
                        ui.label(RichText::new(tr("フォルダを読み込み中")).color(pal.dim));
                    } else if let Some((done, total)) = input.batch_progress {
                        ui.spinner();
                        ui.label(RichText::new(trf!("裏で解析中 {}/{}", done, total)).color(pal.dim))
                            .on_hover_text(tr("未解析の曲を順に解析しています"));
                        if ui.small_button(tr("止める")).on_hover_text(tr("裏での解析をやめる (設定 › ライブラリで再開できます)")).clicked() {
                            out.push(UiAction::ToggleBackgroundAnalysis);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let q = if input.queue.is_empty() { tr("キュー").to_string() } else { trf!("キュー ({})", input.queue.len()) };
                        if ui.selectable_label(self.show_queue, q).clicked() {
                            self.show_queue = !self.show_queue;
                        }
                        if ui.button(tr("再読み込み")).on_hover_text(tr("登録フォルダを読み直す")).clicked() {
                            out.push(UiAction::RescanLibrary);
                        }
                        if ui.button(tr("+ ファイル")).clicked() {
                            out.push(UiAction::AddFiles);
                        }
                        if ui.add(accent_button(pal, tr("+ フォルダ"))).clicked() {
                            out.push(UiAction::PickFolder);
                        }
                    });
                });
                if let Some(e) = input.scan_error {
                    ui.label(RichText::new(e).color(pal.bad));
                }
                ui.add_space(8.0);

                // 検索・並べ替え・絞り込み
                ui.horizontal(|ui| {
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text(tr("曲名・アーティスト・アルバムで検索  (Ctrl+F)"))
                            .desired_width(300.0),
                    );
                    if std::mem::take(&mut self.focus_search) {
                        search.request_focus();
                    }
                    if !self.search.is_empty() && ui.small_button("×").clicked() {
                        self.search.clear();
                    }
                    ui.add_space(12.0);
                    egui::ComboBox::from_id_salt("sort").selected_text(trf!("並べ替え: {}", self.sort.label())).show_ui(ui, |ui| {
                        for k in SortKey::ALL {
                            ui.selectable_value(&mut self.sort, k, k.label());
                        }
                    });
                    if ui.button(if self.sort_desc { "↓" } else { "↑" }).on_hover_text(tr("昇順 / 降順")).clicked() {
                        self.sort_desc = !self.sort_desc;
                    }
                    ui.add_space(12.0);
                    ui.selectable_value(&mut self.state_filter, StateFilter::All, tr("すべて"));
                    ui.selectable_value(&mut self.state_filter, StateFilter::NotAnalyzed, tr("未解析"));
                    ui.selectable_value(&mut self.state_filter, StateFilter::Failed, tr("解析失敗"));
                    if ui.selectable_label(input.filter_lyrics, tr("歌詞ありのみ")).clicked() {
                        out.push(UiAction::ToggleFilterLyrics);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // 右から並ぶので逆順に置く
                        for (l, label) in [(LibLayout::Albums, tr("アルバム")), (LibLayout::Grid, tr("グリッド")), (LibLayout::List, tr("リスト"))] {
                            if ui.selectable_label(input.layout == l, label).clicked() {
                                if input.layout != l {
                                    out.push(UiAction::SetLibraryLayout(l));
                                }
                                if l == LibLayout::Albums {
                                    self.open_album = None;
                                }
                            }
                        }
                    });
                });
                ui.add_space(10.0);

                let rows = self.filtered(input);
                self.visible = rows.iter().map(|&i| input.tracks[i].path.clone()).collect();
                if input.tracks.is_empty() {
                    empty_library(ui, pal, out);
                } else if rows.is_empty() {
                    ui.add_space(40.0);
                    ui.vertical_centered(|ui| ui.label(RichText::new(tr("条件に合う曲がありません")).color(pal.dim)));
                } else if input.layout == LibLayout::Albums {
                    self.albums_view(ui, input, pal, &rows, out);
                } else if input.layout == LibLayout::Grid {
                    self.grid_view(ui, input, pal, &rows, out);
                } else {
                    self.list_view(ui, input, pal, &rows, out);
                }
            });
    }

    pub(super) fn filtered(&self, input: &GuiInput) -> Vec<usize> {
        let mut rows: Vec<usize> = input
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.matches_query(&self.search))
            .filter(|(_, t)| !input.filter_lyrics || t.lyrics.has_lyrics())
            .filter(|(_, t)| match self.state_filter {
                StateFilter::All => true,
                StateFilter::NotAnalyzed => t.analysis == AnalysisState::NotAnalyzed,
                StateFilter::Failed => t.analysis == AnalysisState::Failed,
            })
            .map(|(i, _)| i)
            .collect();
        let ts = input.tracks;
        let lc = |s: &str| s.to_lowercase();
        match self.sort {
            SortKey::Title => rows.sort_by_cached_key(|&i| lc(&ts[i].title)),
            SortKey::Artist => rows.sort_by_cached_key(|&i| (lc(&ts[i].artist), lc(&ts[i].album), lc(&ts[i].title))),
            SortKey::Album => rows.sort_by_cached_key(|&i| (lc(&ts[i].album), lc(&ts[i].title))),
            SortKey::Duration => rows.sort_by(|&a, &b| ts[a].duration.unwrap_or(0.0).total_cmp(&ts[b].duration.unwrap_or(0.0))),
            // 新しい順を既定にする
            SortKey::Added => rows.sort_by_key(|&i| std::cmp::Reverse(ts[i].added_at)),
            SortKey::LastPlayed => rows.sort_by_key(|&i| std::cmp::Reverse(ts[i].last_played.unwrap_or(0))),
        }
        if self.sort_desc {
            rows.reverse();
        }
        rows
    }

    pub(super) fn effective_state(&self, input: &GuiInput, t: &LibraryTrack) -> AnalysisState {
        match (input.loading, input.batch_current) {
            (Some((p, _)), _) if p == t.path => AnalysisState::Analyzing,
            (_, Some(p)) if p == t.path => AnalysisState::Analyzing,
            _ => t.analysis,
        }
    }

    pub(super) fn list_view(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, rows: &[usize], out: &mut Vec<UiAction>) {
        const ROW_H: f32 = 40.0;
        let w = ui.available_width();
        let cols = ListCols::for_width(w);
        // 見出し
        let (head, _) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::hover());
        let p = ui.painter();
        let f = FontId::proportional(12.0);
        p.text(egui::pos2(head.min.x + cols.title, head.center().y), Align2::LEFT_CENTER, tr("曲名"), f.clone(), pal.dim);
        p.text(egui::pos2(head.min.x + cols.artist, head.center().y), Align2::LEFT_CENTER, tr("アーティスト"), f.clone(), pal.dim);
        if cols.album > 0.0 {
            p.text(egui::pos2(head.min.x + cols.album, head.center().y), Align2::LEFT_CENTER, tr("アルバム"), f.clone(), pal.dim);
        }
        p.text(egui::pos2(head.min.x + cols.time, head.center().y), Align2::RIGHT_CENTER, tr("時間"), f.clone(), pal.dim);
        p.text(egui::pos2(head.min.x + cols.format, head.center().y), Align2::LEFT_CENTER, tr("形式"), f.clone(), pal.dim);
        p.text(egui::pos2(head.min.x + cols.state, head.center().y), Align2::LEFT_CENTER, tr("解析"), f, pal.dim);
        ui.painter().hline(head.x_range(), head.max.y, Stroke::new(1.0, pal.line));

        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW_H, rows.len(), |ui, range| {
            for &i in &rows[range] {
                let t = &input.tracks[i];
                let playing = input.now.as_ref().is_some_and(|n| n.path == t.path);
                let selected = self.selected.as_ref() == Some(&t.path);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
                let p = ui.painter_at(rect);
                if selected || resp.hovered() {
                    p.rect_filled(rect.shrink(1.0), CornerRadius::same(pal.radius.min(6)), pal.panel_hi);
                }
                let y = rect.center().y;
                art_or_placeholder(&p, &mut self.art, egui::Rect::from_center_size(egui::pos2(rect.min.x + 18.0, y), Vec2::splat(28.0)), t, pal);
                let tc = if playing { pal.accent } else { pal.text };
                let font = FontId::proportional(14.0);
                clip_text(&p, egui::pos2(rect.min.x + cols.title, y), &t.title, font.clone(), tc, cols.artist - cols.title - 12.0);
                let artist_w = if cols.album > 0.0 { cols.album - cols.artist } else { cols.time - 60.0 - cols.artist } - 12.0;
                clip_text(&p, egui::pos2(rect.min.x + cols.artist, y), &t.artist, font.clone(), pal.dim, artist_w);
                if cols.album > 0.0 {
                    clip_text(&p, egui::pos2(rect.min.x + cols.album, y), &t.album, font.clone(), pal.dim, cols.time - 60.0 - cols.album);
                }
                p.text(egui::pos2(rect.min.x + cols.time, y), Align2::RIGHT_CENTER, t.duration.map(mmss).unwrap_or_default(), font.clone(), pal.dim);
                p.text(egui::pos2(rect.min.x + cols.format, y), Align2::LEFT_CENTER, &t.format, FontId::proportional(12.0), pal.dim);
                let st = self.effective_state(input, t);
                state_badge(&p, egui::pos2(rect.min.x + cols.state, y), st, pal);

                self.track_interactions(&resp, t, out);
            }
        });
    }

    pub(super) fn grid_view(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, rows: &[usize], out: &mut Vec<UiAction>) {
        const CARD_W: f32 = 168.0;
        const CARD_H: f32 = 228.0;
        const GAP: f32 = 16.0;
        let w = ui.available_width();
        let per_row = (((w + GAP) / (CARD_W + GAP)).floor() as usize).max(1);
        let n_rows = rows.len().div_ceil(per_row);
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, CARD_H + GAP, n_rows, |ui, range| {
            for r in range {
                let (line, _) = ui.allocate_exact_size(Vec2::new(w, CARD_H + GAP), Sense::hover());
                for c in 0..per_row {
                    let Some(&i) = rows.get(r * per_row + c) else { break };
                    let t = &input.tracks[i];
                    let rect = egui::Rect::from_min_size(egui::pos2(line.min.x + c as f32 * (CARD_W + GAP), line.min.y), Vec2::new(CARD_W, CARD_H));
                    let resp = ui.interact(rect, ui.scope_id().with(("card", i)), Sense::click());
                    let p = ui.painter_at(rect);
                    let selected = self.selected.as_ref() == Some(&t.path);
                    if selected || resp.hovered() {
                        p.rect_filled(rect, CornerRadius::same(pal.radius), pal.panel_hi);
                    }
                    let art = egui::Rect::from_min_size(rect.min + Vec2::new(8.0, 8.0), Vec2::splat(CARD_W - 16.0));
                    art_or_placeholder(&p, &mut self.art, art, t, pal);
                    let playing = input.now.as_ref().is_some_and(|n| n.path == t.path);
                    clip_text(&p, egui::pos2(art.min.x, art.max.y + 16.0), &t.title, FontId::proportional(14.0), if playing { pal.accent } else { pal.text }, art.width());
                    clip_text(&p, egui::pos2(art.min.x, art.max.y + 36.0), &t.artist, FontId::proportional(12.5), pal.dim, art.width());
                    state_badge(&p, egui::pos2(art.min.x, art.max.y + 56.0), self.effective_state(input, t), pal);
                    self.track_interactions(&resp, t, out);
                }
            }
        });
    }

    /// アルバムごとのカード。クリックで開くと収録曲の一覧になる。
    pub(super) fn albums_view(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, rows: &[usize], out: &mut Vec<UiAction>) {
        let albums = group_albums(input.tracks, rows, self.sort_desc);
        if let Some(key) = self.open_album.clone() {
            match albums.iter().find(|a| a.key == key) {
                Some(a) => return self.album_detail(ui, input, pal, a, out),
                // 絞り込みで消えたら一覧に戻る
                None => self.open_album = None,
            }
        }
        // 再生の前後の曲は、アルバム順・収録順に並べる
        self.visible = albums.iter().flat_map(|a| a.tracks.iter().map(|&i| input.tracks[i].path.clone())).collect();

        const CARD_W: f32 = 168.0;
        const CARD_H: f32 = 232.0;
        const GAP: f32 = 16.0;
        let w = ui.available_width();
        let per_row = (((w + GAP) / (CARD_W + GAP)).floor() as usize).max(1);
        let n_rows = albums.len().div_ceil(per_row);
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, CARD_H + GAP, n_rows, |ui, range| {
            for r in range {
                let (line, _) = ui.allocate_exact_size(Vec2::new(w, CARD_H + GAP), Sense::hover());
                for c in 0..per_row {
                    let Some(a) = albums.get(r * per_row + c) else { break };
                    let first = &input.tracks[a.tracks[0]];
                    let rect = egui::Rect::from_min_size(egui::pos2(line.min.x + c as f32 * (CARD_W + GAP), line.min.y), Vec2::new(CARD_W, CARD_H));
                    let resp = ui.interact(rect, ui.scope_id().with(("album", r * per_row + c)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let p = ui.painter_at(rect);
                    if resp.hovered() {
                        p.rect_filled(rect, CornerRadius::same(pal.radius), pal.panel_hi);
                    }
                    let art = egui::Rect::from_min_size(rect.min + Vec2::new(8.0, 8.0), Vec2::splat(CARD_W - 16.0));
                    art_or_placeholder(&p, &mut self.art, art, first, pal);
                    let playing = input.now.as_ref().is_some_and(|n| a.tracks.iter().any(|&i| input.tracks[i].path == n.path));
                    clip_text(&p, egui::pos2(art.min.x, art.max.y + 16.0), &a.title, FontId::proportional(14.0), if playing { pal.accent } else { pal.text }, art.width());
                    clip_text(&p, egui::pos2(art.min.x, art.max.y + 36.0), &a.artist, FontId::proportional(12.5), pal.dim, art.width());
                    p.text(egui::pos2(art.min.x, art.max.y + 56.0), Align2::LEFT_CENTER, trf!("{} 曲", a.tracks.len()), FontId::proportional(12.0), pal.dim);
                    if resp.clicked() {
                        self.open_album = Some(a.key.clone());
                    }
                    if resp.double_clicked() {
                        self.visible = a.tracks.iter().map(|&i| input.tracks[i].path.clone()).collect();
                        out.push(UiAction::PlayInContext(first.path.clone()));
                    }
                    resp.context_menu(|ui| {
                        if ui.button(tr("アルバムを再生")).clicked() {
                            self.visible = a.tracks.iter().map(|&i| input.tracks[i].path.clone()).collect();
                            out.push(UiAction::PlayInContext(first.path.clone()));
                            ui.close();
                        }
                        if ui.button(tr("キューに追加")).clicked() {
                            out.extend(a.tracks.iter().map(|&i| UiAction::QueueAdd(input.tracks[i].path.clone())));
                            ui.close();
                        }
                    });
                }
            }
        });
    }

    pub(super) fn album_detail(&mut self, ui: &mut egui::Ui, input: &GuiInput, pal: &Pal, a: &Album, out: &mut Vec<UiAction>) {
        self.visible = a.tracks.iter().map(|&i| input.tracks[i].path.clone()).collect();
        let first = &input.tracks[a.tracks[0]];
        if ui.button(tr("← アルバム一覧")).clicked() {
            self.open_album = None;
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let (art, _) = ui.allocate_exact_size(Vec2::splat(140.0), Sense::hover());
            art_or_placeholder(ui.painter(), &mut self.art, art, first, pal);
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(&a.title).family(bold()).size(26.0).color(pal.text));
                ui.label(RichText::new(&a.artist).size(15.0).color(pal.dim));
                let total: f64 = a.tracks.iter().filter_map(|&i| input.tracks[i].duration).sum();
                ui.label(RichText::new(format!("{}  ·  {}", trf!("{} 曲", a.tracks.len()), mmss(total))).color(pal.dim));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.add(accent_button(pal, tr("▶ 再生"))).clicked() {
                        out.push(UiAction::PlayInContext(first.path.clone()));
                    }
                    if ui.button(tr("キューに追加")).clicked() {
                        out.extend(a.tracks.iter().map(|&i| UiAction::QueueAdd(input.tracks[i].path.clone())));
                    }
                });
            });
        });
        ui.add_space(10.0);
        self.list_view(ui, input, pal, &a.tracks, out);
    }

    pub(super) fn track_interactions(&mut self, resp: &egui::Response, t: &LibraryTrack, out: &mut Vec<UiAction>) {
        if resp.clicked() {
            self.selected = Some(t.path.clone());
        }
        if resp.double_clicked() {
            out.push(UiAction::PlayInContext(t.path.clone()));
        }
        resp.context_menu(|ui| {
            if ui.button(tr("再生")).clicked() {
                out.push(UiAction::PlayInContext(t.path.clone()));
                ui.close();
            }
            if ui.button(tr("次に再生")).clicked() {
                out.push(UiAction::QueuePlayNext(t.path.clone()));
                ui.close();
            }
            if ui.button(tr("キューに追加")).clicked() {
                out.push(UiAction::QueueAdd(t.path.clone()));
                ui.close();
            }
            if ui.button(tr("歌詞を入力・編集…")).clicked() {
                let existing = lucid_core::lyrics::lyric_candidates(&t.path).iter().find_map(|p| lucid_core::lyrics::read_text(p)).unwrap_or_default();
                self.lyrics_editor = Some((t.path.clone(), t.title.clone(), existing));
                ui.close();
            }
            if ui.button(tr("Visual Score を開く")).clicked() {
                out.push(UiAction::OpenScore(t.path.clone()));
                ui.close();
            }
            if ui.button(tr("動画を書き出す…")).clicked() {
                out.push(UiAction::OpenExport(t.path.clone()));
                ui.close();
            }
            ui.separator();
            if ui.button(tr("ライブラリから外す…")).clicked() {
                self.confirm = Some(Confirm::RemoveTrack(t.path.clone(), t.title.clone()));
                ui.close();
            }
        });
    }

}

#[derive(Clone, Copy)]
pub(super) struct ListCols {
    title: f32,
    artist: f32,
    album: f32,
    time: f32,
    format: f32,
    state: f32,
}

impl ListCols {
    pub(super) fn for_width(w: f32) -> Self {
        let state = w - 96.0;
        let format = state - 64.0;
        let time = format - 16.0;
        let title = 44.0;
        let span = time - 60.0 - title;
        if w > 900.0 {
            Self { title, artist: title + span * 0.42, album: title + span * 0.70, time, format, state }
        } else {
            Self { title, artist: title + span * 0.55, album: 0.0, time, format, state }
        }
    }
}
pub(super) fn track_row_compact(ui: &mut egui::Ui, pal: &Pal, title: &str, artist: &str) -> egui::Response {
    let w = ui.available_width();
    let (rect, r) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::click());
    let p = ui.painter_at(rect);
    if r.hovered() {
        p.rect_filled(rect, CornerRadius::same(pal.radius.min(6)), pal.panel_hi);
    }
    clip_text(&p, egui::pos2(rect.min.x + 8.0, rect.min.y + 13.0), title, FontId::proportional(14.0), pal.text, w - 16.0);
    clip_text(&p, egui::pos2(rect.min.x + 8.0, rect.min.y + 30.0), artist, FontId::proportional(12.0), pal.dim, w - 16.0);
    r
}

pub(super) fn state_badge(p: &egui::Painter, left_center: egui::Pos2, s: AnalysisState, pal: &Pal) {
    let c = pal.state_color(s);
    p.circle_filled(left_center + Vec2::new(4.0, 0.0), 3.5, c);
    p.text(left_center + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, s.label(), FontId::proportional(12.0), c);
}
/// ライブラリのアルバム。同じフォルダにある同じアルバム名の曲をまとめる (同名の別アルバムを混ぜないため)。
pub(super) struct Album {
    key: (String, PathBuf),
    title: String,
    artist: String,
    /// 収録順 (タグのディスク・トラック番号、無ければファイル名順)
    tracks: Vec<usize>,
}

pub(super) fn group_albums(tracks: &[LibraryTrack], rows: &[usize], desc: bool) -> Vec<Album> {
    let mut map: std::collections::HashMap<(String, PathBuf), Vec<usize>> = std::collections::HashMap::new();
    for &i in rows {
        let t = &tracks[i];
        let dir = t.path.parent().map(Path::to_path_buf).unwrap_or_default();
        map.entry((t.album.trim().to_string(), dir)).or_default().push(i);
    }
    let mut albums: Vec<Album> = map
        .into_iter()
        .map(|(key, mut ids)| {
            // タグのトラック番号順。番号の無い曲はファイル名順で後ろに並べる
            ids.sort_by_cached_key(|&i| {
                (tracks[i].track_no.unwrap_or(u32::MAX), tracks[i].path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default())
            });
            let a0 = &tracks[ids[0]].artist;
            let artist = if ids.iter().all(|&i| &tracks[i].artist == a0) { a0.clone() } else { tr("複数のアーティスト").to_string() };
            let title = if key.0.is_empty() {
                key.1.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| tr("アルバム名なし").to_string())
            } else {
                key.0.clone()
            };
            Album { key, title, artist, tracks: ids }
        })
        .collect();
    albums.sort_by_cached_key(|a| (a.title.to_lowercase(), a.artist.to_lowercase()));
    if desc {
        albums.reverse();
    }
    albums
}
