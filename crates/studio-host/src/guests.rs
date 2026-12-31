//! Guests: people who join the show from a browser by an invite. This is the transport half: each
//! invite is a WebRTC link (the same path as a phone camera). When the guest connects, the engine's
//! own guest model takes over (`guest_add`: a source and scene named for them, waiting in the green
//! room; `guest_admit`, `guest_preview`, `guest_take`, `guest_mute`, `guest_remove` are the engine's
//! presses). The engine tells this transport what to do through host cues for target `guests`:
//! admit or hold (their sound is heard only while admitted), mute, remove (hang up).
//!
//! The invite is a code (`offerCode`); the guest page (`/guest/` in the web app) takes it in the
//! link's `#o=` and shows the guest an answer code to send back, which the host pastes
//! (`guest_answer`). Reaching a guest outside the local network also needs a route for the media
//! (a VPN or an open port: no relay server is built).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{json, Value};
use studio_audio_rt::engine::Engine as AudioEngine;
use studio_core::studio::HostCue;
use studio_core::time::Micros;
use studio_core::ui::{PressError, StateView, Surface};
use studio_io::phone_source::{Options, PhoneSource, SourceSink, SourceState};

use crate::phone::{HostSink, PhoneAudio};
use crate::{InputClocks, Rig};

/// What a guest's link needs: holds the pictures in the green room, forwards to the show once the
/// guest is on.
struct GuestSink {
    show: HostSink,
    registered: AtomicBool,
    admitted: AtomicBool,
    muted: AtomicBool,
    name: Mutex<String>,
    /// A small copy of the newest picture (width, height, RGBA) for the green-room preview.
    thumb: Mutex<Option<(u32, u32, Vec<u8>)>>,
    frames: AtomicU64,
    last_picture: AtomicU64,
    started: Instant,
    state: Mutex<Option<SourceState>>,
}

impl GuestSink {
    /// The first time the guest is really there: the engine makes their source and scene (waiting
    /// in the green room), the picture engine gets a push source and the mixer an input.
    fn register(&self, id: &str) {
        if self.registered.swap(true, Ordering::SeqCst) {
            return;
        }
        let name = self.name.lock().unwrap().clone();
        let now = self.show.elapsed_us();
        let ok = self
            .show
            .with_rig(|rig| {
                let Some(v) = rig.video.as_mut() else {
                    return Err("There is no video engine for pictures".to_owned());
                };
                v.studio
                    .press(
                        now,
                        "guest_add",
                        Some(&json!({"name": name, "id": id, "peer": id})),
                    )
                    .map_err(|e| format!("{e:?}"))?;
                let _ = v.add_push_source(id, &name);
                Ok(())
            })
            .unwrap_or(Err("The engine stopped".into()));
        if ok.is_ok() {
            self.show.ensure_channel(id, &name);
        } else {
            self.registered.store(false, Ordering::SeqCst);
        }
    }
}

impl SourceSink for GuestSink {
    fn source_add(&self, _id: &str, _name: &str) -> Result<(), String> {
        // The guest is not in the show until they are really there (see `register`).
        Ok(())
    }
    fn source_remove(&self, id: &str) {
        if self.registered.load(Ordering::SeqCst) {
            self.show.source_remove(id);
        }
    }
    fn frame(&self, id: &str, w: u32, h: u32, bgra: &[u8]) {
        self.last_picture.store(
            self.started.elapsed().as_micros() as u64 + 1,
            Ordering::Relaxed,
        );
        let n = self.frames.fetch_add(1, Ordering::Relaxed);
        if n.is_multiple_of(6) {
            if let Some(f) =
                studio_video::frame::Frame::from_bgra(w, h, bgra, w as usize * 4, true, 0)
            {
                let tw = 160.min(w);
                let t = f.scaled(tw, (h * tw / w.max(1)).max(1));
                *self.thumb.lock().unwrap() = Some((t.width, t.height, t.rgba.into()));
            }
        }
        self.register(id);
        if self.registered.load(Ordering::SeqCst) {
            self.show.frame(id, w, h, bgra);
        }
    }
    fn audio(&self, id: &str, stereo: &[f32]) {
        self.register(id);
        if self.registered.load(Ordering::SeqCst)
            && self.admitted.load(Ordering::SeqCst)
            && !self.muted.load(Ordering::SeqCst)
        {
            self.show.audio(id, stereo);
        }
    }
    fn state(&self, id: &str, s: &SourceState) {
        *self.state.lock().unwrap() = Some(s.clone());
        if matches!(s, SourceState::Live) {
            self.register(id);
        }
        self.show.state(id, s);
    }
}

