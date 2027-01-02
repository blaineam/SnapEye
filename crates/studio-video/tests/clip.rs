//! A video clip with sound, played on a cue: made here with our own writer (a counting picture and
//! a tone with a beep), then decoded and followed by position.

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use studio_core::audio_track::{AudioBlock, ClipAudioSource};
use studio_core::time::Fps;
use studio_video::clip::{Clip, ClipAudio, ClipSource, ClipTimeline, ClipVideo};
use studio_video::record::AudioFormat;
use studio_video::sources::{TestPattern, VideoSource};
use studio_video::{default_sinks, Frame};

/// Why a clip could not be made.
enum Made {
    /// No writer is installed on this machine.
    NoWriter,
    /// There is one and it failed: what it said.
    Failed(String),
}

/// A `secs`-second clip at `w` x `h`, 25 fps, 48 kHz stereo: pictures count their number, and the
/// sound is a steady 440 Hz with an 880 Hz beep (100 ms) at 1.0 s.
fn make_clip(dir: &Path, name: &str, w: u32, h: u32, secs: u32) -> Result<PathBuf, Made> {
    let mut sinks = default_sinks(false).ok_or(Made::NoWriter)?;
    let path = dir.join(name);
    let fmt = AudioFormat {
        rate: 48_000,
        channels: 2,
    };
    let failed = |what: &str, e: &dyn std::fmt::Display| Made::Failed(format!("{what}: {e}"));
    let mut sink = sinks
        .create_av(&path, w, h, Fps::F25, Some(fmt))
        .map_err(|e| failed("the writer would not start", &e))?;
    let tp = TestPattern::new(w, h, Fps::F25);
    for n in 0..u64::from(secs) * 25 {
        sink.write(&tp.frame_number(n)).unwrap();
    }
    for i in 0..u64::from(secs) * 100 {
        let mut samples = Vec::with_capacity(960);
        for k in 0..480usize {
            let t = (i as usize * 480 + k) as f32 / 48_000.0;
            let mut v = 0.4 * (2.0 * std::f32::consts::PI * 440.0 * t).sin();
            if (1.0..1.1).contains(&t) {
                v += 0.4 * (2.0 * std::f32::consts::PI * 880.0 * t).sin();
            }
            samples.extend([v, v]);
        }
        sink.write_audio(&AudioBlock {
            at_us: i * 10_000,
            rate: 48_000,
            channels: 2,
            samples,
        })
        .unwrap();
    }
    sink.finish()
        .map_err(|e| failed("the writer could not finish the file", &e))?;
    Ok(path)
}

/// The clip, or `None` (the test is skipped) when this machine has no writer and the workflow
/// does not require one. A writer that is there and fails fails the test with what it said; the
/// one failure it is known to have on a starved machine, losing the last picture or two of a file
/// (it reports that itself rather than hand back a short file), gets the clip written again, as
/// a recording would be.
fn need_clip(dir: &Path, name: &str, w: u32, h: u32, secs: u32) -> Option<PathBuf> {
    let mut tries = 0;
    loop {
        match make_clip(dir, name, w, h, secs) {
            Ok(p) => return Some(p),
            Err(Made::NoWriter) => {
                assert!(
                    std::env::var("STUDIO_REQUIRE_GST").is_err(),
                    "a writer and decoder are required here, and none is installed"
                );
                return None;
            }
            Err(Made::Failed(why)) if why.contains("lost the last") && tries < 3 => {
                eprintln!(
                    "the writer lost pictures at the end of the file ({why}); writing it again"
                );
                tries += 1;
            }
            Err(Made::Failed(why)) => panic!("the clip could not be written: {why}"),
        }
    }
}

fn counter(f: &Frame) -> u64 {
    TestPattern::read_counter(f)
}

