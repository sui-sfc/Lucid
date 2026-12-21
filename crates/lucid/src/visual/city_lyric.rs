//! SCAN CITY の更新と、刻む歌詞 (語の分け方・パネル) の準備。

use super::*;

impl VisualState {
    /// スキャン都市の街・カメラ・走査を更新する (Visual Score の再生位置だけから決まる)。
    pub(super) fn update_city(&mut self, score: Option<&VisualScore>, t: f64, size: (f32, f32)) {
        let weight = self.city_weight();
        let Some(score) = score.filter(|_| weight > 0.002) else {
            self.city = None;
            return;
        };
        // 街の種: スキャン都市の情景の種 (固定表示のときは曲の最初の情景の種)
        let seed = score
            .direction
            .scenes
            .iter()
            .find(|e| e.scene == SceneId::ScanCity)
            .or(score.direction.scenes.first())
            .map_or(0x5EED, |e| e.seed);
        if self.city_geo.as_ref().is_none_or(|g| g.seed != seed) {
            // ビルの高さ・街区・交通量などは曲の解析結果から (CityProfile)
            self.city_geo = Some(Arc::new(CityGeometry::generate(seed, &CityProfile::from_score(score))));
            self.city_plan = None;
        }
        let Some(geo) = self.city_geo.clone() else { return };
        if self.city_plan.as_ref().is_none_or(|p| p.seed != seed || p.route_on != self.scan_route) {
            self.city_plan = Some(CityPlan::new(score, &geo, self.scan_route));
        }
        let Some(plan) = &self.city_plan else { return };
        let scan = SceneId::ScanCity.shader_id();
        let env = if (self.scene.ids[0] - scan).abs() < 0.5 { self.scene.env_a } else { self.scene.env_b };
        let g = &self.globals;
        let audio = CityAudioInput {
            kick: self.kick_pulse,
            snare: self.snare_pulse,
            level: g.energy[0],
            build: g.feel[2],
            drop: g.feel[3],
            mod_pulse: self.mod_pulse,
            vocal: g.cyber[2],
            tension: g.cyber[3],
        };
        let mut f = plan.frame(&geo, t, size, self.scene_settings.camera_movement, env[2], &audio, self.city_art);
        // 線は青みの白にテーマの色を少し、走査光は暖色 (橙) にテーマのアクセントを少し
        let mix3 = |a: [f32; 3], b: [f32; 4], k: f32| [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k];
        // 配色はセクション境界でなめらかに補間 (Drop/転調時は即時切替) + コード進行による色相呼吸
        let (base_line, base_scan) = plan.palette_colors_at(f.scan_index, t, audio.drop, audio.mod_pulse, self.hue);
        let is_surv = f.palette == CityPalette::Surveillance;
        let tint = if is_surv { 0.0 } else if f.palette == CityPalette::Standard { 1.0 } else { 0.3 };
        let line = mix3(base_line, g.col_main, 0.22 * tint);
        let accent = mix3(base_scan, g.col_accent, 0.18 * tint);
        let line_gain = if is_surv { 0.42 + 0.24 * env[2] } else { 0.55 + 0.45 * env[2] };
        let scan_gain = if is_surv { 1.15 + 0.65 * g.energy[0] } else { 1.0 + 0.6 * g.energy[0] };
        f.uniform.col_line = [line[0], line[1], line[2], line_gain];
        f.uniform.col_scan = [accent[0], accent[1], accent[2], scan_gain];
        if is_surv {
            // 監視モノクロ時は極細の線幅に締めて高密度な建築シルエットを保つ
            f.uniform.cam[3] *= 0.78;
        }
        f.uniform.look[0] = weight;
        // スペアナ: 64 帯域 (16×vec4) を 16 帯域へヒープ確保なしで集約
        for (b, chunk) in g.spectrum.iter().enumerate().take(crate::city::SPEC_BANDS) {
            let v = chunk[0].max(chunk[1]).max(chunk[2]).max(chunk[3]);
            f.uniform.spec[b / 4][b % 4] = v;
        }
        // 夜明け: 線を少し暖かい色に
        let dawn = f.uniform.route[3];
        if dawn > 0.0 {
            let warm = [1.0, 0.62, 0.48];
            for (c, w) in f.uniform.col_line.iter_mut().zip(warm) {
                *c += (w - *c) * 0.45 * dawn;
            }
        }
        self.update_city_lyric(score, t, size, &geo, &mut f);
        self.city = Some(f);
    }