struct Guest {
    id: String,
    source: PhoneSource,
    sink: Arc<GuestSink>,
    offer: String,
    answered: bool,
    error: String,
}

pub struct GuestSurface {
    rig: Arc<Mutex<Rig>>,
    start: Instant,
    bind: String,
    audio: PhoneAudio,
    clocks: InputClocks,
    mixer: Arc<Mutex<AudioEngine>>,
    guests: Arc<Mutex<BTreeMap<String, Guest>>>,
    next: u32,
}

/// What the tick holds: it hands the engine's host cues for target `guests` to the transport.
#[derive(Clone)]
pub struct GuestHandle(Arc<Mutex<BTreeMap<String, Guest>>>);

impl GuestHandle {
    pub fn apply_cues(&self, cues: &[HostCue]) {
        let mut g = self.0.lock().unwrap();
        for c in cues {
            let id = c.payload["id"].as_str().unwrap_or("").to_owned();
            match c.payload["type"].as_str() {
                Some("admit") => {
                    if let Some(x) = g.get(&id) {
                        x.sink.admitted.store(true, Ordering::SeqCst);
                    }
                }
                Some("hold") => {
                    if let Some(x) = g.get(&id) {
                        x.sink.admitted.store(false, Ordering::SeqCst);
                    }
                }
                Some("mute") => {
                    if let Some(x) = g.get(&id) {
                        x.sink
                            .muted
                            .store(c.payload["on"].as_bool().unwrap_or(true), Ordering::SeqCst);
                    }
                }
                Some("remove") => {
                    if let Some(x) = g.remove(&id) {
                        x.source.stop();
                    }
                }
                _ => {}
            }
        }
    }
}

impl GuestSurface {
    pub fn new(
        rig: Arc<Mutex<Rig>>,
        start: Instant,
        bind: String,
        audio: PhoneAudio,
        clocks: InputClocks,
        mixer: Arc<Mutex<AudioEngine>>,
    ) -> Self {
        Self {
            rig,
            start,
            bind,
            audio,
            clocks,
            mixer,
            guests: Arc::new(Mutex::new(BTreeMap::new())),
            next: 1,
        }
    }

    pub fn handle(&self) -> GuestHandle {
        GuestHandle(self.guests.clone())
    }

    fn make_sink(&self, name: &str) -> Arc<GuestSink> {
        Arc::new(GuestSink {
            show: HostSink::new(
                self.rig.clone(),
                self.start,
                self.audio.clone(),
                self.clocks.clone(),
                self.mixer.clone(),
            ),
            registered: AtomicBool::new(false),
            admitted: AtomicBool::new(false),
            muted: AtomicBool::new(false),
            name: Mutex::new(name.to_owned()),
            thumb: Mutex::new(None),
            frames: AtomicU64::new(0),
            last_picture: AtomicU64::new(0),
            started: Instant::now(),
            state: Mutex::new(None),
        })
    }
}

fn png_data_url(w: u32, h: u32, rgba: &[u8]) -> String {
    use base64::Engine;
    let f = studio_video::frame::Frame::new(w, h, rgba.to_vec(), 0);
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(studio_video::sources::encode_png(&f))
    )
}

