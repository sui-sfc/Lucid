//! 意味解析のテスト。

use super::*;
use crate::lyrics::{self, LyricsSource, lrc};
use crate::score::{Envelope, Key, MusicSummary};

fn features(minor: bool, bpm: f32, perc: f32, noisy: f32, bright: u8) -> MusicFeatures {
    let n = 600;
    let env = Envelope {
        fps: 10.0,
        energy: vec![120; n],
        low: vec![100; n],
        mid: vec![100; n],
        high: vec![100; n],
        brightness: vec![bright; n],
        onset: vec![50; n],
        sub_bass: vec![],
        percussive: vec![],
        vocal: vec![],
        noisiness: vec![],
        tension: vec![],
        pitch: vec![],
        snare: vec![],
        novelty: vec![],
    };
    let sec = |s: f64, e: f64, label: &str, kind, energy| Section { start: s, end: e, label: label.into(), kind, energy, confidence: 1.0 };
    MusicFeatures {
        duration: 60.0,
        bpm,
        tempo_confidence: 0.8,
        beats_per_bar: 4,
        key: Key { tonic: 0, mode: if minor { Mode::Minor } else { Mode::Major }, confidence: 0.8 },
        beats: vec![],
        onsets: vec![],
        chords: vec![],
        sections: vec![
            sec(0.0, 15.0, "A", SectionKind::Intro, 0.3),
            sec(15.0, 30.0, "B", SectionKind::Verse, 0.5),
            sec(30.0, 45.0, "C", SectionKind::Climax, 0.9),
            sec(45.0, 60.0, "B", SectionKind::Outro, 0.4),
        ],
        envelope: env,
        modulations: vec![],
        summary: MusicSummary { percussiveness: perc, noisiness: noisy, vocal_presence: 0.6, dynamic_range: 0.4, harmonic_complexity: 0.3, ..Default::default() },
    }
}

fn lyrics_of(text: &str) -> LyricsAnalysis {
    lyrics::analyze(LyricsSource::Synced { lines: lrc::parse(text).unwrap(), origin: "t.lrc".into() }, 60.0)
}

fn home(m: &MusicFeatures, l: Option<&LyricsAnalysis>) -> SceneId {
    let ev = scene_events(m, l, 42);
    // 曲の中で最も長く見えるシーン
    let mut best = (SceneId::AbstractVoid, 0.0);
    for s in SceneId::ALL {
        let d: f64 = ev.iter().filter(|e| e.scene == s).map(|e| e.end - e.start).sum();
        if d > best.1 {
            best = (s, d);
        }
    }
    best.0
}

#[test]
fn lyrics_pick_matching_scene() {
    let m = features(true, 100.0, 0.4, 0.3, 120);
    let rain = lyrics_of("[00:01.00]雨の街で君を待っている\n[00:16.00]濡れた交差点 ネオンが滲む\n[00:31.00]傘も差さずに走り出す夜\n[00:46.00]雨音だけが残る\n");
    assert_eq!(home(&m, Some(&rain)), SceneId::RainyCity);
    let sea = lyrics_of("[00:01.00]深い海の底へ沈んでいく\n[00:16.00]青い波に揺られて\n[00:31.00]ocean ocean deep blue sea\n[00:46.00]水底で眠る\n");
    assert_eq!(home(&m, Some(&sea)), SceneId::DeepOcean);
    let stars = lyrics_of("[00:01.00]満天の星を見上げて\n[00:16.00]流れ星に願いを\n[00:31.00]月と星座が輝く夜空\n[00:46.00]銀河の彼方へ\n");
    assert_eq!(home(&m, Some(&stars)), SceneId::NightSky);
    let forest = lyrics_of("[00:01.00]森の木々をぬける風\n[00:16.00]木漏れ日の中を歩く\n[00:31.00]緑の葉が揺れる\n[00:46.00]蛍が舞う森\n");
    assert_eq!(home(&m, Some(&forest)), SceneId::Forest);
    let mountain = lyrics_of("[00:01.00]山の頂を目指して\n[00:16.00]雲海を越えて\n[00:31.00]峰の向こうへ\n[00:46.00]mountain peak\n");
    assert_eq!(home(&m, Some(&mountain)), SceneId::Mountain);
    let sunset = lyrics_of("[00:01.00]夕焼けの帰り道\n[00:16.00]黄昏に染まる\n[00:31.00]茜色の空の下\n[00:46.00]夕暮れに手を振る\n");
    assert_eq!(home(&m, Some(&sunset)), SceneId::Sunset);
}

