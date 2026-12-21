//! 情景スロット (場所・時刻・天気) の投票と、曲のシーン切り替えイベント。

use super::*;

/// 情景スロット: 場所 (要件書 5.2 の Location)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Location {
    City,
    Sea,
    Sky,
    Forest,
    Mountain,
}

/// 情景スロット: 時間帯 (Time of Day)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeOfDay {
    Dawn,
    Day,
    Dusk,
    Night,
}

/// 情景スロット: 天気 (Weather)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weather {
    Clear,
    Rain,
    Snow,
    Fog,
    Storm,
    Wind,
}

/// 区間の情景スロット (歌詞に出てきた順で最も多いもの)。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneSlots {
    pub location: Option<Location>,
    pub time: Option<TimeOfDay>,
    pub weather: Option<Weather>,
}

#[derive(Clone, Copy)]
pub(super) enum Slot {
    L(Location),
    T(TimeOfDay),
    W(Weather),
}

/// 情景スロットの辞書。日本語は部分一致、英語は単語の頭で一致させる。
#[rustfmt::skip]
pub(super) const SLOT_WORDS: &[(&str, Slot)] = {
    use Location as L_;
    use Slot::*;
    use TimeOfDay as T_;
    use Weather as W_;
    &[
        // 場所
        ("街", L(L_::City)), ("都会", L(L_::City)), ("都市", L(L_::City)), ("ビル", L(L_::City)), ("交差点", L(L_::City)),
        ("駅", L(L_::City)), ("路地", L(L_::City)), ("ネオン", L(L_::City)), ("東京", L(L_::City)), ("歩道", L(L_::City)),
        ("city", L(L_::City)), ("street", L(L_::City)), ("town", L(L_::City)), ("neon", L(L_::City)), ("downtown", L(L_::City)),
        ("海", L(L_::Sea)), ("波", L(L_::Sea)), ("深海", L(L_::Sea)), ("水底", L(L_::Sea)), ("潮", L(L_::Sea)), ("溺", L(L_::Sea)),
        ("泳", L(L_::Sea)), ("沈", L(L_::Sea)), ("ocean", L(L_::Sea)), ("sea", L(L_::Sea)), ("wave", L(L_::Sea)),
        ("underwater", L(L_::Sea)), ("drown", L(L_::Sea)), ("deep", L(L_::Sea)), ("tide", L(L_::Sea)),
        ("空", L(L_::Sky)), ("宇宙", L(L_::Sky)), ("銀河", L(L_::Sky)), ("天", L(L_::Sky)),
        ("sky", L(L_::Sky)), ("galaxy", L(L_::Sky)), ("universe", L(L_::Sky)), ("heaven", L(L_::Sky)),
        ("森", L(L_::Forest)), ("林", L(L_::Forest)), ("木漏れ日", L(L_::Forest)), ("木々", L(L_::Forest)), ("葉", L(L_::Forest)),
        ("緑", L(L_::Forest)), ("草", L(L_::Forest)), ("蛍", L(L_::Forest)), ("樹", L(L_::Forest)),
        ("forest", L(L_::Forest)), ("woods", L(L_::Forest)), ("tree", L(L_::Forest)), ("leaf", L(L_::Forest)),
        ("leaves", L(L_::Forest)), ("green", L(L_::Forest)), ("firefl", L(L_::Forest)),
        ("山", L(L_::Mountain)), ("峰", L(L_::Mountain)), ("丘", L(L_::Mountain)), ("頂", L(L_::Mountain)), ("雲海", L(L_::Mountain)),
        ("崖", L(L_::Mountain)), ("mountain", L(L_::Mountain)), ("peak", L(L_::Mountain)), ("hill", L(L_::Mountain)),
        ("summit", L(L_::Mountain)), ("cliff", L(L_::Mountain)), ("valley", L(L_::Mountain)),
        // 時間帯
        ("朝", T(T_::Dawn)), ("夜明け", T(T_::Dawn)), ("朝焼け", T(T_::Dawn)), ("暁", T(T_::Dawn)), ("日の出", T(T_::Dawn)),
        ("dawn", T(T_::Dawn)), ("morning", T(T_::Dawn)), ("sunrise", T(T_::Dawn)), ("daybreak", T(T_::Dawn)),
        ("昼", T(T_::Day)), ("真昼", T(T_::Day)), ("青空", T(T_::Day)), ("日差し", T(T_::Day)), ("陽だまり", T(T_::Day)),
        ("noon", T(T_::Day)), ("daylight", T(T_::Day)), ("sunshine", T(T_::Day)), ("afternoon", T(T_::Day)),
        ("夕", T(T_::Dusk)), ("黄昏", T(T_::Dusk)), ("たそがれ", T(T_::Dusk)), ("茜", T(T_::Dusk)), ("夕焼け", T(T_::Dusk)),
        ("夕暮れ", T(T_::Dusk)), ("日暮れ", T(T_::Dusk)), ("sunset", T(T_::Dusk)), ("dusk", T(T_::Dusk)),
        ("twilight", T(T_::Dusk)), ("evening", T(T_::Dusk)),
        ("夜", T(T_::Night)), ("深夜", T(T_::Night)), ("真夜中", T(T_::Night)), ("今夜", T(T_::Night)), ("闇", T(T_::Night)),
        ("night", T(T_::Night)), ("midnight", T(T_::Night)), ("tonight", T(T_::Night)), ("dark", T(T_::Night)),
        // 天気
        ("晴", W(W_::Clear)), ("快晴", W(W_::Clear)), ("clear", W(W_::Clear)), ("sunny", W(W_::Clear)),
        ("雨", W(W_::Rain)), ("rain", W(W_::Rain)), ("drizzle", W(W_::Rain)),
        ("雪", W(W_::Snow)), ("snow", W(W_::Snow)), ("blizzard", W(W_::Snow)),
        ("霧", W(W_::Fog)), ("靄", W(W_::Fog)), ("もや", W(W_::Fog)), ("霞", W(W_::Fog)), ("fog", W(W_::Fog)), ("mist", W(W_::Fog)), ("haze", W(W_::Fog)),
        ("嵐", W(W_::Storm)), ("雷", W(W_::Storm)), ("稲妻", W(W_::Storm)), ("storm", W(W_::Storm)), ("thunder", W(W_::Storm)), ("lightning", W(W_::Storm)),
        ("風", W(W_::Wind)), ("wind", W(W_::Wind)), ("breeze", W(W_::Wind)),
    ]
};

