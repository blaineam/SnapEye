//! The presentation as a video source for the compositor: lyrics over camera (the transparent
//! `Fill` feed) or a whole deck that a luma key can sit over video (the `Main` feed). A frame is
//! produced only when the show actually changed, so an idle show costs nothing per tick.

use std::sync::{Arc, Mutex};

use studio_core::time::Micros;
use studio_slides::output::{render_feed, Feed};
use studio_slides::show::Show;
use studio_video::frame::Frame;
use studio_video::sources::VideoSource;

pub type SharedShow = Arc<Mutex<Show>>;

pub struct SlidesSource {
    show: SharedShow,
    feed: Feed,
    size: (u32, u32),
    last_seq: Option<u64>,
    name: String,
}

impl SlidesSource {
    pub fn new(show: SharedShow, feed: Feed, size: (u32, u32), name: &str) -> Self {
        SlidesSource {
            show,
            feed,
            size,
            last_seq: None,
            name: name.into(),
        }
    }
}

impl VideoSource for SlidesSource {
    fn poll(&mut self, now: Micros) -> Option<Frame> {
        let snap = self.show.lock().expect("show lock").snapshot();
        if self.last_seq == Some(snap.seq) {
            return None;
        }
        self.last_seq = Some(snap.seq);
        let f = render_feed(&self.feed, &snap, self.size.0, self.size.1, 0);
        Some(Frame::new(f.width, f.height, f.rgba, now))
    }
    fn size(&self) -> Option<(u32, u32)> {
        Some(self.size)
    }
    fn describe(&self) -> String {
        self.name.clone()
    }
}
