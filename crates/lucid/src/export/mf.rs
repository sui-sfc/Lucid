//! Media Foundation の Sink Writer で MP4 (H.264 / HEVC + AAC) を書く。
//! `MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS` を立てると、GPU のハードウェアエンコーダー
//! (AMD AMF / NVIDIA NVENC / Intel Quick Sync の MFT) があればそれを使い、無ければ Windows のソフトウェアエンコーダーになる。

use super::{Pcm16, Sink};
use anyhow::{Context, Result, anyhow};
use std::path::Path;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::{GUID, HSTRING};

const HNS: i64 = 10_000_000;

pub struct MfSink {
    writer: IMFSinkWriter,
    video: u32,
    audio: u32,
    frame: u64,
    fps: u32,
    pcm: Pcm16,
    /// 次に書く音声の位置 (1 チャンネルあたりのサンプル数)
    audio_pos: usize,
    _mf: MfGuard,
}

/// COM と Media Foundation を、このスレッドで使う間だけ開いておく。
struct MfGuard;

impl MfGuard {
    fn new() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().context("COM を初期化できません")?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                CoUninitialize();
                return Err(e).context("Media Foundation を初期化できません");
            }
        }
        Ok(Self)
    }
}

impl Drop for MfGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

impl MfSink {
    pub fn new(out: &Path, w: u32, h: u32, fps: u32, hevc: bool, bitrate: u32, pcm: Pcm16) -> Result<Self> {
        let mf = MfGuard::new()?;
        unsafe {
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 2)?;
            let attrs = attrs.ok_or_else(|| anyhow!("属性を作れません"))?;
            attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(out.as_os_str()), None, &attrs).context("出力ファイルを作れません")?;

            // 映像
            let codec = if hevc { MFVideoFormat_HEVC } else { MFVideoFormat_H264 };
            let vout = video_type(codec, w, h, fps)?;
            vout.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
            if !hevc {
                vout.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            }
            let video = writer.AddStream(&vout).context(if hevc { "HEVC で書き出せません" } else { "H.264 で書き出せません" })?;
            let vin = video_type(MFVideoFormat_NV12, w, h, fps)?;
            vin.SetUINT32(&MF_MT_DEFAULT_STRIDE, w)?;
            vin.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            writer.SetInputMediaType(video, &vin, None).with_context(|| {
                if hevc {
                    "HEVC のエンコーダーが見つからないか、この解像度に対応していません (H.264 を試してください)".to_string()
                } else {
                    "H.264 のエンコーダーがこの解像度・fps に対応していません".to_string()
                }
            })?;

            // 音声 (AAC 192 kbps)
            let aout = MFCreateMediaType()?;
            aout.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            aout.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
            aout.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            aout.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, pcm.rate)?;
            aout.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, pcm.channels)?;
            aout.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
            let audio = writer.AddStream(&aout).context("AAC で書き出せません")?;
            let ain = MFCreateMediaType()?;
            ain.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            ain.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            ain.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            ain.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, pcm.rate)?;
            ain.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, pcm.channels)?;
            ain.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, pcm.channels * 2)?;
            ain.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, pcm.rate * pcm.channels * 2)?;
            writer.SetInputMediaType(audio, &ain, None).context("音声のエンコーダーを準備できません")?;

            writer.BeginWriting().context("書き出しを始められません")?;
            Ok(Self { writer, video, audio, frame: 0, fps, pcm, audio_pos: 0, _mf: mf })
        }
    }

    /// 映像の `until` (100ns) までの音声を書く。
    fn write_audio_until(&mut self, until: i64) -> Result<()> {
        let ch = self.pcm.channels as usize;
        let total = self.pcm.samples.len() / ch;
        let end = ((until as i128 * self.pcm.rate as i128 / HNS as i128) as usize).min(total);
        // 1 サンプル (MFSample) は 1 秒以内に切る
        while self.audio_pos < end {
            let n = (end - self.audio_pos).min(self.pcm.rate as usize);
            let data = &self.pcm.samples[self.audio_pos * ch..(self.audio_pos + n) * ch];
            let bytes: &[u8] = bytemuck::cast_slice(data);
            let t = self.audio_pos as i64 * HNS / self.pcm.rate as i64;
            let d = n as i64 * HNS / self.pcm.rate as i64;
            unsafe { write(&self.writer, self.audio, bytes, t, d)? };
            self.audio_pos += n;
        }
        Ok(())
    }
}

impl Sink for MfSink {
    fn video(&mut self, nv12: &[u8]) -> Result<()> {
        let fps = self.fps as i64;
        let t = self.frame as i64 * HNS / fps;
        let next = (self.frame as i64 + 1) * HNS / fps;
        unsafe { write(&self.writer, self.video, nv12, t, next - t).context("映像のエンコードに失敗しました")? };
        self.frame += 1;
        self.write_audio_until(next).context("音声のエンコードに失敗しました")
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        self.write_audio_until(i64::MAX / 2)?;
        unsafe { self.writer.Finalize().context("ファイルを閉じられません")? };
        Ok(())
    }
}

unsafe fn video_type(subtype: GUID, w: u32, h: u32, fps: u32) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | h as u64)?;
        t.SetUINT64(&MF_MT_FRAME_RATE, ((fps as u64) << 32) | 1)?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
        // 色の決まり: BT.709・リミテッドレンジ (GPU の変換と同じ)
        t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        Ok(t)
    }
}

unsafe fn write(writer: &IMFSinkWriter, stream: u32, bytes: &[u8], time: i64, duration: i64) -> Result<()> {
    unsafe {
        let buf = MFCreateMemoryBuffer(bytes.len() as u32)?;
        let mut ptr = std::ptr::null_mut();
        buf.Lock(&mut ptr, None, None)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        buf.Unlock()?;
        buf.SetCurrentLength(bytes.len() as u32)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buf)?;
        sample.SetSampleTime(time)?;
        sample.SetSampleDuration(duration)?;
        writer.WriteSample(stream, &sample)?;
        Ok(())
    }
}