impl Surface for GuestSurface {
    fn state(&self) -> StateView {
        let now = self.start.elapsed().as_micros() as u64;
        let guests: Vec<Value> = self
            .guests
            .lock()
            .unwrap()
            .values()
            .map(|g| {
                let st = g.source.state();
                let admitted = g.sink.admitted.load(Ordering::SeqCst);
                let last = g.sink.last_picture.load(Ordering::Relaxed);
                let (state, mut error) = match &st {
                    SourceState::Waiting if g.answered => ("connecting", String::new()),
                    SourceState::Waiting => ("invited", String::new()),
                    SourceState::Live if admitted => ("on", String::new()),
                    SourceState::Live => ("green_room", String::new()),
                    SourceState::Lost => ("lost", String::new()),
                    SourceState::Removed => ("removed", String::new()),
                    SourceState::Failed(m) => ("failed", m.clone()),
                };
                if error.is_empty() {
                    error = g.error.clone();
                }
                let thumb = g
                    .sink
                    .thumb
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|(w, h, px)| png_data_url(*w, *h, px));
                json!({
                    "id": g.id, "name": g.sink.name.lock().unwrap().clone(), "state": state,
                    "offerCode": g.offer, "error": error, "admitted": admitted,
                    "muted": g.sink.muted.load(Ordering::SeqCst),
                    "pictureAgeMs": if last == 0 { Value::Null } else { json!(now.saturating_sub(last - 1) / 1000) },
                    "thumb": thumb,
                    "source": if admitted { json!(g.id) } else { Value::Null },
                })
            })
            .collect();
        StateView {
            items: vec![json!({"kind": "guests", "id": "guests", "guests": guests})],
            ..Default::default()
        }
    }

    fn press(&mut self, _now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        let refuse = |m: String| PressError::Refused(m);
        let empty = json!({});
        let a = arg.unwrap_or(&empty);
        let text = |k: &str| {
            a.get(k)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned()
        };
        let guest = |me: &mut Self| -> Result<String, PressError> {
            let gid = a.get("id").and_then(Value::as_str).unwrap_or("").to_owned();
            if me.guests.lock().unwrap().contains_key(&gid) {
                Ok(gid)
            } else {
                Err(PressError::Refused("That guest is not here.".into()))
            }
        };
        match id {
            "guest_invite" => {
                let gid = format!("guest{}", self.next);
                self.next += 1;
                let name = text("name");
                let shown = if name.is_empty() {
                    "Guest".to_owned()
                } else {
                    name
                };
                let sink = self.make_sink(&shown);
                let (source, offer) = PhoneSource::start(
                    sink.clone(),
                    &gid,
                    &shown,
                    Options {
                        udp: self.bind.clone(),
                        ..Options::default()
                    },
                )
                .map_err(refuse)?;
                self.guests.lock().unwrap().insert(
                    gid.clone(),
                    Guest {
                        id: gid,
                        source,
                        sink,
                        offer,
                        answered: false,
                        error: String::new(),
                    },
                );
                Ok(())
            }
            "guest_answer" => {
                let gid = guest(self)?;
                let mut map = self.guests.lock().unwrap();
                let g = map.get_mut(&gid).unwrap();
                let code = text("code");
                let (_, name) = studio_io::phone_code::decode_with_name(&code)
                    .map_err(|e| refuse(e.to_string()))?;
                g.source.accept_answer(&code).map_err(refuse)?;
                g.answered = true;
                g.error.clear();
                if let Some(n) = name {
                    *g.sink.name.lock().unwrap() = n;
                }
                Ok(())
            }
            "guest_reconnect" => {
                let gid = guest(self)?;
                let mut map = self.guests.lock().unwrap();
                let g = map.get_mut(&gid).unwrap();
                g.offer = g.source.reconnect().map_err(refuse)?;
                g.answered = false;
                Ok(())
            }
            other => Err(PressError::Unknown(other.into())),
        }
    }

    fn set_option(&mut self, _now: Micros, id: &str, _v: &Value) -> Result<(), PressError> {
        Err(PressError::Unknown(id.into()))
    }
}