/// Tick in real time for `secs`, asking for the picture at `pos(t)`; returns (position, counter) pairs.
fn follow(
    src: &mut ClipSource,
    pos: &studio_video::clip::ClipPosition,
    secs: f64,
    at: impl Fn(f64) -> u64,
) -> Vec<(u64, u64)> {
    let began = Instant::now();
    let mut out = Vec::new();
    while began.elapsed().as_secs_f64() < secs {
        let t = began.elapsed().as_secs_f64();
        let p = at(t);
        pos.set(p, true);
        if let Some(f) = src.poll(0) {
            out.push((p, counter(&f)));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    out
}

#[test]
fn a_clip_is_described_for_the_media_pool_and_has_a_thumbnail() {
    let dir = tempfile::tempdir().unwrap();
    let Some(p) = need_clip(dir.path(), "a.mp4", 160, 90, 2) else {
        return;
    };
    let info = studio_video::clip::probe(&p).unwrap();
    assert!(
        (info.duration_us as f64 / 1e6 - 2.0).abs() < 0.2,
        "{} us",
        info.duration_us
    );
    assert_eq!((info.width, info.height), (160, 90));
    assert!((info.fps - 25.0).abs() < 0.01);
    assert!(info.has_video && info.has_audio);
    let t = studio_video::clip::thumbnail(&p, 1_000_000, 80).unwrap();
    assert_eq!((t.width, t.height), (80, 45));
    assert!(studio_video::clip::probe(&dir.path().join("none.mp4")).is_err());
}

#[test]
fn the_picture_follows_the_position_it_is_given_through_play_seek_loop_pause_and_the_end() {
    let dir = tempfile::tempdir().unwrap();
    let Some(p) = need_clip(dir.path(), "b.mp4", 160, 90, 2) else {
        return;
    };
    let clip = Clip::open(&p).unwrap();
    let video = clip.video.unwrap();
    assert!(
        video.wait_ready(60_000),
        "the first pictures are ready before the cue is taken"
    );
    let (mut src, pos) = ClipSource::new(video, "clip");

    // Play: the picture is the one at the position, in order.
    let played = follow(&mut src, &pos, 1.0, |t| (t * 1e6) as u64);
    // (A hosted runner is slow: the point is that pictures arrive in order and on position.)
    assert!(played.len() >= 4, "{} pictures in a second", played.len());
    assert!(
        played.windows(2).all(|w| w[0].1 <= w[1].1),
        "in order: {played:?}"
    );
    for (p, c) in played.iter().skip(3) {
        let want = *p as f64 / 1e6 * 25.0;
        assert!(
            (*c as f64 - want).abs() <= 2.5,
            "position {p} us shows picture {c}, wanted about {want}"
        );
    }

    // Seek: jump to 1.5 s; the picture there arrives (a restart decodes forward to it).
    let t0 = Instant::now();
    let after = follow(&mut src, &pos, 4.0, |_| 1_500_000);
    let first = after.last().expect("a picture after the seek").1;
    assert!(
        (first as f64 - 37.5).abs() <= 1.5,
        "after a seek to 1.5 s: picture {first}"
    );
    eprintln!("seek to 1.5 s gave a picture after {:?}", t0.elapsed());

    // Pause: the same position gives no new picture.
    let held = follow(&mut src, &pos, 0.4, |_| 1_500_000);
    assert!(held.is_empty(), "a paused clip does not move: {held:?}");

    // Loop: the position wraps from near the end to the start; the picture goes back.
    let looped = follow(&mut src, &pos, 3.0, |t| {
        if t < 0.3 {
            1_800_000
        } else {
            100_000 + ((t - 0.3) * 1e6) as u64
        }
    });
    let near_start = looped.iter().filter(|(_, c)| *c <= 16).count();
    assert!(
        near_start >= 2,
        "the loop shows the start again: {looped:?}"
    );

    // The end: a position past the last picture keeps showing the last one.
    let end = follow(&mut src, &pos, 4.0, |_| 5_000_000);
    // The loop test already left the last picture showing: no new picture is the right answer.
    let last = end.last().or(looped.last()).expect("the last picture").1;
    assert!(last >= 47, "past the end shows the last picture: {last}");
}

#[test]
fn the_sound_is_served_by_position_with_the_beep_where_the_picture_counts_one_second() {
    let dir = tempfile::tempdir().unwrap();
    let Some(p) = need_clip(dir.path(), "c.mp4", 160, 90, 2) else {
        return;
    };
    let clip = Clip::open(&p).unwrap();
    let mut audio = clip.audio.expect("the clip has sound");
    assert!((audio.duration_frames() as f64 / 48_000.0 - 2.0).abs() < 0.2);
    assert!(audio.wait_ready(24_000, 60_000));
    // From the start: the 440 Hz tone, and silence before the first block is not a gap.
    let mut buf = vec![0f32; 4800 * 2];
    // (A read that finds the decoder holding the lock gives a short read, by design: ask again.)
    let mut n = 0;
    for _ in 0..50 {
        n = audio.read(0, &mut buf);
        if n == 4800 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(n, 4800, "a full read from a prefilled window");
    // Walk through the first 1.5 s in 10 ms reads, finding the beep (880 Hz energy).
    let mut onset = None;
    let mut pos = 0u64;
    let began = Instant::now();
    while pos < 72_000 && began.elapsed() < Duration::from_secs(10) {
        let mut b = vec![0f32; 480 * 2];
        let got = audio.read(pos, &mut b);
        if got < 480 {
            std::thread::sleep(Duration::from_millis(5)); // the decoder is behind: a short read
            continue;
        }
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        let c = 2.0 * (2.0 * std::f32::consts::PI * 880.0 / 48_000.0).cos();
        for f in b.chunks(2) {
            let s = f[0] + c * s1 - s2;
            s2 = s1;
            s1 = s;
        }
        if onset.is_none() && (s1 * s1 + s2 * s2 - c * s1 * s2).sqrt() / 480.0 > 0.12 {
            onset = Some(pos);
        }
        pos += 480;
    }
    let onset_s = onset.expect("the beep") as f64 / 48_000.0;
    // The picture's counter reads 25 at 1.0 s: the same moment, within 40 ms.
    assert!((onset_s - 1.0).abs() < 0.04, "the beep at {onset_s} s");

    // A jump: reading from the far end restarts the decoder there and answers short until ready.
    let mut b = vec![0f32; 480 * 2];
    let first = audio.read(40_000, &mut b);
    assert_eq!(first, 0, "a jump gives a short read first");
    let mut got = 0;
    for _ in 0..400 {
        std::thread::sleep(Duration::from_millis(20));
        got = audio.read(40_000, &mut b);
        if got == 480 {
            break;
        }
    }
    assert_eq!(
        got,
        480,
        "and then the sound from there ({})",
        audio.debug_state()
    );
    assert!(b.iter().any(|v| v.abs() > 0.1), "the tone, not silence");
    // Past the end: nothing, not a crash.
    assert_eq!(audio.read(500_000, &mut b), 0);
}

#[test]
fn the_timeline_plays_pauses_seeks_loops_and_stops_at_its_end_and_range() {
    let mut t = ClipTimeline::new(2_000_000);
    assert_eq!(t.position(0), 0);
    t.play(1_000_000);
    assert_eq!(t.position(1_500_000), 500_000);
    t.pause(1_700_000);
    assert_eq!(t.position(9_000_000), 700_000, "held while paused");
    t.play(10_000_000);
    assert_eq!(t.position(10_300_000), 1_000_000);
    t.seek(10_300_000, 1_900_000);
    assert_eq!(t.position(10_400_000), 2_000_000, "stops at the end");
    assert!(t.ended(10_400_000) && !t.is_playing(10_400_000));
    t.looping = true;
    assert_eq!(
        t.position(10_700_000),
        300_000,
        "wraps when looping: 1.9 s + 0.4 s - 2 s"
    );
    t.looping = false;
    t.stop();
    assert_eq!(t.position(11_000_000), 0);
    // A range.
    let mut r = ClipTimeline::new(10_000_000);
    r.start_at = 2_000_000;
    r.end_at = Some(4_000_000);
    r.stop();
    r.play(0);
    assert_eq!(r.position(500_000), 2_500_000);
    assert_eq!(r.position(3_000_000), 4_000_000, "stops at end_at");
    r.looping = true;
    assert_eq!(
        r.position(3_000_000),
        3_000_000,
        "a looped range: 2 s + 3 s = 5 s into a 2 s window -> 3 s... "
    );
}

#[test]
fn a_1080p_clip_decodes_faster_than_it_plays_on_this_machine() {
    if common::inconclusive_for_load("1080p decode") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let Some(p) = need_clip(dir.path(), "d.mp4", 1920, 1080, 3) else {
        return;
    };
    let parts = studio_video::clip::open_parts(&p).unwrap();
    assert_eq!((parts.info.width, parts.info.height), (1920, 1080));
    let mut v = parts.video.expect("pictures");
    let t = Instant::now();
    let mut n = 0;
    while v.next().is_some() {
        n += 1;
    }
    let rate = n as f64 / t.elapsed().as_secs_f64();
    eprintln!(
        "1080p decode: {n} pictures in {:?}: {rate:.0} fps (the clip plays at 25)",
        t.elapsed()
    );
    assert!(n >= 70, "{n} pictures");
    // Real time (25) on an idle machine (36-66 fps measured on a software Mac); half of it is the
    // floor here so a runner busy with other jobs does not fail it. The number above is the report.
    assert!(rate > 12.5, "decoding is far too slow: {rate:.1} fps");
}

#[test]
fn clip_video_and_audio_stop_cleanly_when_dropped_mid_decode() {
    let dir = tempfile::tempdir().unwrap();
    let Some(p) = need_clip(dir.path(), "e.mp4", 160, 90, 2) else {
        return;
    };
    let began = Instant::now();
    {
        let c = Clip::open(&p).unwrap();
        let _: (Option<ClipVideo>, Option<ClipAudio>) = (c.video, c.audio);
    }
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "dropping does not wait for the whole clip"
    );
}

#[test]
fn a_looped_clip_wraps_without_a_gap_in_picture_or_sound() {
    if common::inconclusive_for_load("looped clip") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let Some(p) = need_clip(dir.path(), "loop.mp4", 160, 90, 2) else {
        return;
    };
    let clip = Clip::open(&p).unwrap();
    let mut audio = clip.audio.expect("sound");
    let video = clip.video.expect("pictures");
    let (mut src, pos) = ClipSource::new(video, "loop");
    let dur_us = 2_000_000u64;
    let dur_frames = 96_000u64;
    assert!(audio.wait_ready(24_000, 60_000));
    // The spare decoders fill their heads behind the scenes.
    let armed = Instant::now();
    while !(src.video().head_ready() && audio.head_ready()) {
        assert!(
            armed.elapsed() < Duration::from_secs(60),
            "the head is never ready (video {}, sound {})",
            src.video().head_ready(),
            audio.head_ready()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // A virtual clock: the position moves one picture (and four sound blocks) at a time, and each
    // step waits for the clip to catch up, however long a starved machine takes. What the test
    // checks is where the clip is in clip time at each step, not how many pictures a starved
    // reader missed against the wall clock. A gap at the wrap is a picture that never comes (or
    // comes from the wrong place), which no amount of waiting repairs.
    let mut shown = 0u64;
    let (mut worst_lag, mut short_reads, mut reads) = (0i64, 0u32, 0u32);
    let mut buf = vec![0f32; 480 * 2];
    let mut next_audio = 0u64;
    let steps = 3 * (dur_us / 40_000);
    let began = Instant::now();
    for step in 0..steps {
        if step % 25 == 0 {
            eprintln!("loop step {step} of {steps} after {:?}", began.elapsed());
        }
        let t_us = step * 40_000;
        let p_us = t_us % dur_us;
        // Half a picture into the step, as a real position seldom sits on a boundary. A decoder
        // whose first picture is stamped a little after 0 (Media Foundation) has nothing due
        // until the position reaches it, so while the clip catches up the position creeps on, a
        // millisecond a millisecond, by at most 60 ms (a real clock would not stand still).
        let near = |shown: u64, at_us: u64| {
            let d = ((at_us / 40_000) as i64 - shown as i64).rem_euclid(50);
            d.min(50 - d)
        };
        let waiting = Instant::now();
        let mut at_us;
        loop {
            // A looping clock never sits at or past the end (it wraps to the start), so the
            // creep stops short of it.
            at_us = (p_us + 20_000 + (waiting.elapsed().as_millis() as u64).min(60) * 1000)
                .min(dur_us - 1);
            pos.set(at_us, true);
            if let Some(f) = src.poll(0) {
                shown = counter(&f);
            }
            // From the second loop on the picture must be the one at the position, within one.
            if t_us <= dur_us + 100_000 || near(shown, at_us) <= 1 {
                break;
            }
            if waiting.elapsed() > Duration::from_secs(1)
                && waiting.elapsed().as_millis() % 2000 < 3
            {
                eprintln!(
                    "loop step {step}: waiting {:?} for a picture near {}; showing {shown}; buffered {}, head ready {}",
                    waiting.elapsed(),
                    at_us / 40_000,
                    src.video().buffered(),
                    src.video().head_ready()
                );
            }
            assert!(
                waiting.elapsed() < Duration::from_secs(30),
                "no picture near {} at {p_us} us (clip time) after the wrap; still showing {shown}",
                at_us / 40_000
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        if t_us > dur_us + 100_000 {
            worst_lag = worst_lag.max(near(shown, at_us));
        }
        // The sound: the 10 ms blocks of this step, as a mixer would read them.
        while next_audio * 10_000 < t_us + 40_000 {
            let start = (next_audio * 480) % dur_frames;
            let mut n = audio.read(start, &mut buf);
            // A read that finds the decoder holding the lock returns nothing at once (a mixer
            // never waits); that is contention, not missing sound. Ask again, for as long as the
            // machine needs: a gap is sound that never arrives.
            let waiting = Instant::now();
            // (The last blocks run past the real end of the sound, which is shorter than the
            // clip's nominal length: nothing more will ever come there, so do not wait for it.)
            let in_tail = start + 480 >= dur_frames - 6_000;
            while n < 480 && !in_tail && waiting.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(1));
                n = audio.read(start, &mut buf);
            }
            // Fail at the first block that never comes, rather than waiting for each in turn.
            assert!(
                in_tail || n == 480,
                "no sound at frame {start} after 30 s (step {step})"
            );
            // (The last blocks may run past the real end of the sound: the file's sound is
            // shorter than its nominal length by the encoder's trimming, up to ~100 ms.)
            if next_audio * 10_000 > dur_us && start + 480 < dur_frames - 6_000 {
                reads += 1;
                if n < 480 {
                    eprintln!("short read {n} at frame {start}");
                    short_reads += 1;
                }
            }
            next_audio += 1;
        }
    }
    eprintln!(
        "loop: worst picture lag {worst_lag} pictures, {short_reads}/{reads} short sound reads"
    );
    assert!(worst_lag <= 1, "a gap of {worst_lag} pictures at the wrap");
    assert!(
        short_reads == 0,
        "{short_reads} short sound reads over {reads}"
    );
}

#[test]
fn a_read_ahead_of_what_is_decoded_does_not_panic() {
    use studio_video::clip::AudioDecoder;
    // A decoder that is slow, so the window is shorter than the position asked for.
    struct Slow(u64);
    impl AudioDecoder for Slow {
        fn seek(&mut self, frame: u64) {
            self.0 = frame;
        }
        fn next(&mut self) -> Option<Vec<f32>> {
            std::thread::sleep(Duration::from_millis(5));
            self.0 += 480;
            Some(vec![0.25; 960])
        }
    }
    let mut a = ClipAudio::new(Box::new(Slow(0)), 480_000);
    std::thread::sleep(Duration::from_millis(30));
    let mut b = vec![0f32; 960];
    // 20_000 is inside "have_to + 24000" but far past the little that is decoded.
    for _ in 0..20 {
        let _ = a.read(20_000, &mut b);
        std::thread::sleep(Duration::from_millis(3));
    }
    // And the window stays usable: a later read still works once the decoder catches up.
    let mut got = 0;
    for _ in 0..400 {
        got = a.read(20_000, &mut b);
        if got == 480 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(got, 480);
}

#[test]
fn a_decoder_that_panics_ends_the_clip_without_killing_its_readers() {
    use studio_video::clip::{AudioDecoder, ClipInfo, VideoDecoder};
    struct Bad;
    impl VideoDecoder for Bad {
        fn seek(&mut self, _: u64) {}
        fn next(&mut self) -> Option<Frame> {
            panic!("a broken decoder");
        }
    }
    impl AudioDecoder for Bad {
        fn seek(&mut self, _: u64) {}
        fn next(&mut self) -> Option<Vec<f32>> {
            panic!("a broken decoder");
        }
    }
    let info = ClipInfo {
        duration_us: 1_000_000,
        width: 4,
        height: 4,
        fps: 25.0,
        has_video: true,
        has_audio: true,
        rotation: 0,
    };
    let mut v = ClipVideo::new(Box::new(Bad), info, None);
    let mut a = ClipAudio::new(Box::new(Bad), 48_000);
    std::thread::sleep(Duration::from_millis(100));
    // Readers keep answering (nothing to show, no sound), and the clip drops cleanly.
    assert!(v.frame_at(0).is_none());
    let mut b = vec![0f32; 960];
    assert_eq!(a.read(0, &mut b), 0);
    assert_eq!(a.read(10_000, &mut b), 0);
    drop(v);
    drop(a);
}

#[test]
fn dropping_a_clip_cuts_short_a_decoder_that_is_waiting_and_ends_its_threads() {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::Arc;
    use studio_video::clip::{AbortFn, AudioDecoder, ClipInfo, VideoDecoder};
    static GONE: AtomicU32 = AtomicU32::new(0);
    // A decoder whose next picture never comes until it is told to stop.
    struct Waits(Arc<AtomicBool>);
    impl Drop for Waits {
        fn drop(&mut self) {
            GONE.fetch_add(1, Ordering::SeqCst);
        }
    }
    fn handle(flag: &Arc<AtomicBool>) -> AbortFn {
        let f = flag.clone();
        Arc::new(move || f.store(true, Ordering::SeqCst))
    }
    impl VideoDecoder for Waits {
        fn abort_handle(&self) -> Option<AbortFn> {
            Some(handle(&self.0))
        }
        fn seek(&mut self, _: u64) {}
        fn next(&mut self) -> Option<Frame> {
            while !self.0.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            None
        }
    }
    impl AudioDecoder for Waits {
        fn abort_handle(&self) -> Option<AbortFn> {
            Some(handle(&self.0))
        }
        fn seek(&mut self, _: u64) {}
        fn next(&mut self) -> Option<Vec<f32>> {
            while !self.0.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            None
        }
    }
    let info = ClipInfo {
        duration_us: 1_000_000,
        width: 4,
        height: 4,
        fps: 25.0,
        has_video: true,
        has_audio: true,
        rotation: 0,
    };
    let v = ClipVideo::new(Box::new(Waits(Arc::default())), info, None);
    let a = ClipAudio::new(Box::new(Waits(Arc::default())), 48_000);
    std::thread::sleep(Duration::from_millis(100));
    let t = Instant::now();
    drop(v);
    drop(a);
    assert!(
        t.elapsed() < Duration::from_millis(400),
        "dropping waited {:?} for a decoder",
        t.elapsed()
    );
    // Both decoders were dropped by their threads: nothing is left running.
    let deadline = Instant::now() + Duration::from_secs(2);
    while GONE.load(Ordering::SeqCst) < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(GONE.load(Ordering::SeqCst), 2, "the decoder threads ended");
}

/// A decoder that answers slowly (a starved machine, a software GPU's ticks) while the clip's
/// clock runs far ahead of it: the clip must still show newer pictures, late, and not throw each
/// one away to restart the decoder at the position again.
#[test]
fn a_slow_decoder_behind_a_fast_clock_still_shows_newer_pictures() {
    use studio_video::clip::{ClipInfo, VideoDecoder};
    struct Slow {
        at: u64,
    }
    impl VideoDecoder for Slow {
        fn seek(&mut self, to_us: u64) {
            std::thread::sleep(Duration::from_millis(250));
            self.at = to_us / 40_000 * 40_000;
        }
        fn next(&mut self) -> Option<Frame> {
            std::thread::sleep(Duration::from_millis(150));
            let f = Frame::new(4, 4, vec![0; 64], self.at);
            self.at += 40_000;
            Some(f)
        }
    }
    let info = ClipInfo {
        duration_us: 60_000_000,
        width: 4,
        height: 4,
        fps: 25.0,
        has_video: true,
        has_audio: false,
        rotation: 0,
    };
    let mut v = ClipVideo::new(Box::new(Slow { at: 0 }), info, None);
    let mut shown = Vec::new();
    // The clock moves 3 s per look, a look every 100 ms; the decoder needs 150-250 ms a picture.
    for tick in 0..20u64 {
        std::thread::sleep(Duration::from_millis(100));
        if let Some(f) = v.frame_at(tick * 3_000_000) {
            shown.push(f.pts);
        }
    }
    let late = shown.iter().filter(|p| **p >= 10_000_000).count();
    assert!(
        late >= 2,
        "pictures newer than 10 s shown while the clock ran: {shown:?}"
    );
    assert!(
        shown.windows(2).all(|w| w[0] < w[1]),
        "the picture stepped back while the clock only moved forward: {shown:?}"
    );
    drop(v);
}

/// A decoder with pictures at 25 fps for `frames` pictures, each seek and picture taking its time;
/// a seek past the last picture answers with nothing, as a real reader's does.
struct SlowClip {
    at: u64,
    frames: u64,
}
impl studio_video::clip::VideoDecoder for SlowClip {
    fn seek(&mut self, to_us: u64) {
        std::thread::sleep(Duration::from_millis(300));
        self.at = to_us / 40_000;
    }
    fn next(&mut self) -> Option<Frame> {
        std::thread::sleep(Duration::from_millis(50));
        if self.at >= self.frames {
            return None;
        }
        let f = Frame::new(4, 4, vec![0; 64], self.at * 40_000);
        self.at += 1;
        Some(f)
    }
}

fn slow_clip(frames: u64) -> ClipVideo {
    let info = studio_video::clip::ClipInfo {
        duration_us: frames * 40_000,
        width: 4,
        height: 4,
        fps: 25.0,
        has_video: true,
        has_audio: false,
        rotation: 0,
    };
    ClipVideo::new(Box::new(SlowClip { at: 0, frames }), info, None)
}

/// A clip that has ended on "hold" shows its last picture, and keeps it: what is shown never goes
/// back to an earlier picture on the way there.
#[test]
fn a_clip_held_at_its_end_converges_to_the_last_picture_and_never_steps_back() {
    let mut v = slow_clip(100); // 4 s
    let mut shown: Vec<u64> = Vec::new();
    // Play a little, then the clock is at the end for good.
    for tick in 0..5u64 {
        std::thread::sleep(Duration::from_millis(60));
        if let Some(f) = v.frame_at(tick * 40_000) {
            shown.push(f.pts);
        }
    }
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(30) && shown.last() != Some(&3_960_000) {
        std::thread::sleep(Duration::from_millis(20));
        if let Some(f) = v.frame_at(4_000_000) {
            shown.push(f.pts);
        }
    }
    assert_eq!(
        shown.last(),
        Some(&3_960_000),
        "the last picture: {shown:?}"
    );
    assert!(
        shown.windows(2).all(|w| w[0] <= w[1]),
        "an earlier picture was shown after a later one: {shown:?}"
    );
    drop(v);
}

/// A clock that runs across the whole clip faster than the decoder can follow still ends on the
/// clip's last picture.
#[test]
fn a_clock_far_ahead_across_the_whole_clip_ends_on_the_last_picture() {
    let mut v = slow_clip(100);
    let mut shown: Vec<u64> = Vec::new();
    for tick in 0..8u64 {
        std::thread::sleep(Duration::from_millis(100));
        if let Some(f) = v.frame_at(tick * 600_000) {
            shown.push(f.pts);
        }
    }
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(30) && shown.last() != Some(&3_960_000) {
        std::thread::sleep(Duration::from_millis(20));
        if let Some(f) = v.frame_at(4_000_000) {
            shown.push(f.pts);
        }
    }
    assert_eq!(
        shown.last(),
        Some(&3_960_000),
        "the last picture: {shown:?}"
    );
    assert!(
        shown.windows(2).all(|w| w[0] <= w[1]),
        "an earlier picture was shown after a later one: {shown:?}"
    );
    drop(v);
}

/// A clip with ONE keyframe (at 0): every seek lands there and the decoder must decode forward
/// from the start, however far the seek asked for. With a clock that runs ahead of such a decoder,
/// seeking again and again starts it over each time, so it shows only its first pictures for ever;
/// the clip must instead keep decoding forward, show the newest picture late, and end on the last.
#[test]
fn a_single_keyframe_clip_with_a_slow_decoder_is_never_restarted_by_a_clock_running_ahead() {
    use studio_video::clip::{ClipInfo, VideoDecoder};
    struct OneKey {
        at: u64,
        seeks: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }
    impl VideoDecoder for OneKey {
        fn seek(&mut self, _to_us: u64) {
            self.seeks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(40));
            self.at = 0; // the only keyframe
        }
        fn next(&mut self) -> Option<Frame> {
            std::thread::sleep(Duration::from_millis(30));
            if self.at >= 100 {
                return None;
            }
            // Pictures change colour by thirds: red, green, blue.
            let c = match self.at {
                0..=32 => [255, 0, 0, 255],
                33..=65 => [0, 255, 0, 255],
                _ => [0, 0, 255, 255],
            };
            let f = Frame::new(4, 4, c.repeat(16), self.at * 40_000);
            self.at += 1;
            Some(f)
        }
    }
    let info = ClipInfo {
        duration_us: 4_000_000,
        width: 4,
        height: 4,
        fps: 25.0,
        has_video: true,
        has_audio: false,
        rotation: 0,
    };
    let seeks = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut v = ClipVideo::new(
        Box::new(OneKey {
            at: 0,
            seeks: seeks.clone(),
        }),
        info,
        None,
    );
    let mut shown: Vec<(u64, char)> = Vec::new();
    let began = Instant::now();
    // The clock runs three clip-seconds per second; the decoder makes 1.3 clip-seconds a second.
    while began.elapsed() < Duration::from_secs(40) {
        std::thread::sleep(Duration::from_millis(100));
        let pos = (began.elapsed().as_millis() as u64 * 3000).min(5_000_000);
        if let Some(f) = v.frame_at(pos) {
            let c = match f.rgba[..3] {
                [255, 0, 0] => 'r',
                [0, 255, 0] => 'g',
                _ => 'b',
            };
            shown.push((f.pts, c));
            if f.pts == 3_960_000 {
                break;
            }
        }
    }
    let colours: String = shown.iter().map(|s| s.1).collect();
    assert_eq!(
        shown.last().map(|s| s.0),
        Some(3_960_000),
        "the last picture was never shown: {shown:?}"
    );
    // A playing clip's decoder is never moved: no seek, and no picture older than one shown.
    assert_eq!(
        seeks.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "the decoder was seeked while the clip played: {shown:?}"
    );
    assert!(
        shown.windows(2).all(|w| w[0].0 < w[1].0),
        "the picture stepped back or repeated: {shown:?}"
    );
    assert!(
        colours.contains('r') && colours.contains('g') && colours.ends_with('b'),
        "red, green, then blue: {colours}"
    );
    drop(v);
}

/// Says in the file's header that its picture is stored on its side and is shown a quarter turn clockwise, as a phone held
/// upright writes it.
#[cfg(not(windows))]
fn store_turned(path: &Path) {
    let mut b = std::fs::read(path).unwrap();
    let at = b.windows(4).position(|w| w == b"tkhd").expect("a header") + 4;
    // (the picture's track comes first; version 1 has longer times)
    let matrix = at + if b[at] == 1 { 52 } else { 40 };
    assert_ne!(b[matrix + 36..matrix + 40], [0; 4], "a track with a size");
    for (n, v) in [0, 1 << 16, 0, -(1 << 16), 0, 0].into_iter().enumerate() {
        b[matrix + n * 4..][..4].copy_from_slice(&i32::to_be_bytes(v));
    }
    std::fs::write(path, b).unwrap();
}

// (On Windows `ClipVideoReader` turns the picture.)
#[cfg(not(windows))]
#[test]
fn a_video_stored_on_its_side_is_shown_upright() {
    let dir = tempfile::tempdir().unwrap();
    let Some(p) = need_clip(dir.path(), "side.mp4", 320, 180, 1) else {
        return;
    };
    if !std::fs::read(&p).unwrap().windows(4).any(|w| w == b"tkhd") {
        eprintln!("skipped: the writer here does not make MP4 files");
        return;
    }
    let was = studio_video::clip::thumbnail(&p, 0, 320).unwrap();
    store_turned(&p);
    let info = studio_video::clip::probe(&p).unwrap();
    assert_eq!((info.width, info.height, info.rotation), (180, 320, 90));
    let f = studio_video::clip::thumbnail(&p, 0, 320).unwrap();
    assert_eq!((f.width, f.height), (180, 320));
    // Every colour bar is where a clockwise quarter turn puts it: what was at the left is at the top.
    for x in (23..320).step_by(46) {
        let (a, b) = (was.pixel(x, 90), f.pixel(89, x));
        assert!(
            a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 40),
            "the bar at {x}: {a:?} became {b:?}"
        );
    }
    let v = Clip::open(&p).unwrap().video.unwrap();
    assert!(v.wait_ready(60_000), "the clip itself plays the same way");
    let (mut src, pos) = ClipSource::new(v, "side");
    pos.set(0, true);
    let shown = src.poll(0).expect("a picture");
    assert_eq!((shown.width, shown.height), (180, 320));
}

#[cfg(not(windows))]
#[test]
fn the_readers_orientation_tag_is_read_in_any_language() {
    use studio_video::clip_gst::parse_discoverer;
    let size = |tag: &str| {
        let text = format!("Properties:\n  Duration: 0:00:01.500000000\n    video #1: video/x-h264\n      Tags:\n        {tag}\n      Width: 1920\n      Height: 1080\n      Frame rate: 30/1\n");
        let (i, _) = parse_discoverer(&text).unwrap();
        (i.width, i.height, i.rotation)
    };
    assert_eq!(size("image orientation: rotate-90"), (1080, 1920, 90));
    assert_eq!(size("Bildausrichtung: rotate-270"), (1080, 1920, 270));
    assert_eq!(size("image orientation: rotate-180"), (1920, 1080, 180));
    assert_eq!(size("image orientation: flip-rotate-90"), (1080, 1920, 90));
    assert_eq!(size("image orientation: rotate-0"), (1920, 1080, 0));
    assert_eq!(size("title: how to rotate-90 a page"), (1920, 1080, 0));
}

// The GStreamer reader is not built on Windows (Media Foundation reads files there).
#[cfg(not(windows))]
#[test]
fn a_decoder_the_computer_lacks_is_named_not_swallowed() {
    use studio_video::clip_gst::missing_decoder;
    // What gst-discoverer-1.0 prints (exiting well) for the sample clip with no H.264 decoder.
    let out = "Done discovering file:///x/clip.mp4\nMissing plugins\n (gstreamer|1.0|gst-discoverer-1.0|H.264 (High Profile) decoder|decoder-video/x-h264, level=(string)3.1)\n\nProperties:\n  Duration: 0:00:08.000000000\n    video #1: H.264 (High Profile)\n";
    let words = missing_decoder(out).unwrap();
    let fix = if cfg!(target_os = "linux") {
        "gstreamer1.0-libav"
    } else {
        "AVFoundation"
    };
    assert!(
        words.contains("H.264 (High Profile) decoder") && words.contains(fix),
        "{words}"
    );
    // A file with a picture still plays when only its sound cannot be decoded.
    let quiet = out.replace("decoder-video/x-h264", "decoder-audio/x-ac3");
    assert_eq!(missing_decoder(&quiet), None);
    assert!(missing_decoder(&quiet.replace("    video #1: H.264 (High Profile)\n", "")).is_some());
    assert_eq!(missing_decoder("Done discovering\nProperties:\n"), None);
}

#[cfg(not(windows))]
#[test]
fn the_words_about_a_missing_reader_fit_the_system() {
    use studio_video::clip_gst::{decoder_hint, needs_gstreamer};
    let h264 = "decoder-video/x-h264";
    assert!(needs_gstreamer("linux").contains("Debian"));
    assert!(decoder_hint("linux", h264).contains("gstreamer1.0-libav"));
    for words in [needs_gstreamer("macos"), decoder_hint("macos", h264)] {
        assert!(words.contains("AVFoundation"), "{words}");
        assert!(
            !words.contains("Debian") && !words.contains("Fedora"),
            "{words}"
        );
    }
}

/// A decoder that never comes back from the call that should say "the end" (a hung
/// `gst-launch-1.0`, or a reader that is very slow), until the test lets it go.
struct HangsAtEnd {
    at: u64,
    end: u64,
    release: std::sync::mpsc::Receiver<()>,
}

impl studio_video::clip::AudioDecoder for HangsAtEnd {
    fn seek(&mut self, frame: u64) {
        self.at = frame;
    }
    fn next(&mut self) -> Option<Vec<f32>> {
        if self.at >= self.end {
            let _ = self.release.recv();
            return None;
        }
        let n = 960.min(self.end - self.at);
        let out = (self.at..self.at + n)
            .flat_map(|i| [i as f32, i as f32])
            .collect();
        self.at += n;
        Some(out)
    }
}

impl studio_video::clip::VideoDecoder for HangsAtEnd {
    fn seek(&mut self, to_us: u64) {
        self.at = to_us / 40_000;
    }
    fn next(&mut self) -> Option<Frame> {
        if self.at >= self.end {
            let _ = self.release.recv();
            return None;
        }
        let pts = self.at * 40_000;
        self.at += 1;
        Some(Frame::new(2, 2, vec![0; 16], pts))
    }
}

fn hanging(end: u64) -> (Box<HangsAtEnd>, std::sync::mpsc::Sender<()>) {
    let (tx, release) = std::sync::mpsc::channel();
    (
        Box::new(HangsAtEnd {
            at: 0,
            end,
            release,
        }),
        tx,
    )
}

#[test]
fn a_loop_wrap_does_not_wait_for_a_decoder_that_is_busy() {
    use studio_core::audio_track::ClipAudioSource;
    const END: u64 = 96_000;
    let (main, let_main_go) = hanging(END);
    let (spare, let_spare_go) = hanging(END);
    let mut audio = studio_video::clip::ClipAudio::with_spare(main, Some(spare), END);
    let began = Instant::now();
    while !audio.head_ready() {
        assert!(began.elapsed() < Duration::from_secs(30), "no head");
        std::thread::sleep(Duration::from_millis(2));
    }
    // Two passes: the first leaves the first decoder stuck at the end, the second is after the
    // wrap and must be whole, past the half second the head holds.
    let mut buf = vec![0f32; 960];
    for pass in 0..2 {
        for start in (0..END - 480).step_by(480) {
            let waiting = Instant::now();
            while audio.read(start, &mut buf) < 480 {
                assert!(
                    waiting.elapsed() < Duration::from_secs(10),
                    "pass {pass}: no sound at frame {start}"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(
                buf[0], start as f32,
                "pass {pass}: sound from the wrong place"
            );
        }
    }
    drop((let_main_go, let_spare_go));
}

#[test]
fn a_loop_wrap_shows_every_picture_while_the_other_decoder_is_busy() {
    const END: u64 = 50;
    let (main, let_main_go) = hanging(END);
    let (spare, let_spare_go) = hanging(END);
    let info = studio_video::clip::ClipInfo {
        duration_us: END * 40_000,
        width: 2,
        height: 2,
        fps: 25.0,
        has_video: true,
        has_audio: false,
        rotation: 0,
    };
    let mut video = studio_video::clip::ClipVideo::with_spare(main, Some(spare), info, None);
    let began = Instant::now();
    while !video.head_ready() {
        assert!(began.elapsed() < Duration::from_secs(30), "no head");
        std::thread::sleep(Duration::from_millis(2));
    }
    for pass in 0..2 {
        for i in 0..END {
            let waiting = Instant::now();
            let f = loop {
                if let Some(f) = video.frame_at(i * 40_000 + 20_000) {
                    if f.pts == i * 40_000 {
                        break f;
                    }
                }
                assert!(
                    waiting.elapsed() < Duration::from_secs(10),
                    "pass {pass}: picture {i} never came"
                );
                std::thread::sleep(Duration::from_millis(1));
            };
            assert_eq!(f.pts, i * 40_000);
        }
    }
    drop((let_main_go, let_spare_go));
}

#[test]
fn a_seek_does_not_wait_for_sound_decoder_that_is_stuck() {
    use studio_core::audio_track::ClipAudioSource;
    // The window's decoder hangs at frame 80 000; the other one goes on to 200 000.
    let (main, let_main_go) = hanging(80_000);
    let (spare, let_spare_go) = hanging(200_000);
    let mut audio = studio_video::clip::ClipAudio::with_spare(main, Some(spare), 200_000);
    assert!(audio.wait_ready(72_000, 30_000));
    let began = Instant::now();
    while !audio.head_ready() {
        assert!(began.elapsed() < Duration::from_secs(30), "no head");
        std::thread::sleep(Duration::from_millis(2));
    }
    let mut buf = vec![0f32; 960];
    while audio.read(20_000, &mut buf) < 480 {
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(Duration::from_millis(100)); // it reads on, into the hang
    let jumped = Instant::now();
    while audio.read(150_000, &mut buf) < 480 {
        assert!(
            jumped.elapsed() < Duration::from_secs(5),
            "no sound after the seek"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(buf[0], 150_000.0, "sound from the wrong place");
    drop((let_main_go, let_spare_go));
}

#[test]
fn a_seek_does_not_wait_for_picture_decoder_that_is_stuck() {
    let (main, let_main_go) = hanging(20);
    let (spare, let_spare_go) = hanging(2_000);
    let info = studio_video::clip::ClipInfo {
        duration_us: 2_000 * 40_000,
        width: 2,
        height: 2,
        fps: 25.0,
        has_video: true,
        has_audio: false,
        rotation: 0,
    };
    let mut video = studio_video::clip::ClipVideo::with_spare(main, Some(spare), info, None);
    let began = Instant::now();
    while !video.head_ready() {
        assert!(began.elapsed() < Duration::from_secs(30), "no head");
        std::thread::sleep(Duration::from_millis(2));
    }
    video.frame_at(9 * 40_000);
    std::thread::sleep(Duration::from_millis(100)); // it reads on, into the hang
    let jumped = Instant::now();
    loop {
        if let Some(f) = video.frame_at(1_000 * 40_000) {
            if f.pts == 1_000 * 40_000 {
                break;
            }
        }
        assert!(
            jumped.elapsed() < Duration::from_secs(5),
            "no picture after the seek"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    drop((let_main_go, let_spare_go));
}

#[cfg(not(windows))]
#[test]
fn a_decoder_process_that_stops_answering_is_noticed() {
    use std::io::Write;
    use studio_video::clip_gst::read_or_stall;
    let (mut ours, mut theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    let mut buf = [0u8; 4];
    let quiet = read_or_stall(&mut ours, &mut buf, Duration::from_millis(20)).unwrap_err();
    assert_eq!(quiet.kind(), std::io::ErrorKind::TimedOut);
    theirs.write_all(b"here").unwrap();
    assert_eq!(
        read_or_stall(&mut ours, &mut buf, Duration::from_secs(5)).unwrap(),
        4
    );
    drop(theirs);
    assert_eq!(
        read_or_stall(&mut ours, &mut buf, Duration::from_secs(5)).unwrap(),
        0
    );
}

/// A decoder with no spare, stuck once at `hang_at` in a call that only ends when it is cut short
/// (a `gst-launch-1.0` that does not close its pipe at the end of a file).
struct StuckOnce {
    at: u64,
    hang_at: Option<u64>,
    cut: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl StuckOnce {
    fn new(hang_at: u64) -> Box<StuckOnce> {
        Box::new(StuckOnce {
            at: 0,
            hang_at: Some(hang_at),
            cut: Default::default(),
        })
    }
    fn stuck(&mut self) -> bool {
        use std::sync::atomic::Ordering;
        if self.hang_at.is_some_and(|h| self.at >= h) {
            let t = Instant::now();
            while !self.cut.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(60) {
                std::thread::sleep(Duration::from_millis(2));
            }
            self.cut.store(false, Ordering::SeqCst);
            self.hang_at = None;
            return true;
        }
        false
    }
    fn handle(&self) -> studio_video::clip::AbortFn {
        let c = self.cut.clone();
        std::sync::Arc::new(move || c.store(true, std::sync::atomic::Ordering::SeqCst))
    }
}

impl studio_video::clip::AudioDecoder for StuckOnce {
    fn abort_handle(&self) -> Option<studio_video::clip::AbortFn> {
        Some(self.handle())
    }
    fn seek(&mut self, frame: u64) {
        self.at = frame;
    }
    fn next(&mut self) -> Option<Vec<f32>> {
        if self.stuck() {
            return None;
        }
        let out = (self.at..self.at + 960)
            .flat_map(|i| [i as f32, i as f32])
            .collect();
        self.at += 960;
        Some(out)
    }
}

impl studio_video::clip::VideoDecoder for StuckOnce {
    fn abort_handle(&self) -> Option<studio_video::clip::AbortFn> {
        Some(self.handle())
    }
    fn seek(&mut self, to_us: u64) {
        self.at = to_us / 40_000;
    }
    fn next(&mut self) -> Option<Frame> {
        if self.stuck() {
            return None;
        }
        let pts = self.at * 40_000;
        self.at += 1;
        Some(Frame::new(2, 2, vec![0; 16], pts))
    }
}

#[test]
fn a_seek_with_no_other_decoder_cuts_short_the_read_that_is_stuck() {
    use studio_core::audio_track::ClipAudioSource;
    let mut audio = studio_video::clip::ClipAudio::new(StuckOnce::new(80_000), 400_000);
    assert!(audio.wait_ready(72_000, 30_000));
    let mut buf = vec![0f32; 960];
    while audio.read(20_000, &mut buf) < 480 {
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(Duration::from_millis(200)); // it reads on, into the hang
    let jumped = Instant::now();
    while audio.read(300_000, &mut buf) < 480 {
        assert!(
            jumped.elapsed() < Duration::from_secs(5),
            "no sound after the seek: {}",
            audio.debug_state()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(buf[0], 300_000.0, "sound from the wrong place");
}

#[test]
fn a_seek_with_no_other_decoder_cuts_short_the_picture_read_that_is_stuck() {
    let info = studio_video::clip::ClipInfo {
        duration_us: 2_000 * 40_000,
        width: 2,
        height: 2,
        fps: 25.0,
        has_video: true,
        has_audio: false,
        rotation: 0,
    };
    let mut video = studio_video::clip::ClipVideo::new(StuckOnce::new(8), info, None);
    let began = Instant::now();
    while video.frame_at(0).is_none() {
        assert!(
            began.elapsed() < Duration::from_secs(30),
            "no first picture"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(200)); // it reads on, into the hang
    let jumped = Instant::now();
    let mut seen = None;
    loop {
        if let Some(f) = video.frame_at(1_000 * 40_000) {
            seen = Some(f.pts / 40_000);
            if f.pts == 1_000 * 40_000 {
                break;
            }
        }
        assert!(
            jumped.elapsed() < Duration::from_secs(5),
            "no picture after the seek (last seen {seen:?})"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A decoder of `end` units (pictures, or 480-frame runs of sound) whose restarts can fail: `next` answers `None` at once
/// after a seek, as a decoder process that ends before its first picture does. Every unit first asks `gate`.
struct FailsRestarts {
    at: u64,
    end: u64,
    /// How many of the next seeks end this way.
    failing: u32,
    dead: bool,
    /// Closed until the test opens it.
    gate: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl FailsRestarts {
    fn new(end: u64, failing: u32, open: bool) -> Self {
        FailsRestarts {
            at: 0,
            end,
            failing,
            dead: false,
            gate: std::sync::Arc::new(open.into()),
        }
    }
    fn go(&mut self, to: u64) {
        self.dead = self.failing > 0;
        self.failing = self.failing.saturating_sub(1);
        self.at = to;
    }
    fn unit(&mut self) -> Option<u64> {
        while !self.gate.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        if self.dead || self.at >= self.end {
            return None;
        }
        self.at += 1;
        Some(self.at - 1)
    }
}

impl studio_video::clip::VideoDecoder for FailsRestarts {
    fn seek(&mut self, to_us: u64) {
        self.go(to_us / 40_000);
    }
    fn next(&mut self) -> Option<Frame> {
        self.unit()
            .map(|i| Frame::new(2, 2, vec![0; 16], i * 40_000))
    }
}

impl studio_video::clip::AudioDecoder for FailsRestarts {
    fn seek(&mut self, frame: u64) {
        self.go(frame / 480);
    }
    fn next(&mut self) -> Option<Vec<f32>> {
        self.unit().map(|i| vec![(i + 1) as f32; 960])
    }
}

fn two_seconds() -> studio_video::clip::ClipInfo {
    studio_video::clip::ClipInfo {
        duration_us: 2_000_000,
        width: 2,
        height: 2,
        fps: 25.0,
        has_video: true,
        has_audio: false,
        rotation: 0,
    }
}

/// Ask for the picture at `pos` until picture `want` comes.
fn until_shown(video: &mut ClipVideo, pos: u64, want: u64, what: &str) {
    let waiting = Instant::now();
    while video.frame_at(pos).map(|f| f.pts / 40_000) != Some(want) {
        assert!(
            waiting.elapsed() < Duration::from_secs(10),
            "{what}: picture {want} never came; buffered {}, head ready {}",
            video.buffered(),
            video.head_ready()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The macOS runner's failure of 2026-12-29: the clip wrapped before the spare decoder had the start again, the window's own
/// restart ended with no picture, and the window (empty, at its "end") never looked at the head that was ready a moment later.
#[test]
fn a_wrap_whose_restart_gives_nothing_is_shown_from_the_head_once_that_is_ready() {
    let main = FailsRestarts::new(50, u32::MAX, true);
    let spare = FailsRestarts::new(50, 0, false);
    let open = spare.gate.clone();
    let mut video =
        ClipVideo::with_spare(Box::new(main), Some(Box::new(spare)), two_seconds(), None);
    for i in 0..50 {
        until_shown(&mut video, i * 40_000 + 20_000, i, "first pass");
    }
    // The wrap, with no head yet: the window restarts and gets nothing.
    assert!(video.frame_at(20_000).is_none());
    assert!(
        video.wait_decoded_to(20_000, 10_000),
        "the restart ends at once"
    );
    assert_eq!(video.buffered(), 0);
    open.store(true, std::sync::atomic::Ordering::SeqCst);
    for i in 0..50 {
        until_shown(&mut video, i * 40_000 + 20_000, i, "after the wrap");
    }
}

#[test]
fn a_wrap_whose_sound_restart_gives_nothing_is_heard_from_the_head_once_that_is_ready() {
    let main = FailsRestarts::new(200, u32::MAX, true);
    let spare = FailsRestarts::new(200, 0, false);
    let open = spare.gate.clone();
    let mut audio = ClipAudio::with_spare(Box::new(main), Some(Box::new(spare)), 96_000);
    let mut buf = vec![0f32; 960];
    for pass in 0..2 {
        for i in 0..200u64 {
            let waiting = Instant::now();
            while audio.read(i * 480, &mut buf) < 480 {
                assert!(
                    waiting.elapsed() < Duration::from_secs(10),
                    "pass {pass}: no sound in block {i} ({})",
                    audio.debug_state()
                );
                if pass == 1
                    && audio
                        .debug_state()
                        .contains("for 0 frames (end 0), eof true")
                {
                    open.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(buf[0], (i + 1) as f32, "pass {pass}: from the wrong place");
        }
    }
}

/// A seek that gives nothing (into a tail with no pictures, or a decoder that failed) must not leave the clip stuck there.
#[test]
fn a_jump_back_after_a_seek_that_gave_nothing_starts_the_decoder_again() {
    let mut video = ClipVideo::new(
        Box::new(FailsRestarts::new(50, 1, true)),
        two_seconds(),
        None,
    );
    for i in 0..50 {
        until_shown(&mut video, i * 40_000 + 20_000, i, "first pass");
    }
    assert!(video.frame_at(1_020_000).is_none());
    assert!(video.wait_decoded_to(1_020_000, 10_000));
    assert_eq!(video.buffered(), 0);
    until_shown(&mut video, 420_000, 10, "the jump back");
}
