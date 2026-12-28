//! Video files played on cue: the glue between the show (which keeps each clip's clock: playing,
//! paused, position, loop, end) and the decoders (the picture, on the video engine, and the sound,
//! on the audio engine's mixer).
//!
//! The show says where every clip is; the picture and the sound follow it. A clip is opened when
//! the show has a source for it (and closed when it goes), and an idle clip is kept primed at its
//! start, so taking its scene starts it at once and a loop wraps without a gap. Until a clip has
//! its first pictures and sound ready the page is told it is still preparing.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use studio_audio_rt::engine::{ClipFollow, Engine as AudioEngine};
use studio_core::audio_track::ClipAudioSource;
use studio_core::media::ClipState;
use studio_core::scene::SourceKind;
use studio_core::time::Micros;
use studio_video::clip::{Clip, ClipAudio, ClipPosition, ClipSource};
use studio_video::engine::Engine as VideoEngine;
use studio_video::frame::Frame;
use studio_video::sources::VideoSource;

/// A clip's picture source the host keeps a handle to (to prime it).
struct SharedVideo {
    src: Arc<Mutex<ClipSource>>,
    /// The clip ended with "go to black": show black instead of its last picture (once).
    black: Arc<AtomicBool>,
    sent_black: bool,
    black_polls: u32,
    size: (u32, u32),
    /// The black picture, made once (pictures share their pixels, so each send costs nothing).
    black_frame: Option<Frame>,
}

impl VideoSource for SharedVideo {
    fn poll(&mut self, now: Micros) -> Option<Frame> {
        if self.black.load(Ordering::Relaxed) {
            // Send the black picture again every so often: it costs a picture's worth of memory and
            // an upload, and a missed one (a tick that drew the last picture) would show.
            self.black_polls += 1;
            if self.sent_black && !self.black_polls.is_multiple_of(8) {
                return None;
            }
            self.sent_black = true;
            let size = self.size;
            let mut f = self
                .black_frame
                .get_or_insert_with(|| Frame::solid(size.0, size.1, [0, 0, 0, 255], now))
                .clone();
            f.pts = now;
            return Some(f);
        }
        self.sent_black = false;
        self.black_polls = 0;
        self.src.try_lock().ok()?.poll(now)
    }
    fn size(&self) -> Option<(u32, u32)> {
        self.src.lock().ok()?.size()
    }
    fn describe(&self) -> String {
        self.src
            .lock()
            .map(|s| s.describe())
            .unwrap_or_else(|_| "clip".into())
    }
}

/// A clip's sound source the host keeps a handle to (to prime it). The audio thread never waits:
/// a busy lock is a short read.
struct SharedAudio(Arc<Mutex<ClipAudio>>);

impl ClipAudioSource for SharedAudio {
    fn read(&mut self, start_frame: u64, out: &mut [f32]) -> usize {
        match self.0.try_lock() {
            Ok(mut a) => a.read(start_frame, out),
            Err(_) => 0,
        }
    }
    fn duration_frames(&self) -> u64 {
        self.0.lock().map(|a| a.duration_frames()).unwrap_or(0)
    }
}

struct Open {
    video: Option<Arc<Mutex<ClipSource>>>,
    audio: Option<Arc<Mutex<ClipAudio>>>,
    pos: Option<Arc<ClipPosition>>,
    black: Arc<AtomicBool>,
    /// Primed at the start (idle) already.
    primed: bool,
}

/// The clips the host has open.
#[derive(Default)]
pub struct ClipHost {
    open: HashMap<String, Open>,
    /// Clips whose file could not be opened (said once).
    failed: HashMap<String, String>,
}

