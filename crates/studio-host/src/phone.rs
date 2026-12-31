//! A phone or iPad as a camera over WebRTC: the computer makes a pairing code, the phone answers
//! it, and its video and sound become a pushed source with its own scene and mixer input.
//!
//! The link itself (WebRTC, H.264 and Opus decoding, lost and reconnect) is `studio-io`'s
//! `PhoneSource`; this module is the host it plugs into ([`HostSink`]) and the window's presses.
//! Nothing is opened until "pair a phone" is pressed, and closing it removes the source again.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{json, Value};
use studio_audio::mixer::Channel;
use studio_audio_rt::engine::Engine as AudioEngine;
use studio_core::scene::{Source, SourceKind};
use studio_core::time::Micros;
use studio_core::ui::{PressError, StateView, Surface};
use studio_io::phone_source::{Options, PhoneSource, SourceSink, SourceState};
use studio_video::frame::Frame;

use crate::{InputClocks, Rig};

/// The id of the source a paired phone becomes (its mixer input has the same id).
pub const PHONE_SOURCE: &str = "phone";

/// Sound waiting for the mixer, per source: mono, 48 kHz. The engine's tick takes it block by block.
pub type PhoneAudio = Arc<Mutex<HashMap<String, VecDeque<f32>>>>;

/// What the phone's link needs from the show.
pub(crate) struct HostSink {
    rig: Arc<Mutex<Rig>>,
    start: Instant,
    audio: PhoneAudio,
    clocks: InputClocks,
    mixer: Arc<Mutex<AudioEngine>>,
    last_picture: AtomicU64,
    state: Mutex<Option<SourceState>>,
}

impl HostSink {
    /// Run something with the engine's rig (for the guests, who are made by the engine's own presses).
    pub(crate) fn with_rig<R>(&self, f: impl FnOnce(&mut Rig) -> R) -> Option<R> {
        self.rig.lock().ok().map(|mut g| f(&mut g))
    }

    pub(crate) fn elapsed_us(&self) -> u64 {
        self.start.elapsed().as_micros() as u64
    }

    /// A mixer input with the source's id, so the page shows a fader and a meter.
    pub(crate) fn ensure_channel(&self, id: &str, name: &str) {
        if let Ok(mut m) = self.mixer.lock() {
            if m.mixer_ref().channel_levels(id).is_none() {
                let _ = m.add_channel(Channel::new(id, name, "master"));
            }
        }
    }

    pub(crate) fn new(
        rig: Arc<Mutex<Rig>>,
        start: Instant,
        audio: PhoneAudio,
        clocks: InputClocks,
        mixer: Arc<Mutex<AudioEngine>>,
    ) -> Self {
        HostSink {
            rig,
            start,
            audio,
            clocks,
            mixer,
            last_picture: AtomicU64::new(0),
            state: Mutex::new(None),
        }
    }
}

impl SourceSink for HostSink {
    fn source_add(&self, id: &str, name: &str) -> Result<(), String> {
        let mut g = self
            .rig
            .lock()
            .map_err(|_| "The engine stopped".to_string())?;
        let v = g
            .video
            .as_mut()
            .ok_or("There is no video engine for pictures")?;
        if v.studio.project().sources.iter().any(|s| s.id == id) {
            return Ok(()); // a reconnect: the source is still in the show
        }
        let source = Source {
            id: id.into(),
            name: name.into(),
            kind: SourceKind::Phone { peer: id.into() },
        };
        v.studio
            .add_source_scene(source, name)
            .map_err(|e| e.to_string())?;
        let _ = v.add_push_source(id, name);
        drop(g);
        // Its sound gets a mixer input of its own (the same id), so the page shows a fader and a meter.
        if let Ok(mut m) = self.mixer.lock() {
            let _ = m.add_channel(Channel::new(id, name, "master"));
        }
        Ok(())
    }

    fn source_remove(&self, id: &str) {
        if let Ok(mut g) = self.rig.lock() {
            if let Some(v) = &mut g.video {
                if v.studio.remove_source(id).is_ok() {
                    v.remove_source(id);
                }
            }
        }
        if let Ok(mut a) = self.audio.lock() {
            a.remove(id);
        }
        if let Ok(mut c) = self.clocks.lock() {
            c.remove(id);
        }
        if let Ok(mut m) = self.mixer.lock() {
            m.remove_channel(id);
        }
    }

    fn frame(&self, id: &str, width: u32, height: u32, bgra: &[u8]) {
        let now = self.start.elapsed().as_micros() as u64;
        if bgra.len() != width as usize * height as usize * 4 {
            return;
        }
        let Some(f) = Frame::from_bgra(width, height, bgra, width as usize * 4, true, now) else {
            return;
        };
        if let Ok(mut g) = self.rig.lock() {
            if let Some(v) = &mut g.video {
                v.set_source_frame(id, f);
            }
        }
        self.last_picture.store(now + 1, Ordering::Relaxed);
    }

