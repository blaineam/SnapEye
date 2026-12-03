//! NDI out through `studio-io`'s dynamically loaded runtime (never linked or bundled). The `Fill`
//! feed carries straight alpha, so a receiver can key lyrics over its own video; `Main` is opaque.

use studio_io::ndi::{NdiError, NdiRuntime, NdiSender};
use studio_slides::output::{OutputError, PresentationOutput};
use studio_slides::Frame;

pub struct NdiOutput {
    name: String,
    size: (u32, u32),
    sender: NdiSender,
    last: Option<Vec<u8>>,
    pub frame_rate: (u32, u32),
}

impl NdiOutput {
    pub fn new(rt: &NdiRuntime, name: &str, size: (u32, u32)) -> Result<Self, NdiError> {
        Ok(NdiOutput {
            name: name.into(),
            size,
            sender: rt.sender(name)?,
            last: None,
            frame_rate: (30, 1),
        })
    }

    pub fn connections(&self) -> i32 {
        self.sender.connections()
    }

    /// Send the last slide again. NDI receivers expect a steady stream, so the app calls this about
    /// every 100 ms between slide changes.
    pub fn keepalive(&mut self) -> Result<(), OutputError> {
        let Some(bgra) = self.last.clone() else {
            return Ok(());
        };
        self.send(&bgra)
    }

    fn send(&mut self, bgra: &[u8]) -> Result<(), OutputError> {
        self.sender
            .send_video(self.size.0, self.size.1, self.frame_rate, bgra, None)
            .map_err(|e| OutputError::Failed(e.to_string()))
    }
}

pub fn rgba_to_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    for p in out.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    out
}

impl PresentationOutput for NdiOutput {
    fn label(&self) -> String {
        format!(
            "NDI \"{}\" ({} receivers)",
            self.name,
            self.sender.connections()
        )
    }
    fn size(&self) -> (u32, u32) {
        self.size
    }
    fn present(&mut self, frame: &Frame, _seq: u64) -> Result<(), OutputError> {
        let bgra = rgba_to_bgra(&frame.rgba);
        self.send(&bgra)?;
        self.last = Some(bgra);
        Ok(())
    }
}
