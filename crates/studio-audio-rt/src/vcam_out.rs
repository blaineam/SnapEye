//! The program as a microphone for other apps: the engine's program bus goes to a virtual audio
//! cable through `studio-vcam`'s `CableOut`. Which cable to use is `studio_vcam::cable::find_cable`.

use studio_vcam::cable_out::CableOut;

use crate::engine::ProgramSink;

impl ProgramSink for CableOut {
    fn push(&mut self, left: &[f32], right: &[f32]) {
        CableOut::push(self, left, right);
    }
}
