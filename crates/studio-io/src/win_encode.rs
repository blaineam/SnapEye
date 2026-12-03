//! Windows: H.264 and AAC through Media Foundation's own encoders (no ffmpeg needed), producing
//! the packets the streaming supervisor sends.
//!
//! H.264 uses Microsoft's H.264 encoder MFT (software, synchronous, always present on Windows
//! with Media Foundation). GPU encoders are asynchronous MFTs with their own event model and are
//! not driven here yet; [`start_best`](crate::encode::start_best) says which encoder it chose.
//! AAC uses the Microsoft AAC encoder MFT with ADTS output.
//!
//! This is only built on Windows, and its test runs on the Windows runner.

use crate::avc;
use crate::encode::{bgra_to_nv12, f32_to_s16le, AdtsParser, EncoderSettings, ProgramEncoder};
use crate::stream::Packet;
use std::mem::ManuallyDrop;
use windows::core::{Interface, GUID};
use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVEncVideoForceKeyFrame, ICodecAPI, IMFMediaType, IMFSample, IMFTransform,
    MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
    MFMediaType_Audio, MFMediaType_Video, MFStartup, MFVideoFormat_H264, MFVideoFormat_NV12,
    MFSTARTUP_FULL, MFT_MESSAGE_COMMAND_DRAIN, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_END_OF_STREAM, MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER,
    MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MF_E_TRANSFORM_NEED_MORE_INPUT,
    MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, MF_MT_AAC_PAYLOAD_TYPE,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE,
    MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_VERSION,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Variant::VARIANT;

const CLSID_MS_H264_ENCODER: GUID = GUID::from_u128(0x6ca50344_051a_4ded_9779_a43305165e35);
const CLSID_MS_AAC_ENCODER: GUID = GUID::from_u128(0x93af0c51_2275_45d2_a35b_f2ba21caed00);

fn e(what: &str) -> impl Fn(windows::core::Error) -> String + '_ {
    move |err| format!("{what}: {err}")
}

fn pack(hi: u32, lo: u32) -> u64 {
    (u64::from(hi) << 32) | u64::from(lo)
}

pub struct MfEncoder {
    s: EncoderSettings,
    video: IMFTransform,
    audio: IMFTransform,
    video_pts: std::collections::VecDeque<u32>,
    adts: AdtsParser,
    frame: u64,
    audio_samples: u64,
    sent_video_config: bool,
    out: Vec<Packet>,
}

// The transforms are only used from the thread that owns the encoder.
unsafe impl Send for MfEncoder {}