    /// 今の歌詞の行を、行の間ずっとカメラから見える壁か地面に刻む。
    /// 置き場所は行の頭で 1 度だけ決め、行の途中では動かさない (カメラが通り過ぎても刻み直さない)。
    /// 刻み直すのはカットが変わったときだけ
    pub(super) fn update_city_lyric(&mut self, score: &VisualScore, t: f64, size: (f32, f32), geo: &CityGeometry, f: &mut CityFrame) {
        let line = score.lyrics.as_ref().filter(|_| self.scan_lyrics).and_then(|l| {
            let i = l.lines.partition_point(|x| x.start <= t).checked_sub(1)?;
            let ln = &l.lines[i];
            let end = l.lines.get(i + 1).map_or(ln.end, |n| n.start.min(ln.end.max(ln.start + 0.5)));
            (t < end && !ln.text.trim().is_empty()).then_some((i, ln.start, end, ln.text.trim().to_string()))
        });
        let Some((i, start, end, text)) = line else {
            self.city_lyric = None;
            return;
        };
        let Some(plan) = self.city_plan.as_ref() else { return };
        let motion = self.scene_settings.camera_movement;
        let key = (i as u64) << 32 ^ f.shot_start.to_bits().rotate_left(7);
        let same = self.city_lyric.as_ref().is_some_and(|c| c.key == key);
        let retry = self.city_lyric_miss.is_none_or(|(k, tm)| k != key || t - tm > 0.5 || t < tm);
        if !same && retry {
            let eye0 = plan.eye_at(geo, t, size, motion);
            let ln = &score.lyrics.as_ref().expect("歌詞の行がある").lines[i];
            self.city_lyric = plan.lyric_place(geo, t, end, size, motion).map(|wall| {
                let relay = if wall.project {
                    let chunks = relay_chunks(ln, start, end);
                    let aspect = size.0.max(1.0) / size.1.max(1.0);
                    let mut words = Vec::new();
                    for k in 0..chunks.len() {
                        let (text, ts) = (&chunks[k].0, chunks[k].1);
                        let next = chunks.get(k + 1).map_or(end, |c| c.1);
                        let t1w = (next + 0.25).min(ts + 2.0).min(end);
                        // 道路標示のように、同じ語を RELAY_STEP 秒おきに先の路面・壁へ刻み直す。
                        // 1 つの刻みは歌い出し (または前の刻み) の 0.6 秒前に前方に現れ、カメラが追いつく頃に正しく読め、
                        // 次の刻みが現れるのと入れ替わりに 0.3 秒かけて消える。高速でも 1 語が 1.5 秒ほど読める
                        let mut al = (ts + 0.25).min(end);
                        let mut first = true;
                        loop {
                            let nx = al + RELAY_STEP;
                            let last = nx >= t1w;
                            let t0 = if first { (ts - 0.6).max(start) } else { al - 0.6 };
                            let t1 = if last { t1w } else { (nx - 0.3).min(t1w) };
                            let cam = plan.camera_at(geo, al, size, motion);
                            words.push(RelayWord { text: text.clone(), t0: (t0 - start) as f32, t1: (t1 - start) as f32, cam, panel: relay_panel(&cam, aspect, text), sweep: first });
                            if last {
                                break;
                            }
                            al = nx;
                            first = false;
                        }
                    }
                    words
                } else {
                    Vec::new()
                };
                CityLyric { key, text: text.clone(), wall, shown_at: t, eye0, relay }
            });
            self.city_lyric_miss = if self.city_lyric.is_none() { Some((key, t)) } else { None };
        }
        let Some(c) = self.city_lyric.as_ref().filter(|c| c.key == key) else {
            self.city_lyric = None;
            return;
        };
        // 歌詞の時刻どおりに左から現れ (行の頭の 4 割か 1.2 秒)、行の終わりに消える。
        // 置き場所が遅れて見つかったときも、現れ方は行の頭から数える (歌より遅れて文字が出てこない)
        let reveal = ((t - start) / ((end - start) * 0.4).clamp(0.2, 1.2)).clamp(0.0, 1.0) as f32;
        let alpha = (((t - c.shown_at.max(start)) / 0.15).min((end - t) / 0.35)).clamp(0.0, 1.0) as f32;
        if c.wall.project {
            // 刻み継ぎ: 語ごとの現れる・消える時刻は点が持つ (z = 刻み継ぎ, w = 行の頭からの秒)
            let alpha = ((end - t) / 0.35).clamp(0.0, 1.0) as f32;
            f.uniform.lyric = [1.0, alpha, 1.0, (t - start) as f32];
        } else {
            f.uniform.lyric = [reveal, alpha, 0.0, 0.0];
            let (dm, s) = CityPlan::lyric_motion(&c.wall, c.eye0, plan.eye_at(geo, t, size, motion), t - c.shown_at);
            let pv = c.wall.center();
            f.uniform.lyric_move = [dm[0], dm[1], dm[2], s];
            f.uniform.lyric_pivot = [pv[0], pv[1], pv[2], 0.0];
        }
    }

}