#[test]
fn songs_without_lyrics_still_differ() {
    // 激しく歪んだ曲と、穏やかで暗い曲と、明るく澄んだ曲は別のシーンになる
    let edm = features(true, 150.0, 0.95, 0.85, 180);
    let ambient = features(true, 70.0, 0.05, 0.1, 40);
    let a = home(&edm, None);
    let b = home(&ambient, None);
    assert_ne!(a, b, "曲の性格が違えばシーンも違う");
    assert_eq!(b, SceneId::DeepOcean);
}

#[test]
fn events_cover_song_and_transitions_are_smooth() {
    let m = features(false, 120.0, 0.5, 0.3, 120);
    let l = lyrics_of("[00:01.00]夜の街に雨が降る\n[00:16.00]雨に濡れたビル\n[00:31.00]満天の星 銀河 流れ星 月の光\n[00:38.00]星座が輝く夜空 星 星\n[00:46.00]雨の街\n");
    let ev = scene_events(&m, Some(&l), 7);
    assert_eq!(ev.first().unwrap().start, 0.0);
    assert!(ev.windows(2).all(|w| (w[0].end - w[1].start).abs() < 1e-9), "隙間なし");
    assert!(ev.iter().any(|e| e.scene == SceneId::NightSky), "サビの歌詞が星空なら切り替わる: {:?}", ev.iter().map(|e| e.scene).collect::<Vec<_>>());
    // 境界ではクロスフェードしている
    let b = ev.iter().find(|e| e.scene == SceneId::NightSky).unwrap().start;
    let mid = mix_at(&ev, b).unwrap();
    assert!(mid.k > 0.2 && mid.k < 0.8 && mid.a != mid.b);
    // 区間の中ほどでは 1 つのシーン
    let inside = mix_at(&ev, b + 7.0).unwrap();
    assert_eq!(inside.a, inside.b);
}

#[test]
fn llm_scene_overrides_rules_and_bad_values_are_sanitized() {
    let m = features(true, 100.0, 0.4, 0.3, 120);
    let mut l = lyrics_of("[00:01.00]雨の街\n[00:16.00]雨の街\n[00:31.00]雨の街\n[00:46.00]雨の街\n");
    for line in l.lines.iter_mut() {
        line.scene = Some(SceneId::Sunset);
    }
    let mut ev = scene_events(&m, Some(&l), 1);
    assert!(ev.iter().all(|e| e.scene == SceneId::Sunset && e.source == EventSource::Llm));
    ev[0].environment.density = f32::NAN;
    ev[0].abstract_mix = 7.0;
    ev[1].transition.duration = -3.0;
    sanitize(&mut ev);
    assert_eq!(ev[0].environment.density, 0.5);
    assert_eq!(ev[0].abstract_mix, 1.0);
    assert!(ev[1].transition.duration >= 0.2);
    assert_eq!(SceneId::parse("UNKNOWN_SCENE"), None);
    assert_eq!(SceneId::parse("deep-ocean"), Some(SceneId::DeepOcean));
}

#[test]
fn emotion_vector_reflects_lyrics() {
    let sad = line_emotion(Emotion::Sadness, -0.6, 0.3, &[Motif::Tears], &[Action::Fall], 0.7);
    let joy = line_emotion(Emotion::Joy, 0.7, 0.6, &[Motif::Sun], &[Action::Dance], 0.7);
    assert!(sad.sadness > 0.6 && sad.joy < 0.2);
    assert!(joy.joy > 0.6 && joy.sadness < 0.2);
    assert!(sad.distance(&joy) > 0.5);
    assert_eq!(sad.dominant(), "sadness");
}

#[test]
fn emotional_turning_point_splits_long_section() {
    let sec = vec![Section { start: 0.0, end: 40.0, label: "A".into(), kind: SectionKind::Verse, energy: 0.5, confidence: 1.0 }];
    let l = lyrics_of("[00:01.00]悲しい涙 泣いている 寂しい
[00:08.00]涙がこぼれる 悲しみ
[00:20.00]嬉しい 笑顔 楽しい 幸せ
[00:30.00]笑って踊ろう 喜び
");
    let out = split_at_turning_points(sec, Some(&l));
    assert_eq!(out.len(), 2, "{out:?}");
    assert!((out[0].end - 20.0).abs() < 1e-6);
}

#[test]
fn slot_words_match_word_starts_only() {
    assert!(matches!(slot_hits("the train").as_slice(), []));
    assert!(slot_hits("rainy night").iter().any(|s| matches!(s, Slot::W(Weather::Rain))));
    assert!(slot_hits("夕焼けの空").iter().any(|s| matches!(s, Slot::T(TimeOfDay::Dusk))));
}