    fn audio(&self, id: &str, stereo: &[f32]) {
        let mono: Vec<f32> = stereo
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| (p[0] + p[1]) * 0.5)
            .collect();
        // Through the input's clock, as the desktop's own capture: what a stalled mixer leaves
        // waiting would otherwise keep the phone's voice up to a second late for good.
        crate::feed_untimed(&self.audio, &self.clocks, id, &mono);
    }

    fn state(&self, _id: &str, s: &SourceState) {
        *self.state.lock().unwrap() = Some(s.clone());
    }
}

pub struct PhoneSurface {
    sink: Arc<HostSink>,
    source: Option<PhoneSource>,
    offer_code: String,
    answered: bool,
    error: String,
    bind: String,
}

impl PhoneSurface {
    pub fn new(
        rig: Arc<Mutex<Rig>>,
        start: Instant,
        bind: String,
        audio: PhoneAudio,
        clocks: InputClocks,
        mixer: Arc<Mutex<AudioEngine>>,
    ) -> Self {
        PhoneSurface {
            sink: Arc::new(HostSink {
                rig,
                start,
                audio,
                clocks,
                mixer,
                last_picture: AtomicU64::new(0),
                state: Mutex::new(None),
            }),
            source: None,
            offer_code: String::new(),
            answered: false,
            error: String::new(),
            bind,
        }
    }

    fn close(&mut self) {
        if let Some(s) = self.source.take() {
            s.stop();
        }
        self.offer_code.clear();
        self.answered = false;
        self.error.clear();
        self.sink.last_picture.store(0, Ordering::Relaxed);
        *self.sink.state.lock().unwrap() = None;
    }

    fn options(&self) -> Options {
        Options {
            udp: self.bind.clone(),
            ..Options::default()
        }
    }
}

impl Drop for PhoneSurface {
    fn drop(&mut self) {
        self.close();
    }
}

impl Surface for PhoneSurface {
    fn state(&self) -> StateView {
        let now = self.sink.start.elapsed().as_micros() as u64;
        let last = self.sink.last_picture.load(Ordering::Relaxed);
        let st = self.source.as_ref().map(|s| s.state());
        let mut error = self.error.clone();
        let state = match &st {
            None => "idle",
            Some(SourceState::Waiting) if self.answered => "connecting",
            Some(SourceState::Waiting) => "waiting",
            Some(SourceState::Live) => "connected",
            Some(SourceState::Lost) => "lost",
            Some(SourceState::Removed) => "idle",
            Some(SourceState::Failed(m)) => {
                error = m.clone();
                "failed"
            }
        };
        StateView {
            items: vec![json!({
                "kind": "phone", "id": "phone", "state": state,
                "offerCode": self.offer_code, "error": error, "source": PHONE_SOURCE,
                // The pairing code as a QR picture (black on white), for the phone's camera to scan.
                "qrSvg": if self.offer_code.is_empty() { String::new() } else { studio_io::qr::svg(&self.offer_code).unwrap_or_default() },
                "canDecode": !matches!(st, Some(SourceState::Failed(_))),
                "pictureAgeMs": if last == 0 { Value::Null } else { json!(now.saturating_sub(last - 1) / 1000) },
            })],
            ..Default::default()
        }
    }

    fn press(&mut self, _now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        let refuse = |m: String| PressError::Refused(m);
        match id {
            "phone_offer" => {
                self.close();
                let (source, code) = PhoneSource::start(
                    self.sink.clone(),
                    PHONE_SOURCE,
                    "Phone camera",
                    self.options(),
                )
                .map_err(refuse)?;
                self.source = Some(source);
                self.offer_code = code;
                Ok(())
            }
            "phone_answer" => {
                let code = arg
                    .and_then(|a| a.get("code").unwrap_or(a).as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let Some(source) = &self.source else {
                    return Err(refuse("Pair a phone first, then paste its answer".into()));
                };
                source.accept_answer(&code).map_err(refuse)?;
                self.answered = true;
                Ok(())
            }
            "phone_reconnect" => {
                let Some(source) = &self.source else {
                    return Err(refuse("Pair a phone first".into()));
                };
                self.offer_code = source.reconnect().map_err(refuse)?;
                self.answered = false;
                self.sink.last_picture.store(0, Ordering::Relaxed);
                Ok(())
            }
            "phone_close" => {
                self.close();
                Ok(())
            }
            other => Err(PressError::Unknown(other.into())),
        }
    }

    fn set_option(&mut self, _now: Micros, id: &str, _v: &Value) -> Result<(), PressError> {
        Err(PressError::Unknown(id.into()))
    }
}