#[derive(Clone, Debug)]
pub struct CityLyric {
    /// 行とカットの組から作る識別子
    pub key: u64,
    pub text: String,
    pub wall: LyricWall,
    /// この壁に刻んだ時刻 (置き場所が遅れて見つかったときは、ここから浮かび上がる)
    pub shown_at: f64,
    /// 刻んだときのカメラの位置 (ここからの動きに合わせて、歌詞を少し動かす)
    pub eye0: [f32; 3],
    /// 刻み継ぎ (ビルの谷間など、壁や空中に置ける所が無いとき): 単語ごとの刻む時刻とカメラ
    pub relay: Vec<RelayWord>,
}

/// 刻み継ぐ歌詞の 1 語。歌う時刻の少し後のカメラから前方の壁・路面へ刻む (刻んだ文字はその場に残る)。
/// 歌う少し前に前方に現れ、近づくにつれて形がそろい、歌う時刻のすぐ後に正しく読め、そのあと後ろへ流れ去る
#[derive(Clone, Debug)]
pub struct RelayWord {
    pub text: String,
    /// 現れる時刻と消える時刻 (行の頭からの秒)
    pub t0: f32,
    pub t1: f32,
    /// 刻むカメラと、その前の仮の面
    pub cam: ProjCam,
    pub panel: LyricWall,
    /// 語の最初の刻み (字を読む順に流れるように出す)。刻み直しは前の刻みと重ねて入れ替える
    pub sweep: bool,
}

/// 行を刻み継ぐ単位に分ける: (文字, 歌い出しの時刻)。単語の時刻 (拡張 LRC) があればそれを使い、
/// 無ければ空白で区切って文字数で行の 9 割に割り振る。空白の無い長い行 (日本語など) は 5 文字ほどずつ
pub(super) fn relay_chunks(ln: &lucid_core::lyrics::LyricLine, start: f64, end: f64) -> Vec<(String, f64)> {
    let words: Vec<(String, f64)> = ln.words.iter().filter(|w| !w.text.trim().is_empty()).map(|w| (w.text.trim().to_string(), w.t)).collect();
    if words.len() > 1 {
        let mut out: Vec<(String, f64)> = Vec::new();
        for (w, t) in words {
            match out.last_mut() {
                Some(l) if l.0.chars().count() < 3 || w.chars().count() < 3 => {
                    join_word(&mut l.0, &w);
                }
                _ => out.push((w, t)),
            }
        }
        return out;
    }
    let mut parts: Vec<String> = ln.text.split_whitespace().map(str::to_string).collect();
    // 空白の無い長い語 (日本語など) は、意味の切れ目らしい所で 3〜7 文字ずつに分ける
    parts = parts.into_iter().flat_map(|p| split_phrase(&p)).collect();
    // 2 文字以下の語 ("UP" など) は隣の語とまとめる (短い語だけが奥で小さく見えないように)
    let mut merged: Vec<String> = Vec::new();
    for p in parts {
        match merged.last_mut() {
            Some(l) if l.chars().count() < 3 || p.chars().count() < 3 => {
                join_word(l, &p);
            }
            _ => merged.push(p),
        }
    }
    let parts = merged;
    let total: usize = parts.iter().map(|p| p.chars().count().max(1)).sum::<usize>().max(1);
    let span = (end - start) * 0.9;
    let mut acc = 0usize;
    parts
        .into_iter()
        .map(|p| {
            let t = start + span * acc as f64 / total as f64;
            acc += p.chars().count().max(1);
            (p, t)
        })
        .collect()
}

pub(super) fn add3(a: [f32; 3], d: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] + d[0] * k, a[1] + d[1] * k, a[2] + d[2] * k]
}

