//! The program delay buffer: timing, A/V alignment on the shared clock, and the memory bound.

use studio_core::time::{ms, secs, Fps};
use studio_video::delay::{DelayBuffer, DelayEvent, DeltaRleCodec, RawCodec, SegmentCodec};
use studio_video::sources::{TestPattern, VideoSource};
use studio_video::Frame;

fn pattern(w: u32, h: u32) -> TestPattern {
    TestPattern::new(w, h, Fps::F25)
}

#[test]
fn frames_come_out_exactly_one_delay_later() {
    let mut tp = pattern(64, 36);
    let mut buf = DelayBuffer::new(secs(5), 64 << 20, 8, Box::new(DeltaRleCodec));
    let mut first_out = None;
    let mut count = 0;
    for step in 0..(25 * 12) {
        let now = Fps::F25.time_of(step);
        buf.push(tp.poll(now).unwrap()).unwrap();
        if let Some(f) = buf.pop(now).unwrap() {
            // The picture on screen now was captured exactly `delay` ago.
            assert_eq!(
                f.pts + secs(5),
                now,
                "a picture is shown one delay after capture"
            );
            assert_eq!(TestPattern::read_counter(&f), Fps::F25.frame_at(f.pts));
            first_out.get_or_insert(now);
            count += 1;
        }
    }
    assert_eq!(first_out, Some(secs(5)));
    assert_eq!(count, 25 * 7, "no frame lost or repeated after the delay");
}

#[test]
fn nothing_is_shown_before_the_delay_has_passed() {
    let mut buf = DelayBuffer::new(secs(10), 1 << 20, 4, Box::new(RawCodec));
    for i in 0..10 {
        buf.push(Frame::solid(4, 4, [i, 0, 0, 255], ms(100) * u64::from(i)))
            .unwrap();
        assert!(buf.pop(ms(100) * u64::from(i)).unwrap().is_none());
    }
}

#[test]
fn the_delay_can_change_while_running_and_is_capped_at_thirty_seconds() {
    let mut buf = DelayBuffer::new(secs(5), 1 << 24, 4, Box::new(DeltaRleCodec));
    buf.set_delay(secs(90));
    assert_eq!(buf.delay_us(), secs(30));
    buf.set_delay(secs(7));
    assert_eq!(buf.delay_us(), secs(7));
}

#[test]
fn out_of_order_frames_are_refused() {
    let mut buf = DelayBuffer::new(secs(1), 1 << 20, 4, Box::new(RawCodec));
    buf.push(Frame::solid(2, 2, [0; 4], 100)).unwrap();
    assert!(buf.push(Frame::solid(2, 2, [0; 4], 50)).is_err());
}

#[test]
fn codecs_round_trip_exactly() {
    let tp = pattern(48, 27);
    let frames: Vec<Frame> = (0..20).map(|i| tp.frame_number(i)).collect();
    for mut c in [
        Box::new(RawCodec) as Box<dyn SegmentCodec>,
        Box::new(DeltaRleCodec),
    ] {
        let bytes = c.encode(&frames).unwrap();
        assert_eq!(c.decode(&bytes).unwrap(), frames, "{}", c.name());
    }
    // Truncated data is an error, not a panic.
    let mut c = DeltaRleCodec;
    let bytes = c.encode(&frames).unwrap();
    assert!(c.decode(&bytes[..bytes.len() / 2]).is_err());
}

#[test]
fn compression_makes_thirty_seconds_of_slides_cheap() {
    // 30 s of a mostly still scene at 1280x720, 25 fps, in a 64 MiB budget: raw would be 2.7 GB.
    let mut buf = DelayBuffer::new(secs(30), 64 << 20, 4, Box::new(DeltaRleCodec));
    let mut peak = 0;
    for i in 0..(25 * 40) {
        let mut f = Frame::solid(1280, 720, [20, 20, 40, 255], Fps::F25.time_of(i));
        // A small moving block: the only change from frame to frame.
        for y in 100..140 {
            for x in 0..40 {
                let xx = ((i as usize * 4) % 1200) + x;
                let o = (y * 1280 + xx) * 4;
                f.rgba[o..o + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        buf.push(f).unwrap();
        peak = peak.max(buf.bytes_used());
        let _ = buf.pop(Fps::F25.time_of(i)).unwrap();
    }
    assert!(peak <= 64 << 20, "peak {peak}");
    assert!(buf.take_events().is_empty(), "nothing had to be dropped");
}

#[test]
fn memory_never_exceeds_the_budget_and_the_delay_shrinks_instead() {
    // Noisy pictures do not compress; a tiny budget must still hold.
    let budget = 600_000;
    let mut buf = DelayBuffer::new(secs(30), budget, 4, Box::new(DeltaRleCodec));
    let mut seed = 1u32;
    let mut shrunk = false;
    for i in 0..400u64 {
        let rgba: Vec<u8> = (0..64 * 36 * 4)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as u8
            })
            .collect();
        buf.push(Frame::new(64, 36, rgba, Fps::F25.time_of(i)))
            .unwrap();
        // The only unavoidable overshoot is the group being collected (4 raw frames).
        assert!(buf.bytes_used() <= budget, "step {i}: {}", buf.bytes_used());
        let _ = buf.pop(Fps::F25.time_of(i)).unwrap();
        for e in buf.take_events() {
            let DelayEvent::Shrunk { effective_delay_us } = e;
            assert!(effective_delay_us < secs(30));
            shrunk = true;
        }
    }
    assert!(shrunk, "the budget was reached and said so");
}