pub(super) fn slot_hits(text: &str) -> Vec<Slot> {
    let lower = text.to_lowercase();
    let mut out = Vec::new();
    for (w, s) in SLOT_WORDS {
        if w.is_ascii() {
            // 英単語は語の頭で一致 ("rain" は "rainy" に一致、"train" には一致しない)
            let hit = lower.match_indices(w).any(|(i, _)| i == 0 || !lower.as_bytes()[i - 1].is_ascii_alphabetic());
            if hit {
                out.push(*s);
            }
        } else if text.contains(w) {
            out.push(*s);
        }
    }
    out
}

pub(super) fn location_votes(l: Location) -> [f32; N] {
    match l {
        Location::City => [1.0, 0.0, 0.0, 0.0, 0.0, 0.1, 0.45, 0.1],
        Location::Sea => [0.0, 1.0, 0.0, 0.0, 0.0, 0.2, 0.0, 0.0],
        Location::Sky => [0.0, 0.0, 0.6, 0.0, 0.2, 0.25, 0.05, 0.05],
        Location::Forest => [0.0, 0.0, 0.0, 1.0, 0.15, 0.0, 0.0, 0.0],
        Location::Mountain => [0.0, 0.0, 0.1, 0.15, 1.0, 0.1, 0.0, 0.0],
    }
}

pub(super) fn time_votes(t: TimeOfDay) -> [f32; N] {
    match t {
        TimeOfDay::Dawn => [0.0, 0.0, 0.0, 0.2, 0.6, 0.35, 0.0, 0.0],
        TimeOfDay::Day => [0.0, 0.1, 0.0, 0.45, 0.4, 0.0, 0.05, 0.0],
        TimeOfDay::Dusk => [0.1, 0.0, 0.0, 0.0, 0.1, 1.0, 0.0, 0.0],
        TimeOfDay::Night => [0.35, 0.05, 0.55, 0.05, 0.0, 0.0, 0.2, 0.05],
    }
}

pub(super) fn weather_votes(w: Weather) -> [f32; N] {
    match w {
        Weather::Clear => [0.0, 0.0, 0.25, 0.1, 0.3, 0.25, 0.0, 0.0],
        Weather::Rain => [0.9, 0.1, 0.0, 0.15, 0.0, 0.0, 0.05, 0.0],
        Weather::Snow => [0.15, 0.0, 0.3, 0.05, 0.55, 0.0, 0.0, 0.0],
        Weather::Fog => [0.15, 0.2, 0.0, 0.4, 0.3, 0.0, 0.05, 0.0],
        Weather::Storm => [0.5, 0.1, 0.0, 0.0, 0.1, 0.0, 0.15, 0.35],
        Weather::Wind => [0.05, 0.0, 0.1, 0.25, 0.35, 0.1, 0.0, 0.0],
    }
}