/// 空白の無い 7 文字を超える語を、3〜7 文字ずつに分ける。切れ目は句読点の後、助詞などのひらがなの後で
/// 漢字・カタカナが始まる所を選び、漢字どうし・カタカナどうしの間や、小さい字・長音の前では切らない
pub(super) fn split_phrase(p: &str) -> Vec<String> {
    let cs: Vec<char> = p.chars().collect();
    if cs.len() <= 7 {
        return vec![p.to_string()];
    }
    let hira = |c: char| ('\u{3041}'..='\u{309F}').contains(&c);
    let kata = |c: char| ('\u{30A0}'..='\u{30FF}').contains(&c);
    let kanji = |c: char| ('\u{4E00}'..='\u{9FFF}').contains(&c) || c == '々';
    let score = |i: usize| -> i32 {
        let (a, b) = (cs[i - 1], cs[i]);
        if "ゃゅょぁぃぅぇぉっャュョァィゥェォッー、。！？!?".contains(b) {
            return -100;
        }
        if "、。！？!?…".contains(a) {
            return 4;
        }
        if hira(a) && (kanji(b) || kata(b)) {
            return 3;
        }
        if "をにがはでとへのもや".contains(a) && hira(b) {
            return 1;
        }
        if kanji(a) && kanji(b) || kata(a) && kata(b) {
            return -50;
        }
        0
    };
    let mut out = Vec::new();
    let mut s = 0;
    while cs.len() - s > 7 {
        let hi = (s + 7).min(cs.len() - 3);
        let lo = (s + 3).min(hi);
        let cut = (lo..=hi).max_by_key(|&i| score(i) * 10 - (i as i32 - (s as i32 + 5)).abs()).unwrap_or(hi);
        out.push(cs[s..cut].iter().collect());
        s = cut;
    }
    out.push(cs[s..].iter().collect());
    out
}

/// 短い語を隣の語につなぐ。英字どうしは空白をはさみ、日本語などはそのままつなぐ
pub(super) fn join_word(a: &mut String, b: &str) {
    if a.chars().last().is_some_and(|c| c.is_ascii_alphanumeric()) && b.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) {
        a.push(' ');
    }
    a.push_str(b);
}

/// 同じ語を刻み直す間隔 (秒)。測定 (谷間の高速ルート 7 語) で 1 語の読める時間が平均 1.6 秒・最短 0.7 秒
pub(super) const RELAY_STEP: f64 = 0.35;

/// 刻み継ぐ語の仮の面。短い語は面を縦に広げ、文字が面の横幅を使い切れるようにする (奥で小さくならない)。
/// 日本語などは縦書きにして画面の真ん中に縦長に置く (谷間の奥の縦長のビルの正面に、縦看板のように刻まれる)
pub(super) fn relay_panel(cam: &ProjCam, aspect: f32, text: &str) -> LyricWall {
    let mut w = cam.panel(aspect);
    let c = w.center();
    let wide = text.chars().filter(|c| !c.is_whitespace() && !c.is_ascii()).count();
    // 縦書きは見下ろしすぎていないときだけ (真上から見ると縦の看板は細長くつぶれる)
    if wide * 2 >= text.chars().filter(|c| !c.is_whitespace()).count().max(1) && cam.fwd[1] > -0.45 {
        // 縦書き: 地平線 (画面の真ん中) から上の、画面の高さの 4 割強に収める。1 字は画面の高さの 16% まで
        let n = text.chars().filter(|c| !c.is_whitespace()).count().max(1) as f32;
        let screen_h = w.width * 2.0 / aspect.max(0.1);
        let ch = (screen_h * 0.42 / n / 1.08).min(screen_h * 0.16);
        w.width = ch * 1.1;
        w.height = ch * 1.08 * n;
        w.vertical = true;
        // 字の下端を地平線の少し上に (谷間の奥のビルの正面に当たり、地面に埋もれない)
        let lift = w.height * 0.5 + screen_h * 0.02;
        let c = add3(c, w.up, lift);
        w.origin = std::array::from_fn(|a| c[a] - w.right[a] * w.width * 0.5 - w.up[a] * w.height * 0.5);
        return w;
    } else {
        let n = text.chars().map(|c| if c.is_ascii() { 1.0 } else { 1.6 }).sum::<f32>().max(1.0);
        w.height = (w.width * 1.2 / n).clamp(w.height, w.width * 0.5);
    }
    w.origin = std::array::from_fn(|a| c[a] - w.right[a] * w.width * 0.5 - w.up[a] * w.height * 0.5);
    w
}


#[cfg(test)]
mod relay_tests {
    use super::split_phrase;

    /// 日本語の長い語は意味の切れ目で分ける (漢字の途中や小さい字の前で切らない)
    #[test]
    fn split_phrase_at_natural_breaks() {
        assert_eq!(split_phrase("夜明けまで走り続けて"), ["夜明けまで", "走り続けて"]);
        assert_eq!(split_phrase("光の街を越えていく"), ["光の街を", "越えていく"]);
        assert_eq!(split_phrase("ネオンの海へ"), ["ネオンの海へ"]);
        for p in split_phrase("もっと高く遠くへ行こうよ") {
            assert!((3..=7).contains(&p.chars().count()), "{p}");
        }
    }
}
