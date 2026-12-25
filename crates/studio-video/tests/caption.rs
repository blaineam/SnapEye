//! The caption layer: wrapping, timing, safe areas, golden images, the delay shift, and an
//! end-to-end recording of a known caption track.

use std::collections::HashMap;
use std::path::PathBuf;

use studio_core::edit::{EditList, Origin};
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{ms, secs, Fps};
use studio_video::caption::{wrap, CaptionCue, CaptionLayer, CaptionPosition, CaptionStyle};
use studio_video::delay::{DelayBuffer, DeltaRleCodec};
use studio_video::engine::Engine;
use studio_video::program::{Plan, Program};
use studio_video::record::{Manifest, MemoryFactory, MemoryStore, EDIT_LIST_NAME};
use studio_video::rerender::{self, IsoReader, MemoryIso};
use studio_video::sources::{encode_png, ScriptedSource, TestPattern, VideoSource};
use studio_video::{gpu_for_tests, Frame, SceneFx};

const W: u32 = 320;
const H: u32 = 180;

fn cue(s: u64, e: u64, t: &str) -> CaptionCue {
    CaptionCue {
        id: 0,
        start: s,
        end: e,
        text: t.into(),
    }
}

fn layer(cues: Vec<CaptionCue>) -> CaptionLayer {
    CaptionLayer {
        style: CaptionStyle::default(),
        cues,
        shift_us: 0,
    }
}

#[test]
fn text_wraps_to_the_width_and_keeps_the_newest_lines() {
    assert_eq!(
        wrap("one two three four", 9, 4),
        ["one two", "three", "four"]
    );
    assert_eq!(wrap("a b c d e f", 3, 2), ["c d", "e f"]);
    assert_eq!(wrap("abcdefghij", 4, 5), ["abcd", "efgh", "ij"]);
    assert!(wrap("   ", 10, 2).is_empty());
    assert_eq!(
        wrap("first line\nsecond line", 40, 2),
        ["first line", "second line"]
    );
}

#[test]
fn a_cue_fades_in_holds_and_fades_out() {
    let l = layer(vec![cue(secs(2), secs(5), "Hello")]);
    assert!(l.active(secs(2) - 1).is_none());
    assert_eq!(l.active(secs(2)).unwrap().1, 0.0);
    let half = l.active(secs(2) + ms(75)).unwrap().1;
    assert!((half - 0.5).abs() < 1e-3);
    assert_eq!(l.active(secs(3)).unwrap().1, 1.0);
    assert!((l.active(secs(5) - ms(75)).unwrap().1 - 0.5).abs() < 1e-3);
    assert!(l.active(secs(5)).is_none());
}

#[test]
fn the_delay_shifts_every_cue_later_and_a_growing_cue_replaces_itself() {
    let mut l = CaptionLayer::new(CaptionStyle::default(), secs(10));
    l.push(cue(secs(1), secs(2), "he"));
    l.push(cue(secs(1), secs(3), "hello there"));
    assert_eq!(l.cues.len(), 1);
    assert!(
        l.active(secs(2)).is_none(),
        "not before the delay has passed"
    );
    assert_eq!(l.active(secs(12)).unwrap().0.text, "hello there");
    let r = l.rebased(ms(500));
    assert_eq!(r.cues[0].start, ms(500));
}

#[test]
fn captions_stay_inside_the_safe_area_in_every_position() {
    for pos in [
        CaptionPosition::Bottom,
        CaptionPosition::Middle,
        CaptionPosition::Top,
    ] {
        let mut l = layer(vec![cue(
            0,
            secs(9),
            "A long sentence that has to be wrapped over more than one line of the screen",
        )]);
        l.style.position = pos;
        l.style.fade_us = 1;
        for (w, h) in [(320u32, 180u32), (1920, 1080), (1080, 1920)] {
            let c = l.render(secs(1), w, h).unwrap();
            let m = l.style.safe_margin;
            assert!(
                c.rect.x >= 0.0 && c.rect.x + c.rect.w <= 1.0,
                "{pos:?} {w}x{h}: {:?}",
                c.rect
            );
            assert!(
                c.rect.y >= m - 0.01 && c.rect.y + c.rect.h <= 1.0 - m + 0.01,
                "{pos:?} {w}x{h}: {:?}",
                c.rect
            );
            assert!(c.rect.w <= l.style.max_width + 0.01);
        }
    }
}

// ---- golden images ----------------------------------------------------------------------------

fn golden(name: &str, f: &Frame) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name);
    if std::env::var("STUDIO_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, encode_png(f)).unwrap();
        return;
    }
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|_| panic!("missing golden {name}; run with STUDIO_UPDATE_GOLDEN=1"));
    let want = studio_video::sources::ImageSource::from_png(&bytes, name)
        .unwrap()
        .poll_once();
    assert!(
        f.max_diff(&want) <= 3,
        "{name}: differs by {}",
        f.max_diff(&want)
    );
}