/// モチーフがどのシーンをどれだけ指すか ([`SceneId::ALL`] の並び)。
pub(super) fn motif_votes(m: Motif) -> [f32; N] {
    //                       rain  ocean night forest mount sunset scan abstract
    match m {
        Motif::Rain => [1.0, 0.15, 0.0, 0.15, 0.0, 0.0, 0.05, 0.0],
        Motif::City => [1.0, 0.0, 0.15, 0.0, 0.0, 0.1, 0.55, 0.1],
        Motif::Tears => [0.55, 0.35, 0.1, 0.0, 0.0, 0.15, 0.0, 0.0],
        Motif::Night => [0.45, 0.0, 0.6, 0.05, 0.0, 0.0, 0.2, 0.0],
        Motif::Star => [0.0, 0.0, 1.0, 0.0, 0.1, 0.0, 0.0, 0.0],
        Motif::Moon => [0.05, 0.1, 0.9, 0.05, 0.1, 0.0, 0.0, 0.0],
        Motif::Dream => [0.0, 0.45, 0.5, 0.2, 0.0, 0.1, 0.0, 0.1],
        Motif::Snow => [0.15, 0.0, 0.5, 0.05, 0.6, 0.0, 0.0, 0.0],
        Motif::World => [0.0, 0.1, 0.45, 0.0, 0.4, 0.1, 0.3, 0.25],
        Motif::Sea => [0.0, 1.0, 0.1, 0.0, 0.0, 0.25, 0.0, 0.0],
        Motif::Mirror => [0.2, 0.45, 0.1, 0.0, 0.0, 0.0, 0.15, 0.2],
        Motif::Wind => [0.1, 0.1, 0.2, 0.35, 0.5, 0.1, 0.0, 0.0],
        Motif::Flower => [0.0, 0.1, 0.15, 0.7, 0.05, 0.25, 0.0, 0.0],
        Motif::Heart => [0.15, 0.1, 0.15, 0.1, 0.0, 0.35, 0.0, 0.05],
        Motif::Sun => [0.0, 0.1, 0.0, 0.2, 0.4, 0.8, 0.0, 0.1],
        Motif::Fire => [0.15, 0.0, 0.05, 0.0, 0.0, 0.45, 0.1, 0.4],
        Motif::Cyber => [0.35, 0.0, 0.0, 0.0, 0.0, 0.0, 0.65, 0.85],
        Motif::Blade => [0.1, 0.0, 0.0, 0.0, 0.1, 0.0, 0.35, 0.8],
    }
}

/// 音の特徴から見たシーンの事前の合い具合。歌詞が無い曲でも曲ごとに違うシーンになるように。
pub(super) fn music_prior(music: &MusicFeatures) -> [f32; N] {
    let s = &music.summary;
    let env = &music.envelope;
    let avg = |v: &[u8]| if v.is_empty() { 0.5 } else { v.iter().map(|&x| x as f32).sum::<f32>() / v.len() as f32 / 255.0 };
    let energy = avg(&env.energy);
    let bright = avg(&env.brightness);
    let tempo = if music.bpm > 0.0 { ((music.bpm - 70.0) / 100.0).clamp(0.0, 1.0) } else { 0.3 };
    let arousal = (0.45 * energy + 0.3 * tempo + 0.25 * s.percussiveness).clamp(0.0, 1.0);
    let minor = (music.key.mode == Mode::Minor) as u8 as f32;
    let major = 1.0 - minor;
    let mid_tempo = 1.0 - ((tempo - 0.45).abs() * 2.2).min(1.0);
    let slow = 1.0 - tempo;
    [
        // 雨の都市: 短調・中くらいのテンポ・歌もの・ほどよいリズム
        0.22 * minor + 0.18 * mid_tempo + 0.15 * s.vocal_presence + 0.12 * s.percussiveness + 0.08 * s.noisiness,
        // 深海: 穏やか・打楽器が少ない・こもった音色・持続音
        0.3 * (1.0 - arousal) + 0.2 * (1.0 - s.percussiveness) + 0.15 * (1.0 - bright) + 0.08 * s.harmonic_complexity,
        // 星空: 明るい音色・ノイズが少ない・広いダイナミクス・ゆったり
        0.12 * major + 0.2 * bright + 0.12 * (1.0 - s.noisiness) + 0.12 * s.dynamic_range + 0.12 * slow,
        // 森林: アコースティック (歪みが少ない)・打楽器が控えめ・長調寄り
        0.25 * (1.0 - s.noisiness) + 0.15 * (1.0 - s.percussiveness) + 0.12 * major + 0.1 * mid_tempo,
        // 山岳: 壮大 (ダイナミクスが広い・和声が豊か・盛り上がる)
        0.25 * s.dynamic_range + 0.18 * s.harmonic_complexity + 0.12 * energy + 0.08 * major,
        // 夕景: 長調・中速・歌もの・温かい音色 (明るすぎない)
        0.2 * major + 0.15 * mid_tempo + 0.12 * s.vocal_presence + 0.12 * (1.0 - (bright - 0.5).abs() * 2.0),
        // スキャン都市: 張り詰めた短調・速めで打ち込み寄り・歌が前に出すぎない
        0.16 * minor * tempo + 0.16 * (s.percussiveness * tempo).sqrt() + 0.1 * (1.0 - s.vocal_presence) + 0.08 * s.noisiness - 0.1 * slow * major,
        // 抽象空間: 激しく・打楽器と歪みが強い (EDM・ロック) ときだけ
        0.32 * (arousal * s.percussiveness).sqrt() * s.noisiness.max(0.2) + 0.12 * (arousal - 0.6).max(0.0),
    ]
}