impl MfEncoder {
    pub fn start(s: EncoderSettings) -> Result<Self, String> {
        // SAFETY: plain COM and Media Foundation start-up and object creation.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(e("Media Foundation did not start"))?;
            let video: IMFTransform =
                CoCreateInstance(&CLSID_MS_H264_ENCODER, None, CLSCTX_INPROC_SERVER)
                    .map_err(e("the H.264 encoder is not available"))?;
            let audio: IMFTransform =
                CoCreateInstance(&CLSID_MS_AAC_ENCODER, None, CLSCTX_INPROC_SERVER)
                    .map_err(e("the AAC encoder is not available"))?;
            Self::configure_video(&video, &s)?;
            Self::configure_audio(&audio, &s)?;
            for t in [&video, &audio] {
                t.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                    .map_err(e("could not start the encoder"))?;
                t.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
                    .map_err(e("could not start the encoder"))?;
            }
            Ok(Self {
                adts: AdtsParser::new(s.sample_rate),
                s,
                video,
                audio,
                video_pts: Default::default(),
                frame: 0,
                audio_samples: 0,
                sent_video_config: false,
                out: vec![],
            })
        }
    }

    unsafe fn configure_video(t: &IMFTransform, s: &EncoderSettings) -> Result<(), String> {
        unsafe {
            let common = |m: &IMFMediaType| -> windows::core::Result<()> {
                m.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                m.SetUINT64(&MF_MT_FRAME_SIZE, pack(s.width, s.height))?;
                m.SetUINT64(&MF_MT_FRAME_RATE, pack(s.fps, 1))?;
                m.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
                m.SetUINT32(&MF_MT_INTERLACE_MODE, 2)?; // progressive
                Ok(())
            };
            let out = MFCreateMediaType().map_err(e("media type"))?;
            common(&out).map_err(e("video type"))?;
            out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .map_err(e("video type"))?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, s.video_kbps * 1000)
                .map_err(e("video type"))?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, 66)
                .map_err(e("video type"))?; // Baseline
            t.SetOutputType(0, &out, 0)
                .map_err(e("the H.264 encoder refused the output format"))?;
            // The encoder lists the inputs it takes; ours is NV12.
            let mut found = false;
            for i in 0.. {
                let Ok(m) = t.GetInputAvailableType(0, i) else {
                    break;
                };
                if m.GetGUID(&MF_MT_SUBTYPE).ok() == Some(MFVideoFormat_NV12) {
                    common(&m).map_err(e("video type"))?;
                    t.SetInputType(0, &m, 0)
                        .map_err(e("the H.264 encoder refused the input format"))?;
                    found = true;
                    break;
                }
            }
            if !found {
                return Err("the H.264 encoder does not take NV12".into());
            }
            Ok(())
        }
    }

    unsafe fn configure_audio(t: &IMFTransform, s: &EncoderSettings) -> Result<(), String> {
        unsafe {
            let out = MFCreateMediaType().map_err(e("media type"))?;
            out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                .map_err(e("audio type"))?;
            out.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)
                .map_err(e("audio type"))?;
            out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, s.sample_rate)
                .map_err(e("audio type"))?;
            out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, u32::from(s.channels))
                .map_err(e("audio type"))?;
            out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
                .map_err(e("audio type"))?;
            out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, s.audio_kbps * 1000 / 8)
                .map_err(e("audio type"))?;
            out.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 1)
                .map_err(e("audio type"))?;
            out.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 1)
                .map_err(e("audio type"))?; // ADTS
            out.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)
                .map_err(e("audio type"))?;
            t.SetOutputType(0, &out, 0)
                .map_err(e("the AAC encoder refused the output format"))?;
            let inp = MFCreateMediaType().map_err(e("media type"))?;
            inp.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                .map_err(e("audio type"))?;
            inp.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)
                .map_err(e("audio type"))?;
            inp.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, s.sample_rate)
                .map_err(e("audio type"))?;
            inp.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, u32::from(s.channels))
                .map_err(e("audio type"))?;
            inp.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
                .map_err(e("audio type"))?;
            inp.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, u32::from(s.channels) * 2)
                .map_err(e("audio type"))?;
            inp.SetUINT32(
                &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                s.sample_rate * u32::from(s.channels) * 2,
            )
            .map_err(e("audio type"))?;
            t.SetInputType(0, &inp, 0)
                .map_err(e("the AAC encoder refused the input format"))?;
            Ok(())
        }
    }
}

unsafe fn sample_from(
    data: &[u8],
    time_100ns: i64,
    duration_100ns: i64,
) -> Result<IMFSample, String> {
    unsafe {
        let buf = MFCreateMemoryBuffer(data.len() as u32).map_err(e("buffer"))?;
        let (mut p, mut max, mut cur) = (std::ptr::null_mut(), 0u32, 0u32);
        buf.Lock(&mut p, Some(&mut max), Some(&mut cur))
            .map_err(e("buffer"))?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        buf.Unlock().map_err(e("buffer"))?;
        buf.SetCurrentLength(data.len() as u32)
            .map_err(e("buffer"))?;
        let sample = MFCreateSample().map_err(e("sample"))?;
        sample.AddBuffer(&buf).map_err(e("sample"))?;
        sample.SetSampleTime(time_100ns).map_err(e("sample"))?;
        sample
            .SetSampleDuration(duration_100ns)
            .map_err(e("sample"))?;
        Ok(sample)
    }
}

/// Pull every finished output sample from `t`: (bytes, time in 100 ns).
unsafe fn drain(t: &IMFTransform) -> Result<Vec<(Vec<u8>, i64)>, String> {
    unsafe {
        let info = t.GetOutputStreamInfo(0).map_err(e("encoder info"))?;
        let provides = info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0;
        let mut out = vec![];
        loop {
            let ours = if provides {
                None
            } else {
                let sample = MFCreateSample().map_err(e("sample"))?;
                let buf = MFCreateMemoryBuffer(info.cbSize.max(4096)).map_err(e("buffer"))?;
                sample.AddBuffer(&buf).map_err(e("sample"))?;
                Some(sample)
            };
            let mut data = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(ours),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status = 0u32;
            match t.ProcessOutput(0, &mut data, &mut status) {
                Ok(()) => {
                    let sample = ManuallyDrop::take(&mut data[0].pSample);
                    let _ = ManuallyDrop::take(&mut data[0].pEvents);
                    let Some(sample) = sample else { continue };
                    let time = sample.GetSampleTime().unwrap_or(0);
                    let buf = sample
                        .ConvertToContiguousBuffer()
                        .map_err(e("output buffer"))?;
                    let (mut p, mut max, mut cur) = (std::ptr::null_mut(), 0u32, 0u32);
                    buf.Lock(&mut p, Some(&mut max), Some(&mut cur))
                        .map_err(e("output buffer"))?;
                    let bytes = std::slice::from_raw_parts(p, cur as usize).to_vec();
                    buf.Unlock().map_err(e("output buffer"))?;
                    out.push((bytes, time));
                }
                Err(err) if err.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => {
                    let _ = ManuallyDrop::take(&mut data[0].pSample);
                    let _ = ManuallyDrop::take(&mut data[0].pEvents);
                    break;
                }
                Err(err) => {
                    let _ = ManuallyDrop::take(&mut data[0].pSample);
                    let _ = ManuallyDrop::take(&mut data[0].pEvents);
                    return Err(format!("the encoder stopped: {err}"));
                }
            }
        }
        Ok(out)
    }
}

