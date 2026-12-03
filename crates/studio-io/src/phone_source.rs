//! A phone or browser as a Studio source, end to end: the WebRTC receiver ([`crate::rtcio`]) brings
//! H.264 and Opus, [`crate::phone_decode`] turns them into pictures and sound, and a
//! [`SourceSink`] (the Studio host) takes them: the source is added when the device is set up,
//! pictures and sound are pushed while it is live, it is shown as lost when the link drops (and
//! removed after a while if asked), and a new offer reconnects it under the same name.

use crate::phone_decode::{H264Decoder, OpusDecoder};
use crate::rtcio::{Incoming, Receiver};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What the Studio host provides (implemented by `studio-host`'s state).
pub trait SourceSink: Send + Sync {
    /// Add the source (a phone) to the show; an error if it cannot be added.
    fn source_add(&self, id: &str, name: &str) -> Result<(), String>;
    fn source_remove(&self, id: &str);
    /// The newest picture, top-down BGRA.
    fn frame(&self, id: &str, width: u32, height: u32, bgra: &[u8]);
    /// Sound for the source's mixer input: interleaved stereo, 48 kHz.
    fn audio(&self, id: &str, stereo: &[f32]);
    /// The link's state changed (for a "lost" badge).
    fn state(&self, _id: &str, _state: &SourceState) {}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceState {
    /// An offer is out, no answer yet (or the answer is being applied).
    Waiting,
    Live,
    /// The phone went away; the source stays in the show until it is removed.
    Lost,
    /// Taken out of the show after being lost for `remove_after`, or on `stop`.
    Removed,
    /// Pictures cannot be decoded (no ffmpeg), with the words to show.
    Failed(String),
}

#[derive(Clone)]
pub struct Options {
    /// Where to listen for the media (`0.0.0.0:0` for any interface).
    pub udp: String,
    /// No media for this long means lost.
    pub lost_after: Duration,
    /// Remove the source after being lost this long (`None` keeps it until `stop`).
    pub remove_after: Option<Duration>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            udp: "0.0.0.0:0".into(),
            lost_after: Duration::from_secs(4),
            remove_after: None,
        }
    }
}

#[derive(Default)]
struct Shared {
    receiver: Mutex<Option<Arc<Receiver>>>,
    state: Mutex<Option<SourceState>>,
    pictures: AtomicU64,
    sounds: AtomicU64,
    stop: AtomicBool,
    /// Bumped by `reconnect`: the pump starts fresh decoders for the new link.
    generation: AtomicU64,
}

pub struct PhoneSource {
    id: String,
    opts: Options,
    sink: Arc<dyn SourceSink>,
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

fn set_state(sink: &dyn SourceSink, shared: &Shared, id: &str, s: SourceState) {
    let mut g = shared.state.lock().unwrap();
    if g.as_ref() != Some(&s) {
        *g = Some(s.clone());
        drop(g);
        sink.state(id, &s);
    }
}

impl PhoneSource {
    /// Add the source to the show and make the first offer (the code to give the phone, or to
    /// post to the signalling mailbox).
    pub fn start(
        sink: Arc<dyn SourceSink>,
        id: &str,
        name: &str,
        opts: Options,
    ) -> Result<(Self, String), String> {
        sink.source_add(id, name)?;
        let (rx, offer) = Receiver::offer(&opts.udp).map_err(|e| format!("{e:?}"))?;
        let shared = Arc::new(Shared::default());
        *shared.receiver.lock().unwrap() = Some(Arc::new(rx));
        set_state(sink.as_ref(), &shared, id, SourceState::Waiting);
        let me = Self {
            id: id.to_owned(),
            opts,
            sink,
            shared,
            thread: Mutex::new(None),
        };
        me.spawn();
        Ok((me, offer))
    }

    fn spawn(&self) {
        let (sink, shared, id, opts) = (
            self.sink.clone(),
            self.shared.clone(),
            self.id.clone(),
            self.opts.clone(),
        );
        *self.thread.lock().unwrap() = Some(std::thread::spawn(move || {
            pump(sink.as_ref(), &shared, &id, &opts)
        }));
    }

    /// The phone's answer code.
    pub fn accept_answer(&self, code: &str) -> Result<(), String> {
        let rx = self
            .shared
            .receiver
            .lock()
            .unwrap()
            .clone()
            .ok_or("no link is waiting for an answer")?;
        rx.accept_answer(code).map_err(|e| format!("{e:?}"))
    }