trait PollOnce {
    fn poll_once(self) -> Frame;
}
impl PollOnce for studio_video::sources::ImageSource {
    fn poll_once(mut self) -> Frame {
        self.poll(0).unwrap()
    }
}

fn project() -> Project {
    let mut p = Project::new("t");
    p.canvas.width = W;
    p.canvas.height = H;
    p.fps = Fps::F25;
    p.sources.push(Source {
        id: "cam".into(),
        name: "cam".into(),
        kind: SourceKind::Camera { device: "c".into() },
    });
    p.scenes.push(Scene {
        id: "wide".into(),
        name: "wide".into(),
        layers: vec![Layer::full("cam")],
    });
    p
}

/// A picture with structure under the caption so the plate's transparency shows.
fn backdrop() -> Frame {
    let mut rgba = Vec::new();
    for y in 0..H {
        for x in 0..W {
            rgba.extend_from_slice(&[(x * 255 / W) as u8, (y * 255 / H) as u8, 120, 255]);
        }
    }
    Frame::new(W, H, rgba, 0)
}

fn render_at(prog: &mut Program, proj: &Project, t: u64) -> Frame {
    prog.set_source_frame("cam", &backdrop());
    let plan = Plan {
        outgoing: None,
        incoming: Some("wide".into()),
        transition: None,
        titles: vec![],
    };
    prog.render(proj, &plan, &SceneFx::default(), None, t)
}

#[test]
fn golden_caption_steady_and_mid_fade_and_top() {
    let Some(gpu) = gpu_for_tests() else { return };
    let proj = project();
    let mut prog = Program::new(gpu, W, H);
    let l = layer(vec![cue(
        secs(1),
        secs(4),
        "Welcome, everyone. Please be seated.",
    )]);
    prog.set_captions(Some(l.clone()));
    golden("caption_steady.png", &render_at(&mut prog, &proj, secs(2)));
    golden(
        "caption_midfade.png",
        &render_at(&mut prog, &proj, secs(1) + ms(75)),
    );
    let mut top = l;
    top.style.position = CaptionPosition::Top;
    top.style.text_rgba = [255, 255, 255, 255];
    top.style.plate_rgba = [20, 20, 90, 230];
    prog.set_captions(Some(top));
    golden("caption_top.png", &render_at(&mut prog, &proj, secs(2)));
}

#[test]
fn the_burned_picture_is_the_plate_and_text_over_the_scene() {
    let Some(gpu) = gpu_for_tests() else { return };
    let proj = project();
    let mut prog = Program::new(gpu, W, H);
    let bare = render_at(&mut prog, &proj, secs(2));
    let l = layer(vec![cue(secs(1), secs(4), "Hello")]);
    let c = l.render(secs(2), W, H).unwrap();
    prog.set_captions(Some(l));
    let out = render_at(&mut prog, &proj, secs(2));
    let (x0, y0) = (
        (c.rect.x * W as f32).round() as u32,
        (c.rect.y * H as f32).round() as u32,
    );
    let mut changed = 0;
    for y in 0..H {
        for x in 0..W {
            let inside = x >= x0 && y >= y0 && x < x0 + c.frame.width && y < y0 + c.frame.height;
            let (b, o) = (bare.pixel(x, y), out.pixel(x, y));
            if inside {
                let p = c.frame.pixel(x - x0, y - y0);
                let a = f32::from(p[3]) / 255.0;
                for k in 0..3 {
                    let want = f32::from(b[k]) * (1.0 - a) + f32::from(p[k]) * a;
                    assert!((f32::from(o[k]) - want).abs() <= 2.0, "pixel {x},{y}");
                }
                changed += u32::from(o != b);
            } else {
                assert_eq!(o, b, "outside the plate nothing changes ({x},{y})");
            }
        }
    }
    assert!(changed > 100, "the plate and text changed the picture");
}

// ---- the delay and the recording ---------------------------------------------------------------

