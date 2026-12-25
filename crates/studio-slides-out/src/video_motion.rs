//! A video file as a motion background. Decoding is the platform's job (Media Foundation on Windows,
//! AVFoundation on Apple, GStreamer on Linux); anything that can give "the picture at or before this
//! time" ([`IsoReader`], which the Windows MP4 reader implements) plays here, looping over a stated
//! duration. The latest picture is held, so repeated asks at the same time are free.

use std::sync::{Arc, Mutex};
use studio_slides::motion::MotionSource;
use studio_slides::Frame;
use studio_video::rerender::IsoReader;

pub struct VideoMotion<R: IsoReader + Send> {
    reader: Mutex<R>,
    length_ms: i64,
    last: Mutex<Option<(i64, Arc<Frame>)>>,
}

impl<R: IsoReader + Send> VideoMotion<R> {
    /// `length_ms` is the length of one pass of the video.
    pub fn new(reader: R, length_ms: i64) -> Self {
        VideoMotion {
            reader: Mutex::new(reader),
            length_ms: length_ms.max(1),
            last: Mutex::new(None),
        }
    }
}

impl<R: IsoReader + Send> MotionSource for VideoMotion<R> {
    fn frame_at(&self, ms: i64) -> Option<Arc<Frame>> {
        let t = ms.max(0) % self.length_ms;
        if let Some((at, f)) = self.last.lock().ok()?.as_ref() {
            if *at == t {
                return Some(f.clone());
            }
        }
        let vf = self.reader.lock().ok()?.frame_at(t as u64 * 1000)?;
        let f = Arc::new(Frame {
            width: vf.width,
            height: vf.height,
            rgba: vf.rgba.into(),
        });
        *self.last.lock().ok()? = Some((t, f.clone()));
        Some(f)
    }
    fn duration_ms(&self) -> i64 {
        self.length_ms
    }
}