    /// A new offer for the same source (after a lost link, or a phone that was restarted). The
    /// source keeps its place in the show.
    pub fn reconnect(&self) -> Result<String, String> {
        let (rx, offer) = Receiver::offer(&self.opts.udp).map_err(|e| format!("{e:?}"))?;
        let old = self.shared.receiver.lock().unwrap().replace(Arc::new(rx));
        if let Some(o) = old.and_then(|a| Arc::try_unwrap(a).ok()) {
            o.close();
        }
        self.shared.generation.fetch_add(1, Ordering::SeqCst);
        // A source removed after being lost comes back too.
        if *self.shared.state.lock().unwrap() == Some(SourceState::Removed) {
            self.sink.source_add(&self.id, &self.id)?;
        }
        set_state(
            self.sink.as_ref(),
            &self.shared,
            &self.id,
            SourceState::Waiting,
        );
        Ok(offer)
    }

    pub fn state(&self) -> SourceState {
        self.shared
            .state
            .lock()
            .unwrap()
            .clone()
            .unwrap_or(SourceState::Waiting)
    }

    /// (pictures delivered, sound packets decoded).
    pub fn counts(&self) -> (u64, u64) {
        (
            self.shared.pictures.load(Ordering::Relaxed),
            self.shared.sounds.load(Ordering::Relaxed),
        )
    }

    /// Hang up and take the source out of the show.
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.lock().unwrap().take() {
            let _ = t.join();
        }
        if let Some(rx) = self
            .shared
            .receiver
            .lock()
            .unwrap()
            .take()
            .and_then(|a| Arc::try_unwrap(a).ok())
        {
            rx.close();
        }
        if self.state() != SourceState::Removed {
            self.sink.source_remove(&self.id);
            set_state(
                self.sink.as_ref(),
                &self.shared,
                &self.id,
                SourceState::Removed,
            );
        }
    }
}

impl Drop for PhoneSource {
    fn drop(&mut self) {
        if !self.shared.stop.load(Ordering::SeqCst) {
            self.stop();
        }
    }
}

fn pump(sink: &dyn SourceSink, shared: &Shared, id: &str, opts: &Options) {
    let mut generation = shared.generation.load(Ordering::SeqCst);
    let mut video: Option<H264Decoder> = None;
    let mut audio: Option<OpusDecoder> = None;
    let mut last_media = Instant::now();
    let mut lost_since: Option<Instant> = None;
    let mut seen_connected = false;
    while !shared.stop.load(Ordering::SeqCst) {
        let g = shared.generation.load(Ordering::SeqCst);
        if g != generation {
            generation = g;
            video = None;
            audio = None;
            seen_connected = false;
            lost_since = None;
            last_media = Instant::now();
        }
        let Some(rx) = shared.receiver.lock().unwrap().clone() else {
            return;
        };
        let item = rx.next(Duration::from_millis(20));
        drop(rx);
        let mut media = false;
        match item {
            Some(Incoming::Connected) => {
                seen_connected = true;
                last_media = Instant::now();
            }
            Some(Incoming::Closed) => {
                if seen_connected {
                    last_media = Instant::now() - opts.lost_after;
                }
            }
            Some(Incoming::Video { annexb, .. }) => {
                media = true;
                if let Some((sps, _)) = crate::avc::find_sps_pps(&annexb) {
                    if let Some((w, h)) = crate::avc::sps_resolution(&sps) {
                        if video.as_ref().is_none_or(|d| d.size() != (w, h)) {
                            match H264Decoder::new(w, h) {
                                Ok(d) => video = Some(d),
                                Err(e) => {
                                    set_state(sink, shared, id, SourceState::Failed(e));
                                    video = None;
                                }
                            }
                        }
                    }
                }
                if let Some(d) = &mut video {
                    let _ = d.push(&annexb);
                }
            }
            Some(Incoming::Audio { opus, .. }) => {
                media = true;
                if audio.is_none() {
                    audio = OpusDecoder::new().ok();
                }
                if let Some(d) = &mut audio {
                    if d.push(&opus).is_ok() {
                        shared.sounds.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            None => {}
        }
        if media {
            last_media = Instant::now();
            lost_since = None;
            if matches!(
                shared.state.lock().unwrap().as_ref(),
                Some(SourceState::Waiting | SourceState::Lost) | None
            ) {
                set_state(sink, shared, id, SourceState::Live);
            }
        }
        if let Some(d) = &video {
            for p in d.pictures() {
                sink.frame(id, p.width, p.height, &p.bgra);
                shared.pictures.fetch_add(1, Ordering::Relaxed);
            }
        }
        if let Some(d) = &mut audio {
            let s = d.samples();
            if !s.is_empty() {
                sink.audio(id, &s);
            }
        }
        // Lost: had media (or a connection) and then nothing for a while.
        let live = matches!(
            shared.state.lock().unwrap().as_ref(),
            Some(SourceState::Live)
        );
        if live && last_media.elapsed() >= opts.lost_after {
            set_state(sink, shared, id, SourceState::Lost);
            lost_since = Some(Instant::now());
        }
        if let (Some(t), Some(after)) = (lost_since, opts.remove_after) {
            if t.elapsed() >= after {
                sink.source_remove(id);
                set_state(sink, shared, id, SourceState::Removed);
                lost_since = None;
            }
        }
    }
}
