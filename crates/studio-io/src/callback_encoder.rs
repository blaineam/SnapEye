//! The app's own encoder (VideoToolbox and AudioToolbox on the Apple platforms) behind
//! [`ProgramEncoder`]: registered once through `studio_video::callbacks::set_live_encode_callbacks`,
//! preferred by [`crate::encode::start_best`] so streaming needs no GStreamer or ffmpeg there.

use crate::avc;
use crate::encode::{EncoderSettings, ProgramEncoder};
use crate::stream::Packet;
use studio_video::callbacks::{live_encode_callbacks, EncodedPacketC, LiveEncodeCallbacks};

pub struct CallbackEncoder {
    cb: LiveEncodeCallbacks,
    handle: *mut std::ffi::c_void,
    width: u32,
    height: u32,
    audio_frames: u64,
    sent_video_config: bool,
    sent_audio_config: bool,
    last_sps_pps: Option<(Vec<u8>, Vec<u8>)>,
    ready: Vec<Packet>,
}

// SAFETY: the app promises its callbacks may be used from any thread (one at a time here).
unsafe impl Send for CallbackEncoder {}

impl CallbackEncoder {
    /// `None` when the app has registered no encoder.
    pub fn start(s: &EncoderSettings) -> Option<Result<Self, String>> {
        let cb = live_encode_callbacks()?;
        let handle = (cb.create)(
            cb.user,
            s.width,
            s.height,
            s.fps,
            s.video_kbps,
            s.audio_kbps,
        );
        if handle.is_null() {
            return Some(Err("The app's video encoder could not start.".into()));
        }
        Some(Ok(Self {
            cb,
            handle,
            width: s.width,
            height: s.height,
            audio_frames: 0,
            sent_video_config: false,
            sent_audio_config: false,
            last_sps_pps: None,
            ready: vec![],
        }))
    }

    fn drain(&mut self) {
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let mut out = EncodedPacketC::default();
            let r = (self.cb.next_packet)(
                self.cb.user,
                self.handle,
                &mut out,
                buf.as_mut_ptr(),
                buf.len(),
            );
            match r {
                1 => self.take(&out, &buf[..out.len.min(buf.len())]),
                -2 => buf.resize(out.len.max(buf.len() * 2), 0),
                _ => return,
            }
        }
    }

    fn take(&mut self, out: &EncodedPacketC, data: &[u8]) {
        let pts_ms = (out.pts_us / 1000) as u32;
        match out.kind {
            1 => {
                if let Some((sps, pps)) = avc::find_sps_pps(data) {
                    if self.last_sps_pps.as_ref() != Some(&(sps.clone(), pps.clone())) {
                        self.ready.push(Packet::VideoConfig {
                            sps: sps.clone(),
                            pps: pps.clone(),
                        });
                        self.last_sps_pps = Some((sps, pps));
                        self.sent_video_config = true;
                    }
                }
                if !self.sent_video_config {
                    return; // nothing can be played before the parameter sets
                }
                let (avcc, key) = avc::annexb_to_avcc(data);
                if !avcc.is_empty() {
                    self.ready.push(Packet::Video {
                        pts_ms,
                        key: key || out.key == 1,
                        avcc,
                    });
                }
            }
            2 => {
                if self.sent_audio_config {
                    self.ready.push(Packet::Audio {
                        pts_ms,
                        aac: data.to_vec(),
                    });
                }
            }
            3 if !self.sent_audio_config => {
                self.ready.push(Packet::AudioConfig { asc: data.to_vec() });
                self.sent_audio_config = true;
            }
            _ => {}
        }
    }
}

impl ProgramEncoder for CallbackEncoder {
    fn push_video(&mut self, bgra: &[u8], pts_ms: u32) -> Result<(), String> {
        let need = self.width as usize * self.height as usize * 4;
        if bgra.len() != need {
            return Err(format!("a picture of {} bytes, wanted {need}", bgra.len()));
        }
        let r = (self.cb.push_video)(
            self.cb.user,
            self.handle,
            bgra.as_ptr(),
            self.width as usize * 4,
            self.width,
            self.height,
            u64::from(pts_ms) * 1000,
        );
        if r < 0 {
            return Err("The app's video encoder stopped.".into());
        }
        self.drain();
        Ok(())
    }

    fn push_audio(&mut self, interleaved: &[f32]) -> Result<(), String> {
        let frames = interleaved.len() / 2;
        let at_us = self.audio_frames * 1_000_000 / 48_000;
        let r = (self.cb.push_audio)(
            self.cb.user,
            self.handle,
            interleaved.as_ptr(),
            frames,
            at_us,
        );
        self.audio_frames += frames as u64;
        if r < 0 {
            return Err("The app's sound encoder stopped.".into());
        }
        self.drain();
        Ok(())
    }

    fn poll(&mut self) -> Vec<Packet> {
        self.drain();
        let mut v = std::mem::take(&mut self.ready);
        // configuration first
        v.sort_by_key(|p| !matches!(p, Packet::VideoConfig { .. } | Packet::AudioConfig { .. }));
        v
    }

    fn finish(mut self: Box<Self>) -> Vec<Packet> {
        (self.cb.finish)(self.cb.user, self.handle);
        self.drain();
        std::mem::take(&mut self.ready)
    }
}

impl Drop for CallbackEncoder {
    fn drop(&mut self) {
        (self.cb.destroy)(self.cb.user, self.handle);
    }
}