#[test]
fn stream_captions_meet_the_speech_after_the_delay() {
    let Some(gpu) = gpu_for_tests() else { return };
    let proj = project();
    let delay = secs(2);
    let mut eng = Engine::new(Studio::new(proj), Program::new(gpu, W, H));
    eng.add_source("cam", Box::new(ScriptedSource::new(vec![backdrop()])));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    eng.set_delay(Some(DelayBuffer::new(
        delay,
        256 << 20,
        4,
        Box::new(DeltaRleCodec),
    )));
    let mut l = CaptionLayer::new(CaptionStyle::default(), delay);
    l.push(cue(secs(1), secs(2), "Amen"));
    eng.set_stream_captions(Some(l));
    let mut bare: Option<Frame> = None;
    let mut with = Vec::new();
    for n in 0..(25 * 6) {
        let now = Fps::F25.time_of(n);
        let out = eng.tick(now).unwrap();
        if let Some(d) = out.delayed {
            if bare.is_none() {
                bare = Some(d.clone());
            }
            with.push((now, d));
        }
    }
    let bare = bare.unwrap();
    for (now, d) in &with {
        // The speech was at 1..2 s, so the audience sees the words at 3..4 s on the show clock.
        let on = *now >= secs(3) + ms(160) && *now < secs(4) - ms(160);
        let off = *now < secs(3) || *now >= secs(4);
        let same = d.rgba == bare.rgba;
        if on {
            assert!(!same, "caption missing at {now}");
        }
        if off {
            assert!(same, "caption showing at {now}");
        }
    }
}