/// 曲ごとの小さな揺らぎ (似た曲でも全部同じにならないように)。曲名から決まるので毎回同じ。
pub(super) fn track_jitter(seed: u32) -> [f32; N] {
    let mut x = seed | 1;
    let mut out = [0.0; N];
    for o in out.iter_mut().take(N - 1) {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *o = ((x >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.12;
    }
    out
}

/// シーン選択の材料になった票 (デバッグ表示・テスト用)。
#[derive(Debug, Clone, Copy, Default)]
pub struct SceneVotes(pub [f32; N]);

impl SceneVotes {
    pub fn best(&self) -> (SceneId, f32) {
        let i = (0..N).max_by(|&i, &j| self.0[i].total_cmp(&self.0[j])).unwrap_or(0);
        (SceneId::ALL[i], self.0[i])
    }
}

pub(super) fn add_votes(v: &mut [f32; N], x: [f32; N], w: f32) {
    for (a, b) in v.iter_mut().zip(x) {
        *a += b * w;
    }
}

pub(super) fn most<T: Copy + PartialEq>(items: &[(T, f32)]) -> Option<T> {
    let mut acc: Vec<(T, f32)> = Vec::new();
    for &(x, w) in items {
        match acc.iter_mut().find(|a| a.0 == x) {
            Some(a) => a.1 += w,
            None => acc.push((x, w)),
        }
    }
    acc.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|a| a.0)
}

/// 区間 1 つ分の材料 (歌詞の行から集めたもの)。
pub(super) struct SectionInfo {
    votes: [f32; N],
    llm: Option<SceneId>,
    emotion: EmotionVector,
    motifs: Vec<Motif>,
    slots: SceneSlots,
    lyric_weight: f32,
}

/// 1 行分のシーン票 (モチーフ + 情景スロット)。
pub(super) fn line_votes(motifs: &[Motif], slots: &[Slot], w: f32) -> [f32; N] {
    let mut v = [0.0; N];
    for (k, &m) in motifs.iter().enumerate() {
        add_votes(&mut v, motif_votes(m), w / (1.0 + 0.5 * k as f32));
    }
    for s in slots {
        let x = match *s {
            Slot::L(l) => location_votes(l),
            Slot::T(t) => time_votes(t),
            Slot::W(x) => weather_votes(x),
        };
        add_votes(&mut v, x, 0.8 * w);
    }
    v
}

pub(super) fn gather(music: &MusicFeatures, lyrics: Option<&LyricsAnalysis>, sec: &Section) -> SectionInfo {
    let mut votes = [0.0f32; N];
    let mut llm_votes = [0.0f32; N];
    let mut emo = EmotionVector::default();
    let mut emo_w = 0.0;
    let mut motifs: Vec<Motif> = Vec::new();
    let (mut locs, mut times, mut weathers) = (Vec::new(), Vec::new(), Vec::new());
    let mut lyric_weight = 0.0;
    if let Some(l) = lyrics {
        for line in l.lines.iter().filter(|x| x.start < sec.end && x.end > sec.start) {
            let w = 0.6 + 0.4 * line.intensity;
            let slots = slot_hits(&line.text);
            for s in &slots {
                match *s {
                    Slot::L(x) => locs.push((x, w)),
                    Slot::T(x) => times.push((x, w)),
                    Slot::W(x) => weathers.push((x, w)),
                }
            }
            add_votes(&mut votes, line_votes(&line.motifs, &slots, w), 1.0);
            for &m in &line.motifs {
                if !motifs.contains(&m) {
                    motifs.push(m);
                }
            }
            if let Some(s) = line.scene {
                llm_votes[s.idx()] += w;
            }
            let e = line_emotion(line.emotion, line.mood.valence, line.mood.arousal, &line.motifs, &line.actions, line.intensity);
            emo.add(&e, w);
            emo_w += w;
            lyric_weight += w;
        }
    }
    let music_e = music_emotion(music, Some(sec));
    let emotion = if emo_w > 0.0 {
        let mut e = emo.scaled(1.0 / emo_w);
        e.add(&music_e, 0.35);
        e.scaled(1.0 / 1.35)
    } else {
        music_e
    };
    let llm_total: f32 = llm_votes.iter().sum();
    let llm = (llm_total > 0.0)
        .then(|| (0..N).max_by(|&i, &j| llm_votes[i].total_cmp(&llm_votes[j])).map(|i| SceneId::ALL[i]))
        .flatten()
        .filter(|s| llm_votes[s.idx()] >= 0.5 * llm_total);
    let slots = SceneSlots { location: most(&locs), time: most(&times), weather: most(&weathers) };
    mask_manual_only(&mut votes);
    let llm = llm.filter(|s| s.auto_selectable());
    SectionInfo { votes, llm, emotion, motifs, slots, lyric_weight }
}

/// 曲全体のシーン票 (ホームシーンを決める)。
pub fn song_votes(music: &MusicFeatures, lyrics: Option<&LyricsAnalysis>, seed: u32) -> SceneVotes {
    let prior = music_prior(music);
    let jitter = track_jitter(seed);
    let mut v = [0.0f32; N];
    for i in 0..N {
        v[i] = prior[i] + jitter[i];
    }
    if let Some(l) = lyrics {
        // 歌詞の情景 (モチーフ + スロット) は、音の事前分布より強く効かせる。
        // 行数で割って、長い曲ほど票が膨らむのを防ぐ
        let mut lv = [0.0f32; N];
        let mut llm = [0.0f32; N];
        for line in &l.lines {
            add_votes(&mut lv, line_votes(&line.motifs, &slot_hits(&line.text), 1.0), 1.0);
            if let Some(s) = line.scene {
                llm[s.idx()] += 1.0;
            }
        }
        let n = l.lines.len().max(1) as f32;
        let lsum: f32 = lv.iter().sum();
        if lsum > 0.0 {
            // 情景語が多い曲ほど歌詞を信じる (0.6..1.6)
            let k = (0.6 + lsum / n * 2.0).min(1.6);
            add_votes(&mut v, lv.map(|x| x / lsum), k);
        }
        for (m, w) in l.motifs.iter().take(5) {
            add_votes(&mut v, motif_votes(*m), 0.25 * w);
        }
        let total: f32 = llm.iter().sum();
        if total > 0.0 {
            add_votes(&mut v, llm.map(|x| x / total), 0.9);
        }
    }
    mask_manual_only(&mut v);
    SceneVotes(v)
}

/// 自動では選ばない情景 (スキャン都市) の票を消す。
pub(super) fn mask_manual_only(v: &mut [f32; N]) {
    for s in SceneId::ALL.into_iter().filter(|s| !s.auto_selectable()) {
        v[s.idx()] = -1e6;
    }
}

/// 感情の転換点 (要件書 5.3): 隣り合う行の感情ベクトルが大きく変わる所で、長い区間を 2 つに分ける。
/// 分けた後半は別のイベントになり、情景かパラメータが切り替わる候補になる。
pub fn split_at_turning_points(sections: Vec<Section>, lyrics: Option<&LyricsAnalysis>) -> Vec<Section> {
    let Some(l) = lyrics else { return sections };
    let emo: Vec<(f64, EmotionVector)> = l
        .lines
        .iter()
        .map(|x| (x.start, line_emotion(x.emotion, x.mood.valence, x.mood.arousal, &x.motifs, &x.actions, x.intensity)))
        .collect();
    let mut out = Vec::with_capacity(sections.len());
    for sec in sections {
        if sec.end - sec.start < 16.0 {
            out.push(sec);
            continue;
        }
        let best = emo
            .windows(2)
            .filter(|w| w[1].0 > sec.start + 6.0 && w[1].0 < sec.end - 6.0)
            .map(|w| (w[1].0, w[0].1.distance(&w[1].1)))
            .filter(|&(_, d)| d > 0.6)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        match best {
            Some((t, _)) => {
                out.push(Section { end: t, ..sec.clone() });
                out.push(Section { start: t, ..sec });
            }
            None => out.push(sec),
        }
    }
    out
}

/// Visual Score のシーンイベント列を作る (時刻順・隙間なし)。
pub fn scene_events(music: &MusicFeatures, lyrics: Option<&LyricsAnalysis>, seed: u32) -> Vec<SceneEvent> {
    let duration = music.duration.max(0.1);
    let sections: Vec<Section> = if music.sections.is_empty() {
        vec![Section { start: 0.0, end: duration, label: "A".into(), kind: SectionKind::Verse, energy: 0.5, confidence: 1.0 }]
    } else {
        music.sections.clone()
    };
    let sections = split_at_turning_points(sections, lyrics);
    let song = song_votes(music, lyrics, seed);
    let (home, home_score) = song.best();
    let second = {
        let mut v = song.0;
        v[home.idx()] = f32::MIN;
        SceneVotes(v).best().1
    };
    let song_conf = (0.45 + (home_score - second) * 1.5).clamp(0.3, 0.95);
    let has_llm = lyrics.is_some_and(|l| l.lines.iter().any(|x| x.scene.is_some()));

    let (ring_home, ring_peak) = ring_for_song(music, home, seed);
    let foreground = foreground_for_song(lyrics, music, seed);
    let mut out: Vec<SceneEvent> = Vec::new();
    let mut prev_emotion: Option<EmotionVector> = None;
    for (si, sec) in sections.iter().enumerate() {
        let info = gather(music, lyrics, sec);
        let len = (sec.end - sec.start) as f32;
        // 区間の歌詞がはっきり別の情景を指すときだけホームから離れる (短い区間では離れない)
        let mut scene = home;
        let mut source = if has_llm { EventSource::Llm } else { EventSource::Rule };
        let mut conf = song_conf;
        if let Some(s) = info.llm {
            if len >= 6.0 {
                scene = s;
                source = EventSource::Llm;
                conf = 0.8;
            }
        } else if info.lyric_weight > 0.0 && len >= 8.0 {
            let local = SceneVotes(info.votes).best();
            let home_local = info.votes[home.idx()];
            if local.0 != home && local.1 >= 1.2 && local.1 > home_local + 0.9 {
                scene = local.0;
                source = EventSource::Rule;
                conf = (0.4 + 0.15 * (local.1 - home_local)).clamp(0.4, 0.85);
            }
        }

        let e = info.emotion;
        let energy = sec.energy;
        let kind = sec.staged_kind();
        let climax = kind.is_peak();
        let quiet = matches!(kind, SectionKind::Break | SectionKind::Intro | SectionKind::Outro);
        let has = |m: Motif| info.motifs.contains(&m);
        let environment = match scene {
            SceneId::RainyCity => SceneEnv {
                density: 0.3 + 0.35 * e.sadness + 0.3 * energy + if has(Motif::Rain) { 0.2 } else { 0.0 } - if quiet { 0.15 } else { 0.0 },
                fog: 0.25 + 0.35 * e.nostalgia + 0.2 * e.calm,
                light: 0.35 + 0.4 * energy + 0.2 * e.joy + 0.15 * e.love,
                motion: 0.2 + 0.35 * e.tension + 0.3 * energy,
            },
            SceneId::DeepOcean => SceneEnv {
                density: 0.35 + 0.3 * e.nostalgia + 0.25 * energy,
                fog: 0.3 + 0.3 * e.sadness + 0.2 * (1.0 - energy),
                light: 0.3 + 0.35 * e.hope + 0.3 * energy + if climax { 0.15 } else { 0.0 },
                motion: 0.15 + 0.3 * e.tension + 0.25 * energy,
            },
            SceneId::NightSky => SceneEnv {
                density: 0.45 + 0.3 * e.hope + 0.2 * energy,
                fog: 0.15 + 0.35 * e.sadness + 0.2 * e.nostalgia - if climax { 0.1 } else { 0.0 },
                light: 0.3 + 0.35 * energy + 0.25 * e.love + 0.2 * e.hope,
                motion: 0.15 + 0.25 * energy + 0.2 * e.tension,
            },
            SceneId::Forest => SceneEnv {
                density: 0.35 + 0.3 * e.calm + 0.2 * e.love + 0.15 * energy,
                fog: 0.25 + 0.35 * e.nostalgia + 0.2 * e.sadness + if info.slots.weather == Some(Weather::Fog) { 0.2 } else { 0.0 },
                light: 0.3 + 0.35 * e.hope + 0.25 * e.joy + 0.2 * energy,
                motion: 0.15 + 0.3 * energy + 0.2 * e.tension + if info.slots.weather == Some(Weather::Wind) { 0.2 } else { 0.0 },
            },
            SceneId::Mountain => SceneEnv {
                density: 0.3 + 0.3 * energy + if info.slots.weather == Some(Weather::Snow) || has(Motif::Snow) { 0.35 } else { 0.0 },
                fog: 0.3 + 0.3 * e.calm + 0.2 * e.nostalgia,
                light: 0.3 + 0.35 * e.hope + 0.3 * energy + if climax { 0.15 } else { 0.0 },
                motion: 0.15 + 0.35 * energy + 0.2 * e.tension,
            },
            SceneId::Sunset => SceneEnv {
                density: 0.3 + 0.25 * e.nostalgia + 0.2 * e.sadness,
                fog: 0.2 + 0.3 * e.nostalgia + 0.15 * e.calm,
                light: 0.35 + 0.3 * e.love + 0.2 * e.joy + 0.25 * energy,
                motion: 0.1 + 0.25 * energy + 0.15 * e.tension,
            },
            SceneId::ScanCity => SceneEnv {
                // density = 街の密度, fog = 遠景の霞, light = 走査光の強さ, motion = 走査の速さ
                density: 0.45 + 0.3 * energy + 0.15 * e.tension,
                fog: 0.2 + 0.3 * e.nostalgia + 0.2 * e.calm,
                light: 0.35 + 0.45 * energy + if climax { 0.15 } else { 0.0 },
                motion: 0.25 + 0.4 * energy + 0.25 * e.tension,
            },
            SceneId::AbstractVoid => SceneEnv { density: 0.3 + 0.5 * energy, fog: 0.2, light: 0.3 + 0.5 * energy, motion: 0.3 + 0.5 * e.tension },
        }
        .clamped();
        let camera = Camera {
            movement: match kind {
                SectionKind::Build => CameraMove::SlowForward,
                SectionKind::Climax | SectionKind::Chorus => CameraMove::Rise,
                SectionKind::Break | SectionKind::Intro | SectionKind::Outro => CameraMove::Still,
                SectionKind::Verse | SectionKind::Bridge => CameraMove::Drift,
            },
            intensity: (0.15 + 0.6 * energy).clamp(0.0, 1.0),
        };
        // サビでは抽象 (ワイヤー・グリッド) を強めて「一気に開放」、静かな区間は情景を主役に
        let abstract_mix = match scene {
            SceneId::AbstractVoid => 1.0,
            // 線画の都市が主役。抽象背景はうっすら残すだけ
            SceneId::ScanCity => (0.05 + 0.12 * energy + if climax { 0.08 } else { 0.0 }).clamp(0.04, 0.3),
            _ => (0.1 + 0.22 * energy + if climax { 0.15 } else { 0.0 } - if quiet { 0.05 } else { 0.0 }).clamp(0.06, 0.55),
        };
        let prev_scene = out.last().map(|p| p.scene);
        let turning = prev_emotion.is_some_and(|p| p.distance(&e) > 0.45);
        let transition = if prev_scene == Some(scene) {
            Transition { kind: TransitionKind::Parameter, duration: if turning { 2.5 } else { 4.0 } }
        } else {
            // 静かな区間への移行はゆっくり、山場への移行は短めに
            Transition { kind: TransitionKind::CrossFade, duration: if climax { 1.6 } else if quiet { 4.5 } else { 3.0 } }
        };
        prev_emotion = Some(e);
        out.push(SceneEvent {
            start: if si == 0 { 0.0 } else { sec.start },
            end: if si + 1 == sections.len() { duration.max(sec.end) } else { sec.end },
            scene,
            emotion: e,
            motifs: info.motifs,
            slots: info.slots,
            camera,
            environment,
            abstract_mix,
            transition,
            seed: seed.wrapping_add((scene as u32).wrapping_mul(0x9E37_79B9)),
            ring: if climax { ring_peak } else { ring_home },
            foreground,
            confidence: conf,
            source,
        });
    }
    out
}

/// 読み込んだイベント列を安全な値に直す (範囲外・NaN を丸め、時刻順にする)。
pub fn sanitize(events: &mut Vec<SceneEvent>) {
    events.retain(|e| e.start.is_finite() && e.end.is_finite() && e.end > e.start);
    events.sort_by(|a, b| a.start.total_cmp(&b.start));
    for e in events.iter_mut() {
        e.environment = e.environment.clamped();
        e.emotion = EmotionVector::from_array(e.emotion.to_array());
        e.abstract_mix = if e.abstract_mix.is_finite() { e.abstract_mix.clamp(0.0, 1.0) } else { 0.4 };
        e.camera.intensity = if e.camera.intensity.is_finite() { e.camera.intensity.clamp(0.0, 1.0) } else { 0.3 };
        e.transition.duration = if e.transition.duration.is_finite() { e.transition.duration.clamp(0.2, 10.0) } else { 3.0 };
        e.confidence = if e.confidence.is_finite() { e.confidence.clamp(0.0, 1.0) } else { 0.5 };
    }
}

/// 再生位置 t で見えているシーンの状態 (クロスフェード中は 2 つ)。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneMix {
    pub a: SceneId,
    pub b: SceneId,
    /// 0 = a だけ .. 1 = b だけ
    pub k: f32,
    pub env_a: SceneEnv,
    pub env_b: SceneEnv,
    pub seed_a: u32,
    pub seed_b: u32,
    pub abstract_mix: f32,
    pub camera: Camera,
    /// リング (a → b を k で)
    pub ring_a: RingStyle,
    pub ring_b: RingStyle,
    pub ring_k: f32,
    pub foreground: ForegroundStyle,
}

