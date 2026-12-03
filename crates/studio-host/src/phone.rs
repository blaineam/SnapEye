//! A phone or iPad as a camera over WebRTC: the computer makes a pairing code, the phone answers
//! it, and the phone's H.264 video is decoded and fed to a pushed source with its own scene.
//! Nothing is opened until "pair a phone" is pressed, and closing it removes the source again.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use studio_core::scene::{Source, SourceKind};
use studio_core::time::Micros;
use studio_core::ui::{PressError, StateView, Surface};
use studio_io::rtcio::{Incoming, Receiver};
use studio_video::h264live::H264Decoder;

use crate::Rig;

/// The id of the source a paired phone becomes.
pub const PHONE_SOURCE: &str = "phone";

#[derive(Default)]
struct Pairing {
    state: &'static str,
    offer_code: String,
    error: String,
    receiver: Option<Arc<Receiver>>,
    stop: Option<Arc<AtomicBool>>,
    thread: Option<JoinHandle<()>>,
    /// Show-clock time of the newest picture.
    last_picture: Option<Micros>,
}

type Shared = Arc<Mutex<Pairing>>;

pub struct PhoneSurface {
    pairing: Shared,
    rig: Arc<Mutex<Rig>>,
    start: Instant,
    bind: String,
}

impl PhoneSurface {
    pub fn new(rig: Arc<Mutex<Rig>>, start: Instant, bind: String) -> Self {
        PhoneSurface {
            pairing: Arc::new(Mutex::new(Pairing {
                state: "idle",
                ..Default::default()
            })),
            rig,
            start,
            bind,
        }
    }

    fn close(&self) {
        let (receiver, stop, thread) = {
            let mut p = self.pairing.lock().unwrap();
            let t = (p.receiver.take(), p.stop.take(), p.thread.take());
            p.state = "idle";
            p.offer_code.clear();
            p.error.clear();
            p.last_picture = None;
            t
        };
        if let Some(s) = stop {
            s.store(true, Ordering::SeqCst);
        }
        if let Some(t) = thread {
            let _ = t.join();
        }
        if let Some(r) = receiver.and_then(|r| Arc::try_unwrap(r).ok()) {
            r.close();
        }
        if let Ok(mut g) = self.rig.lock() {
            if let Some(v) = &mut g.video {
                if v.studio.remove_source(PHONE_SOURCE).is_ok() {
                    v.remove_source(PHONE_SOURCE);
                }
            }
        }
    }
}

impl Drop for PhoneSurface {
    fn drop(&mut self) {
        self.close();
    }
}

/// Make the phone's source and scene, once.
fn ensure_source(rig: &Arc<Mutex<Rig>>) {
    let Ok(mut g) = rig.lock() else { return };
    let Some(v) = &mut g.video else { return };
    if v.studio
        .project()
        .sources
        .iter()
        .any(|s| s.id == PHONE_SOURCE)
    {
        return;
    }
    let source = Source {
        id: PHONE_SOURCE.into(),
        name: "Phone camera".into(),
        kind: SourceKind::Phone {
            peer: PHONE_SOURCE.into(),
        },
    };
    if v.studio.add_source_scene(source, "Phone camera").is_ok() {
        let _ = v.add_push_source(PHONE_SOURCE, "Phone camera");
    }
}

fn receive(
    receiver: Arc<Receiver>,
    pairing: Shared,
    rig: Arc<Mutex<Rig>>,
    start: Instant,
    stop: Arc<AtomicBool>,
) {
    let mut decoder: Option<H264Decoder> = None;
    while !stop.load(Ordering::SeqCst) {
        let Some(item) = receiver.next(Duration::from_millis(100)) else {
            continue;
        };
        let now = start.elapsed().as_micros() as u64;
        match item {
            Incoming::Connected => {
                if let Ok(mut p) = pairing.lock() {
                    p.state = "connected";
                }
            }
            Incoming::Closed => {
                if let Ok(mut p) = pairing.lock() {
                    p.state = "closed";
                }
                break;
            }
            Incoming::Video { annexb, .. } => {
                let d = decoder.get_or_insert_with(H264Decoder::new);
                if let Err(e) = d.push(&annexb, now) {
                    if let Ok(mut p) = pairing.lock() {
                        p.error = format!("The phone's picture can't be shown here: {e}");
                    }
                    continue;
                }
                if let Some(f) = d.latest() {
                    ensure_source(&rig);
                    if let Ok(mut g) = rig.lock() {
                        if let Some(v) = &mut g.video {
                            v.set_source_frame(PHONE_SOURCE, f);
                        }
                    }
                    if let Ok(mut p) = pairing.lock() {
                        p.last_picture = Some(now);
                        p.state = "connected";
                        p.error.clear();
                    }
                }
            }
            Incoming::Audio { .. } => {}
        }
    }
}

impl Surface for PhoneSurface {
    fn state(&self) -> StateView {
        let p = self.pairing.lock().unwrap();
        let now = self.start.elapsed().as_micros() as u64;
        StateView {
            items: vec![json!({
                "kind": "phone", "id": "phone", "state": p.state,
                "offerCode": p.offer_code, "error": p.error, "source": PHONE_SOURCE,
                "canDecode": H264Decoder::available(),
                "pictureAgeMs": p.last_picture.map(|t| now.saturating_sub(t) / 1000),
            })],
            ..Default::default()
        }
    }

    fn press(&mut self, _now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        let refuse = |m: String| PressError::Refused(m);
        match id {
            "phone_offer" => {
                self.close();
                let (receiver, code) =
                    Receiver::offer(&self.bind).map_err(|e| refuse(e.to_string()))?;
                let mut p = self.pairing.lock().unwrap();
                p.receiver = Some(Arc::new(receiver));
                p.offer_code = code;
                p.state = "waiting";
                Ok(())
            }
            "phone_answer" => {
                let code = arg
                    .and_then(|a| a.get("code").unwrap_or(a).as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let receiver = self
                    .pairing
                    .lock()
                    .unwrap()
                    .receiver
                    .clone()
                    .ok_or_else(|| refuse("Pair a phone first, then paste its answer".into()))?;
                receiver
                    .accept_answer(&code)
                    .map_err(|e| refuse(e.to_string()))?;
                let stop = Arc::new(AtomicBool::new(false));
                let (pairing, rig, start) = (self.pairing.clone(), self.rig.clone(), self.start);
                let (r2, s2) = (receiver, stop.clone());
                let thread = std::thread::Builder::new()
                    .name("studio-phone".into())
                    .spawn(move || receive(r2, pairing, rig, start, s2))
                    .map_err(|e| refuse(e.to_string()))?;
                let mut p = self.pairing.lock().unwrap();
                p.state = "connecting";
                p.stop = Some(stop);
                p.thread = Some(thread);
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
