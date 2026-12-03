//! Output windows: the program, the preview and the sanctuary screens. A surface is anything that
//! can be shown a picture; Windows has a real window ([`crate::win::WinOutput`]) and tests use
//! [`MemoryOutput`].

use std::sync::{Arc, Mutex};

use crate::frame::Frame;

/// What an output shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OutputRole {
    /// The mix going out (and being recorded).
    Program,
    /// What the next switch will put on air.
    Preview,
    /// The screens the congregation sees: independent of the program, so slides can go to the
    /// sanctuary while the stream shows cameras.
    Sanctuary,
}

pub trait OutputSurface: Send {
    fn present(&mut self, frame: &Frame);
    fn describe(&self) -> String;
}

/// Pictures presented, kept in memory (tests, thumbnails).
#[derive(Clone, Default)]
pub struct MemoryOutput {
    pub frames: Arc<Mutex<Vec<Frame>>>,
}

impl OutputSurface for MemoryOutput {
    fn present(&mut self, frame: &Frame) {
        self.frames.lock().expect("output lock").push(frame.clone());
    }
    fn describe(&self) -> String {
        "memory".into()
    }
}

/// The outputs that are open, by role. A role can have several surfaces (two sanctuary screens).
#[derive(Default)]
pub struct OutputSet {
    surfaces: Vec<(OutputRole, Box<dyn OutputSurface>)>,
    /// Surfaces that want their own size (a stream, an NDI feed, a small preview): the program is
    /// always rendered at the canvas size and scaled for them here.
    sizes: Vec<Option<(u32, u32)>>,
}

impl OutputSet {
    pub fn add(&mut self, role: OutputRole, s: Box<dyn OutputSurface>) {
        self.surfaces.push((role, s));
        self.sizes.push(None);
    }

    /// Add a surface that gets the program scaled to `width` x `height`.
    pub fn add_sized(
        &mut self,
        role: OutputRole,
        s: Box<dyn OutputSurface>,
        width: u32,
        height: u32,
    ) {
        self.surfaces.push((role, s));
        self.sizes.push(Some((width, height)));
    }

    pub fn count(&self, role: OutputRole) -> usize {
        self.surfaces.iter().filter(|(r, _)| *r == role).count()
    }

    pub fn present(&mut self, role: OutputRole, frame: &Frame) {
        for ((r, s), size) in self.surfaces.iter_mut().zip(&self.sizes) {
            if *r == role {
                match size {
                    Some((w, h)) if (*w, *h) != (frame.width, frame.height) => {
                        s.present(&frame.scaled(*w, *h));
                    }
                    _ => s.present(frame),
                }
            }
        }
    }

    pub fn close(&mut self, role: OutputRole) {
        let keep: Vec<bool> = self.surfaces.iter().map(|(r, _)| *r != role).collect();
        let mut k = keep.iter();
        self.surfaces.retain(|_| *k.next().expect("one flag each"));
        let mut k = keep.iter();
        self.sizes.retain(|_| *k.next().expect("one flag each"));
    }
}

/// The virtual camera as an output: every presented picture goes into the camera's shared ring
/// (letterboxed to the camera's size), and the no-signal card takes over when pictures stop.
#[cfg(feature = "vcam")]
pub struct VcamOutput {
    session: studio_vcam::Session,
    last_tick: std::time::Instant,
    /// The last error from the ring, if any (for a status light).
    pub last_error: Option<String>,
}

#[cfg(feature = "vcam")]
impl VcamOutput {
    pub fn new(session: studio_vcam::Session) -> Self {
        VcamOutput {
            session,
            last_tick: std::time::Instant::now(),
            last_error: None,
        }
    }

    /// Housekeeping to call about ten times a second even when no pictures arrive, so the
    /// no-signal card appears when frames stop.
    pub fn tick(&mut self) {
        let now = std::time::Instant::now();
        if let Err(e) = self.session.tick(now) {
            self.last_error = Some(e.to_string());
        }
        self.last_tick = now;
    }

    pub fn frames_sent(&self) -> u64 {
        self.session.frames_sent
    }
}

#[cfg(feature = "vcam")]
impl OutputSurface for VcamOutput {
    fn present(&mut self, frame: &Frame) {
        let now = std::time::Instant::now();
        match self
            .session
            .send_rgba(&frame.rgba, frame.width, frame.height, now)
        {
            Ok(()) => self.last_error = None,
            Err(e) => self.last_error = Some(e.to_string()),
        }
        if now.duration_since(self.last_tick) >= std::time::Duration::from_millis(100) {
            self.tick();
        }
    }
    fn describe(&self) -> String {
        "virtual camera".into()
    }
}