impl ClipHost {
    /// Whether a clip's first pictures and sound are decoded and waiting (true for a clip that is
    /// not open here, so nothing is ever shown as preparing for good).
    pub fn ready(&self, id: &str) -> bool {
        let Some(o) = self.open.get(id) else {
            return true;
        };
        let v = o
            .video
            .as_ref()
            .and_then(|v| v.lock().ok().map(|s| s.video().ready_to_play()))
            .unwrap_or(true);
        let a = o
            .audio
            .as_ref()
            .and_then(|a| a.lock().ok().map(|a| a.ready_to_play()))
            .unwrap_or(true);
        v && a
    }

    /// Blocks until a clip's decoders have its pictures up to `pos_us` and its sound ready (or
    /// `ms` pass), for a test that steps a virtual clock; `true` for a clip that is not open here.
    pub fn wait_decoded(&self, id: &str, pos_us: Micros, ms: u64) -> bool {
        let Some(o) = self.open.get(id) else {
            return true;
        };
        let v = o
            .video
            .as_ref()
            .and_then(|v| v.lock().ok().map(|s| s.video().wait_decoded_to(pos_us, ms)))
            .unwrap_or(true);
        let a = o
            .audio
            .as_ref()
            .and_then(|a| a.lock().ok().map(|a| a.wait_ready(4_800, ms)))
            .unwrap_or(true);
        v && a
    }

    /// How many times the render tick went to a clip's sound decoder lock so far (see
    /// `ClipAudio::lock_stats`), if the clip is open and has sound.
    pub fn audio_lock_takes(&self, id: &str) -> Option<u64> {
        let a = self.open.get(id)?.audio.as_ref()?;
        Some(a.lock().ok()?.lock_stats().0)
    }

    /// Whether a clip is open here (its decoders hold the file).
    pub fn is_open(&self, id: &str) -> bool {
        self.open.contains_key(id)
    }

    /// Close every clip the show no longer has: its decoders (and so the file) are let go, its
    /// picture source and its sound input are taken away. A tick does this; a removal does it at
    /// once, so the file can be deleted right after.
    pub fn close_gone(&mut self, video: &mut VideoEngine, audio: &Mutex<AudioEngine>) {
        let gone: Vec<String> = self
            .open
            .keys()
            .filter(|id| {
                !video
                    .studio
                    .project()
                    .sources
                    .iter()
                    .any(|s| s.id == **id && matches!(s.kind, SourceKind::Media { .. }))
            })
            .cloned()
            .collect();
        for id in gone {
            self.open.remove(&id);
            video.remove_source(&id);
            if let Ok(mut a) = audio.lock() {
                a.remove_clip(&id);
            }
        }
        self.failed.retain(|id, _| {
            video
                .studio
                .project()
                .sources
                .iter()
                .any(|s| s.id == *id && matches!(s.kind, SourceKind::Media { .. }))
        });
    }

    /// Why a clip could not be opened, if it could not.
    pub fn problem(&self, id: &str) -> Option<&str> {
        self.failed.get(id).map(String::as_str)
    }

