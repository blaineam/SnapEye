//! A re-render brings a media clip back from its own file, following the clip events the edit list
//! kept: play, pause, seek, loop, end (with the black option).

use studio_core::edit::{EditList, MediaEvent, MediaOp};
use studio_core::media::OnEnd;
use studio_core::project::Project;
use studio_core::scene::{Source, SourceKind};
use studio_core::time::Fps;
use studio_video::clip::VideoDecoder;
use studio_video::rerender_media::{MediaReel, OpenMedia};
use studio_video::Frame;

/// 50 pictures at 25 fps (2 s); the first byte of each is its number.
struct Counter {
    n: u64,
}

impl VideoDecoder for Counter {
    fn seek(&mut self, to_us: u64) {
        self.n = to_us / 40_000;
    }
    fn next(&mut self) -> Option<Frame> {
        if self.n >= 50 {
            return None;
        }
        let mut px = vec![0u8; 4 * 4 * 4];
        px[0] = self.n as u8;
        px[3] = 255;
        let f = Frame::new(4, 4, px, self.n * 40_000);
        self.n += 1;
        Some(f)
    }
}

fn open() -> OpenMedia {
    Box::new(|_| {
        Some((
            Box::new(Counter { n: 0 }) as Box<dyn VideoDecoder>,
            2_000_000,
        ))
    })
}

fn project(looped: bool, on_end: OnEnd, start: u64, end: Option<u64>) -> Project {
    let mut p = Project::new("t");
    p.sources.push(Source {
        id: "bumper".into(),
        name: "bumper".into(),
        kind: SourceKind::Media {
            path: "/x.mp4".into(),
            looped,
            start_at_us: start,
            end_at_us: end,
            volume: 1.0,
            audio: true,
            on_end,
            play_on_take: true,
        },
    });
    p
}

fn ev(list: &mut EditList, at: u64, op: MediaOp) {
    list.record_media(MediaEvent {
        at,
        clip: "bumper".into(),
        op,
    });
}

fn num(f: &Option<Frame>) -> Option<u8> {
    f.as_ref().map(|f| f.rgba[0])
}

#[test]
fn the_picture_follows_play_pause_seek_and_stop() {
    let p = project(false, OnEnd::Hold, 0, None);
    let mut reel = MediaReel::for_project(&p, &open()).pop().expect("a reel");
    let mut list = EditList::new(Fps::F25);
    ev(&mut list, 1_000_000, MediaOp::Play { position_us: 0 });
    ev(
        &mut list,
        1_400_000,
        MediaOp::Pause {
            position_us: 400_000,
        },
    );
    ev(
        &mut list,
        2_000_000,
        MediaOp::Seek {
            position_us: 1_000_000,
        },
    );
    ev(
        &mut list,
        3_000_000,
        MediaOp::Play {
            position_us: 1_000_000,
        },
    );
    ev(&mut list, 3_200_000, MediaOp::Stop);
    assert_eq!(
        num(&reel.picture_at(&list, 500_000)),
        None,
        "before the clip played"
    );
    assert_eq!(num(&reel.picture_at(&list, 1_000_000)), Some(0));
    assert_eq!(num(&reel.picture_at(&list, 1_200_000)), Some(5), "0.2 s in");
    assert_eq!(
        num(&reel.picture_at(&list, 1_400_000)),
        Some(10),
        "paused at 0.4 s"
    );
    assert_eq!(
        num(&reel.picture_at(&list, 1_900_000)),
        Some(10),
        "still held"
    );
    assert_eq!(
        num(&reel.picture_at(&list, 2_100_000)),
        Some(25),
        "seeked to 1.0 s, paused"
    );
    assert_eq!(
        num(&reel.picture_at(&list, 3_080_000)),
        Some(27),
        "playing from 1.0 s: 1.08 s"
    );
    // Going back in time (a scrub) decodes again from there.
    assert_eq!(num(&reel.picture_at(&list, 1_200_000)), Some(5));
    assert_eq!(
        num(&reel.picture_at(&list, 3_300_000)),
        None,
        "stopped: nothing new"
    );
}

#[test]
fn a_looping_clip_wraps_into_its_range_and_an_ended_one_can_go_black() {
    // A loop over 0.4 s .. 1.2 s.
    let p = project(true, OnEnd::Hold, 400_000, Some(1_200_000));
    let mut reel = MediaReel::for_project(&p, &open()).pop().unwrap();
    let mut list = EditList::new(Fps::F25);
    ev(
        &mut list,
        0,
        MediaOp::Play {
            position_us: 400_000,
        },
    );
    // 0.8 s later it has played the whole range once: back at the start of it.
    assert_eq!(num(&reel.picture_at(&list, 0)), Some(10));
    assert_eq!(num(&reel.picture_at(&list, 400_000)), Some(20));
    assert_eq!(
        num(&reel.picture_at(&list, 800_000)),
        Some(10),
        "wrapped to 0.4 s"
    );
    assert_eq!(num(&reel.picture_at(&list, 1_200_000)), Some(20));

    // A clip that ends with black.
    let p = project(false, OnEnd::Black, 0, None);
    let mut reel = MediaReel::for_project(&p, &open()).pop().unwrap();
    let mut list = EditList::new(Fps::F25);
    ev(&mut list, 0, MediaOp::Play { position_us: 0 });
    ev(
        &mut list,
        2_000_000,
        MediaOp::Ended {
            position_us: 2_000_000,
        },
    );
    assert!(num(&reel.picture_at(&list, 1_000_000)).is_some());
    let end = reel
        .picture_at(&list, 2_100_000)
        .expect("a picture at the end");
    assert!(
        end.rgba.chunks(4).all(|p| p[..3] == [0, 0, 0]),
        "black after the end"
    );
    // Hold keeps the last picture instead.
    let p = project(false, OnEnd::Hold, 0, None);
    let mut reel = MediaReel::for_project(&p, &open()).pop().unwrap();
    let held = reel.picture_at(&list, 2_100_000).expect("a picture");
    assert_eq!(held.rgba[0], 49, "the last picture is held");
}

#[test]
fn a_clip_that_cannot_be_opened_is_left_out() {
    let p = project(false, OnEnd::Hold, 0, None);
    let none: OpenMedia = Box::new(|_| None);
    assert!(MediaReel::for_project(&p, &none).is_empty());
}