/// イベント列を時刻 t で評価する。境界の前後 `duration / 2` ずつを使って移り変わる。
pub fn mix_at(events: &[SceneEvent], t: f64) -> Option<SceneMix> {
    if events.is_empty() {
        return None;
    }
    let i = crate::score::index_at(events, t, |e| e.start).unwrap_or(0);
    let cur = &events[i];
    let smooth = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    // (from, to, k)
    let pair = if let Some(next) = events.get(i + 1).filter(|n| t > n.start - n.transition.duration as f64 * 0.5) {
        let d = next.transition.duration as f64;
        (cur, next, smooth(((t - (next.start - d * 0.5)) / d) as f32))
    } else if let Some(prev) = i.checked_sub(1).map(|p| &events[p]).filter(|_| t < cur.start + cur.transition.duration as f64 * 0.5) {
        let d = cur.transition.duration as f64;
        (prev, cur, smooth(((t - (cur.start - d * 0.5)) / d) as f32))
    } else {
        (cur, cur, 0.0)
    };
    let (a, b, k) = pair;
    let lerp = |x: f32, y: f32| x + (y - x) * k;
    if a.scene == b.scene {
        // 同じシーンならパラメータだけを補間して 1 つとして描く
        let env = a.environment.lerp(b.environment, k);
        return Some(SceneMix {
            a: a.scene,
            b: a.scene,
            k: 0.0,
            env_a: env,
            env_b: env,
            seed_a: a.seed,
            seed_b: a.seed,
            abstract_mix: lerp(a.abstract_mix, b.abstract_mix),
            camera: Camera { movement: if k < 0.5 { a.camera.movement } else { b.camera.movement }, intensity: lerp(a.camera.intensity, b.camera.intensity) },
            ring_a: a.ring,
            ring_b: b.ring,
            ring_k: if a.ring == b.ring { 0.0 } else { k },
            foreground: if k < 0.5 { a.foreground } else { b.foreground },
        });
    }
    Some(SceneMix {
        a: a.scene,
        b: b.scene,
        k,
        env_a: a.environment,
        env_b: b.environment,
        seed_a: a.seed,
        seed_b: b.seed,
        abstract_mix: lerp(a.abstract_mix, b.abstract_mix),
        camera: Camera { movement: if k < 0.5 { a.camera.movement } else { b.camera.movement }, intensity: lerp(a.camera.intensity, b.camera.intensity) },
            ring_a: a.ring,
            ring_b: b.ring,
            ring_k: if a.ring == b.ring { 0.0 } else { k },
            foreground: if k < 0.5 { a.foreground } else { b.foreground },
    })
}
