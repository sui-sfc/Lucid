//! 縦書きの字形のテスト。

use super::lyric_layout::vertical_form;

/// 縦書きの長音「ー」は縦の棒になる。ふつうの字は向きを変えない
#[test]
fn long_vowel_mark_turns_vertical() {
    let bar: Vec<[f32; 2]> = (0..20).map(|i| [10.0 + i as f32 * 2.0, 40.0]).collect();
    let v = vertical_form('ー', &bar, 0.0, 64.0);
    let (w, h) = extent(&v);
    assert!(h > 30.0 && w < 1.0, "ー が縦になっていない: 幅 {w} 高さ {h}");
    let same = vertical_form('あ', &bar, 0.0, 64.0);
    assert_eq!(extent(&same), extent(&bar));
}

fn extent(d: &[[f32; 2]]) -> (f32, f32) {
    let xs = d.iter().map(|q| q[0]);
    let ys = d.iter().map(|q| q[1]);
    (xs.clone().fold(f32::MIN, f32::max) - xs.fold(f32::MAX, f32::min), ys.clone().fold(f32::MIN, f32::max) - ys.fold(f32::MAX, f32::min))
}