    /// One tick: open clips the show has gained, close those it lost, and make the picture and the
    /// sound follow the show's clip clocks. Called with the show's time.
    pub fn sync(
        &mut self,
        video: &mut VideoEngine,
        audio: &Mutex<AudioEngine>,
        now: Micros,
        log: &dyn Fn(&str),
    ) {
        let canvas = {
            let c = &video.studio.project().canvas;
            (c.width, c.height)
        };
        let wanted: Vec<(String, String, String)> = video
            .studio
            .project()
            .sources
            .iter()
            .filter_map(|s| match &s.kind {
                SourceKind::Media { path, .. } => {
                    Some((s.id.clone(), s.name.clone(), path.clone()))
                }
                _ => None,
            })
            .collect();
        self.close_gone(video, audio);
        self.failed
            .retain(|id, _| wanted.iter().any(|(w, _, _)| w == id));
        // Open what it has gained.
        for (id, name, path) in &wanted {
            if self.open.contains_key(id) || self.failed.contains_key(id) {
                continue;
            }
            match Clip::open(Path::new(path)) {
                Ok(clip) => {
                    let mut open = Open {
                        video: None,
                        audio: None,
                        pos: None,
                        black: Arc::new(AtomicBool::new(false)),
                        primed: false,
                    };
                    if let Some(v) = clip.video {
                        let (src, pos) = ClipSource::new(v, name);
                        let shared = Arc::new(Mutex::new(src));
                        video.add_source(
                            id,
                            Box::new(SharedVideo {
                                src: shared.clone(),
                                black: open.black.clone(),
                                sent_black: false,
                                black_polls: 0,
                                size: canvas,
                                black_frame: None,
                            }),
                        );
                        open.video = Some(shared);
                        open.pos = Some(pos);
                    }
                    if let Some(a) = clip.audio {
                        let shared = Arc::new(Mutex::new(a));
                        if let Ok(mut eng) = audio.lock() {
                            if let Err(e) =
                                eng.add_clip(id, name, Box::new(SharedAudio(shared.clone())))
                            {
                                log(&format!("studio: clip {id} has no sound input: {e}"));
                            }
                        }
                        open.audio = Some(shared);
                    }
                    self.open.insert(id.clone(), open);
                }
                Err(e) => {
                    log(&format!(
                        "studio: could not open the clip {id} ({path}): {e}"
                    ));
                    self.failed.insert(id.clone(), e.to_string());
                }
            }
        }
        // Follow the show.
        let mut follow = Vec::new();
        for a in video.studio.clip_audio(now) {
            follow.push(ClipFollow {
                id: a.clip,
                playing: a.playing,
                position_us: a.position_us,
                volume: a.volume,
            });
        }
        if let Ok(mut eng) = audio.lock() {
            eng.follow_clips(&follow);
        }
        for (id, o) in self.open.iter_mut() {
            let view = video.studio.clip_view(id, now);
            let (state, position) = view
                .as_ref()
                .map_or((ClipState::Idle, 0), |v| (v.state, v.position_us));
            o.black
                .store(view.as_ref().is_some_and(|v| v.black), Ordering::Relaxed);
            if let Some(p) = &o.pos {
                p.set(position, state != ClipState::Idle || position > 0);
                // Ask the decoders themselves: a clip that is not on air is never polled for its
                // picture, so the health the poll leaves behind would read "preparing" for ever
                // (and the show holds the clip's clock while it does).
                let own = {
                    let v = o
                        .video
                        .as_ref()
                        .and_then(|v| v.lock().ok().map(|s| s.video().health()));
                    let a = o
                        .audio
                        .as_ref()
                        .and_then(|a| a.lock().ok().map(|a| a.health()));
                    match (v, a) {
                        (Some(v), Some(a)) => Some(v.worse(a)),
                        (v, a) => v.or(a),
                    }
                };
                // Tell the show whether the pictures are coming, so it holds the clip's clock
                // while it prepares and reports why it failed.
                use studio_core::media::ClipHealth as Core;
                use studio_video::clip::ClipHealth as Vid;
                let h = match own.unwrap_or_else(|| p.health()) {
                    Vid::Preparing => Core::Preparing,
                    Vid::Ready => Core::Ready,
                    Vid::Failed(why) => Core::Failed(why),
                };
                let _ = video.studio.set_clip_health(now, id, h);
            }
            // Armed: an idle clip keeps its start decoded, so it starts at once when taken.
            let idle = state == ClipState::Idle;
            if idle && !o.primed {
                if let Some(v) = &o.video {
                    if let Ok(s) = v.lock() {
                        s.video().prime(0);
                    }
                }
                if let Some(a) = &o.audio {
                    if let Ok(a) = a.lock() {
                        a.prime(0);
                    }
                }
                o.primed = true;
            } else if !idle {
                o.primed = false;
            }
        }
    }
}

#[allow(dead_code)]
fn _assert_send() {
    fn is_send<T: Send>() {}
    is_send::<ClipHost>();
}