impl MfEncoder {
    fn collect_video(&mut self, done: Vec<(Vec<u8>, i64)>) {
        for (au, _t) in done {
            if !self.sent_video_config {
                if let Some((sps, pps)) = avc::find_sps_pps(&au) {
                    self.out.push(Packet::VideoConfig { sps, pps });
                    self.sent_video_config = true;
                }
            }
            let (avcc, key) = avc::annexb_to_avcc(&au);
            if avcc.is_empty() {
                continue;
            }
            let pts_ms = self.video_pts.pop_front().unwrap_or(0);
            self.out.push(Packet::Video { pts_ms, key, avcc });
        }
    }
}

impl ProgramEncoder for MfEncoder {
    fn push_video(&mut self, bgra: &[u8], pts_ms: u32) -> Result<(), String> {
        let (w, h) = (self.s.width as usize, self.s.height as usize);
        if bgra.len() != w * h * 4 {
            return Err(format!(
                "a {w}x{h} picture needs {} bytes, got {}",
                w * h * 4,
                bgra.len()
            ));
        }
        let nv12 = bgra_to_nv12(bgra, w, h);
        let gop = u64::from(self.s.fps * self.s.keyframe_secs);
        // SAFETY: COM calls on transforms this struct owns.
        unsafe {
            if self.frame.is_multiple_of(gop) {
                if let Ok(api) = self.video.cast::<ICodecAPI>() {
                    let v = VARIANT::from(1u32);
                    let _ = api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &v);
                }
            }
            let sample = sample_from(
                &nv12,
                i64::from(pts_ms) * 10_000,
                10_000_000 / i64::from(self.s.fps),
            )?;
            self.video
                .ProcessInput(0, &sample, 0)
                .map_err(e("the H.264 encoder stopped"))?;
            self.video_pts.push_back(pts_ms);
            let done = drain(&self.video)?;
            self.collect_video(done);
        }
        self.frame += 1;
        Ok(())
    }

    fn push_audio(&mut self, interleaved: &[f32]) -> Result<(), String> {
        let pcm = f32_to_s16le(interleaved);
        let n = (interleaved.len() / self.s.channels as usize) as u64;
        let t = (self.audio_samples * 10_000_000 / u64::from(self.s.sample_rate)) as i64;
        let dur = (n * 10_000_000 / u64::from(self.s.sample_rate)) as i64;
        // SAFETY: COM calls on transforms this struct owns.
        unsafe {
            let sample = sample_from(&pcm, t, dur)?;
            self.audio
                .ProcessInput(0, &sample, 0)
                .map_err(e("the AAC encoder stopped"))?;
            for (bytes, _) in drain(&self.audio)? {
                let pk = self.adts.push(&bytes);
                self.out.extend(pk);
            }
        }
        self.audio_samples += n;
        Ok(())
    }

    fn poll(&mut self) -> Vec<Packet> {
        let mut v = std::mem::take(&mut self.out);
        v.sort_by_key(|p| !matches!(p, Packet::VideoConfig { .. } | Packet::AudioConfig { .. }));
        v
    }

    fn finish(mut self: Box<Self>) -> Vec<Packet> {
        // SAFETY: COM calls on transforms this struct owns.
        unsafe {
            for t in [&self.video, &self.audio] {
                let _ = t.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
                let _ = t.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0);
            }
            if let Ok(done) = drain(&self.video) {
                self.collect_video(done);
            }
            if let Ok(done) = drain(&self.audio) {
                for (bytes, _) in done {
                    let pk = self.adts.push(&bytes);
                    self.out.extend(pk);
                }
            }
        }
        self.poll()
    }
}
