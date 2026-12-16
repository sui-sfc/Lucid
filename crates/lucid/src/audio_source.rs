//! 音声の取得元の共通インターフェース (要件定義書 3.2)。
//!
//! 解析・描画は取得元を意識せず、このトレイトだけを使う。
//! - `LocalAudioSource` (`player::Player`): デコード済みの曲全体を持ち、事前解析と先読み演出ができる
//! - 将来: システム音声 (WASAPI ループバック) など、今の音しか取れないソース。`pcm()` が `None` を返し、
//!   先読みをせずリアルタイム解析だけで演出する

pub trait AudioSource {
    /// 実際に音を出しているか (出力デバイスが無く時計だけで進めているときは false)
    fn has_audio(&self) -> bool;
    /// 曲の長さ (秒)。分からないソースでは 0
    fn duration(&self) -> f64;
    /// 再生位置 (秒)
    fn position(&self) -> f64;
    fn is_playing(&self) -> bool;
    fn set_playing(&self, on: bool);
    fn seek(&self, sec: f64);
    fn volume(&self) -> f32;
    fn set_volume(&self, v: f32);
    fn sample_rate(&self) -> u32;
    /// 曲全体の PCM (インターリーブの f32) とチャンネル数。事前解析ができるソースだけが返す
    fn pcm(&self) -> Option<(&[f32], usize)>;
    /// 出力デバイスを切り替える (`player::output_devices` の ID。None で既定)。音を出さないソースでは何もしない
    fn set_output_device(&mut self, _device: Option<&str>) {}
}

/// ローカルファイルの再生。
pub type LocalAudioSource = crate::player::Player;
