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
}

impl OutputSet {
    pub fn add(&mut self, role: OutputRole, s: Box<dyn OutputSurface>) {
        self.surfaces.push((role, s));
    }

    pub fn count(&self, role: OutputRole) -> usize {
        self.surfaces.iter().filter(|(r, _)| *r == role).count()
    }

    pub fn present(&mut self, role: OutputRole, frame: &Frame) {
        for (r, s) in &mut self.surfaces {
            if *r == role {
                s.present(frame);
            }
        }
    }

    pub fn close(&mut self, role: OutputRole) {
        self.surfaces.retain(|(r, _)| *r != role);
    }
}