#[test]
fn a_recording_of_a_known_caption_track_shows_the_right_text_at_the_right_frames() {
    let Some(gpu) = gpu_for_tests() else { return };
    let proj = project();
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let mut eng = Engine::new(Studio::new(proj.clone()), Program::new(gpu.clone(), W, H));
    eng.add_source("cam", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    let mut track = layer(vec![]);
    track.push(cue(secs(2), secs(3), "FIRST LINE"));
    track.push(cue(secs(4), secs(5), "SECOND LINE"));
    eng.set_captions(Some(track));
    let rec_start = secs(1);
    let mut live = Vec::new();
    for n in 0..(25 * 6) {
        let now = Fps::F25.time_of(n);
        if now == rec_start {
            eng.start_recording(now, dir.path(), Box::new(MemoryFactory(store.clone())))
                .unwrap();
        }
        let out = eng.tick(now).unwrap();
        if eng.recording() && now >= rec_start {
            live.push((now - rec_start, out.live));
        }
        if now == secs(5) + ms(480) {
            eng.stop_recording(now + Fps::F25.time_of(1)).unwrap();
            break;
        }
    }
    let m = Manifest::read(dir.path()).unwrap();
    let cues = m.read_captions(dir.path()).unwrap().expect("captions.json");
    assert_eq!(
        cues.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
        ["FIRST LINE", "SECOND LINE"]
    );
    assert_eq!(
        (cues[0].start, cues[1].start),
        (secs(1), secs(3)),
        "on the recording's clock"
    );

    // Re-render from the ISO files, the edit list and the caption track.
    let edit =
        EditList::from_json(&std::fs::read_to_string(dir.path().join(EDIT_LIST_NAME)).unwrap())
            .unwrap();
    let mut readers: HashMap<String, Box<dyn IsoReader>> = HashMap::new();
    for s in &m.sources {
        readers.insert(
            s.source.clone(),
            Box::new(MemoryIso::new(store.frames(&dir.path().join(&s.file)))),
        );
    }
    let mut program = Program::new(gpu, W, H);
    program.set_captions(Some(CaptionLayer {
        style: CaptionStyle::default(),
        cues: cues.clone(),
        shift_us: 0,
    }));
    let out = MemoryStore::default();
    let mut factory = MemoryFactory(out.clone());
    let path = dir.path().join("final.mp4");
    let mut sink =
        studio_video::record::SinkFactory::create(&mut factory, &path, W, H, m.fps).unwrap();
    rerender::render(
        &proj,
        &edit,
        &mut readers,
        &mut program,
        m.fps,
        m.length_us,
        sink.as_mut(),
    )
    .unwrap();
    let rendered = out.frames(&path);
    assert_eq!(rendered.len(), live.len());
    for (i, (a, (_, b))) in rendered.iter().zip(&live).enumerate() {
        assert_eq!(
            a.rgba, b.rgba,
            "frame {i}: re-render differs from live with captions"
        );
    }
    // Text at the right frames: the plate region differs from a caption-free render exactly
    // while a cue is on air (steady part), and the two cues look different.
    let mut plain = Program::new(studio_video::gpu_for_tests().unwrap(), W, H);
    let mut sigs: Vec<Option<Vec<u8>>> = Vec::new();
    for (i, f) in rendered.iter().enumerate() {
        let t = Fps::F25.time_of(i as u64);
        plain.set_source_frame("cam", &readers_frame(&store, dir.path(), &m, t));
        let bare = plain.render(
            &proj,
            &Plan {
                outgoing: None,
                incoming: Some("wide".into()),
                transition: None,
                titles: vec![],
            },
            &SceneFx::default(),
            None,
            t,
        );
        let steady = (t >= cues[0].start + ms(160) && t < cues[0].end - ms(160))
            || (t >= cues[1].start + ms(160) && t < cues[1].end - ms(160));
        let none =
            !((t >= cues[0].start && t < cues[0].end) || (t >= cues[1].start && t < cues[1].end));
        if steady {
            assert_ne!(f.rgba, bare.rgba, "no caption at {t}");
            sigs.push(Some(f.rgba.to_vec()));
        }
        if none {
            assert_eq!(f.rgba, bare.rgba, "stray caption at {t}");
        }
    }
    assert!(sigs.len() >= 30, "{} steady frames", sigs.len());
}

fn readers_frame(store: &MemoryStore, dir: &std::path::Path, m: &Manifest, t: u64) -> Frame {
    let s = &m.sources[0];
    MemoryIso::new(store.frames(&dir.join(&s.file)))
        .frame_at(t)
        .unwrap()
}

#[test]
fn a_final_caption_replaces_its_provisional_by_id_even_when_the_start_moves() {
    let mut l = layer(vec![]);
    let mut prov = cue(secs(1), secs(2), "he");
    prov.id = 7;
    l.push(prov);
    let mut fin = cue(ms(1040), secs(3), "hello there");
    fin.id = 7;
    l.push(fin);
    let mut next = cue(secs(3), secs(4), "next");
    next.id = 8;
    l.push(next);
    assert_eq!(
        l.cues.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
        ["hello there", "next"]
    );
}

mod remap {
    use studio_video::caption::{remap_cues, CaptionCue};

    fn c(id: u64, s: u64, e: u64, t: &str) -> CaptionCue {
        CaptionCue {
            id,
            start: s,
            end: e,
            text: t.into(),
        }
    }

    #[test]
    fn a_cue_across_a_cut_is_trimmed_to_the_kept_part_and_moved() {
        // Keep 0..10 and 20..30: the second stretch lands at 10..20 in the output.
        let kept = [(0, 10), (20, 30)];
        let out = remap_cues(&[c(0, 5, 25, "long")], &kept);
        assert_eq!(out, [c(0, 5, 10, "long"), c(0, 10, 15, "long")]);
        // Inside the removed stretch: gone.
        assert!(remap_cues(&[c(0, 12, 18, "cut")], &kept).is_empty());
        // After the last kept stretch (a trimmed end): gone or trimmed.
        assert_eq!(
            remap_cues(&[c(0, 28, 40, "end")], &kept),
            [c(0, 18, 20, "end")]
        );
        assert!(remap_cues(&[c(0, 35, 40, "late")], &kept).is_empty());
    }

    #[test]
    fn a_later_cue_with_the_same_id_replaces_the_earlier_and_overlaps_are_ended() {
        let out = remap_cues(
            &[c(7, 0, 4, "hel"), c(7, 0, 5, "hello"), c(0, 3, 9, "next")],
            &[(0, 100)],
        );
        assert_eq!(out, [c(7, 0, 3, "hello"), c(0, 3, 9, "next")]);
    }

    /// A small deterministic generator, so the property test needs no extra crate.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self, n: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) % n.max(1)
        }
    }

    #[test]
    fn remapping_is_monotone_inside_the_output_without_overlaps_and_keeps_text() {
        let mut g = Lcg(42);
        for round in 0..500 {
            let mut kept = Vec::new();
            let mut at = g.next(20);
            for _ in 0..g.next(4) + 1 {
                let len = g.next(60) + 1;
                kept.push((at, at + len));
                at += len + g.next(30);
            }
            let cues: Vec<CaptionCue> = (0..g.next(8) + 1)
                .map(|i| {
                    let s = g.next(250);
                    c(
                        if g.next(3) == 0 { g.next(4) + 1 } else { 0 },
                        s,
                        s + g.next(80) + 1,
                        &format!("t{round}-{i}"),
                    )
                })
                .collect();
            let total: u64 = kept.iter().map(|(a, b)| b - a).sum();
            let out = remap_cues(&cues, &kept);
            for w in out.windows(2) {
                assert!(w[0].start <= w[1].start, "monotone: {out:?}");
                assert!(w[0].end <= w[1].start, "no overlap: {out:?}");
            }
            for o in &out {
                assert!(
                    o.start < o.end && o.end <= total,
                    "inside 0..{total}: {o:?}"
                );
                assert!(
                    cues.iter().any(|i| i.text == o.text),
                    "text preserved: {o:?}"
                );
                // Its middle maps back into a kept stretch where a cue with that text was up.
                let mid = (o.start + o.end) / 2;
                let mut left = mid;
                let mut src = None;
                for &(a, b) in &kept {
                    if left < b - a {
                        src = Some(a + left);
                        break;
                    }
                    left -= b - a;
                }
                let src = src.expect("an output time maps to a source time");
                assert!(
                    cues.iter()
                        .any(|i| i.text == o.text && i.start <= src && src < i.end),
                    "round {round}: {o:?} at source {src} was not a cue then"
                );
            }
        }
    }
}
