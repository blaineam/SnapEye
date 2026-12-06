//! Designed titles drawn: every shipped preset on a canvas at chosen moments (just on, part way in,
//! held, part way out, gone), the stagger, shrink-to-fit, and that nothing is drawn outside its box.
//! Set `SNAPEYE_DESIGN_DUMP=<dir>` to write each frame as a PPM to look at.

use studio_core::bug::OutputKind;
use studio_core::design::Dir;
use studio_core::design_presets::presets;
use studio_core::overlay::Overlay;
use studio_core::project::Project;
use studio_core::studio::Studio;
use studio_video::overlay::OverlayPainter;
use studio_video::Frame;

const W: u32 = 1280;
const H: u32 = 720;
const BASE: [u8; 3] = [90, 90, 90];

fn canvas() -> Frame {
    Frame::new(
        W,
        H,
        [BASE[0], BASE[1], BASE[2], 255].repeat((W * H) as usize),
        0,
    )
}

fn changed(f: &Frame) -> usize {
    f.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[..3] != BASE)
        .count()
}

fn dump(name: &str, f: &Frame) {
    let Ok(dir) = std::env::var("SNAPEYE_DESIGN_DUMP") else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    let mut out = format!("P6\n{} {}\n255\n", f.width, f.height).into_bytes();
    for p in f.rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&p[..3]);
    }
    std::fs::write(format!("{dir}/{name}.ppm"), out).unwrap();
}

fn studio(preset: &str) -> Studio {
    let mut p = Project::new("t");
    p.overlays
        .push(Overlay::from_design_preset(preset, "d", "Design").unwrap());
    Studio::new(p)
}

fn draw(s: &mut Studio, now: u64) -> Frame {
    let mut f = canvas();
    OverlayPainter::new().paint(&mut f, &s.overlay_layers(now, OutputKind::Stream));
    f
}

#[test]
fn every_preset_draws_in_holds_and_goes_away() {
    for p in presets() {
        let mut s = studio(p.id);
        let o = Overlay::from_design_preset(p.id, "d", "d").unwrap();
        let d = o.design.as_ref().unwrap();
        let (tin, tout) = (d.total(Dir::In), d.total(Dir::Out));
        s.overlay_show(0, "d").unwrap();
        // One painter for the whole life so the layer pictures are reused, as the engine does.
        let mut painter = OverlayPainter::new();
        let mut at = |s: &mut Studio, now: u64| {
            let mut f = canvas();
            painter.paint(&mut f, &s.overlay_layers(now, OutputKind::Stream));
            f
        };
        let start = at(&mut s, 0);
        let part = at(&mut s, tin / 2);
        let held = at(&mut s, tin + 1_000_000);
        dump(&format!("{}-0-start", p.id), &start);
        dump(&format!("{}-1-part", p.id), &part);
        dump(&format!("{}-2-held", p.id), &held);
        assert!(
            changed(&held) > 3_000,
            "{}: held title drawn: {}",
            p.id,
            changed(&held)
        );
        assert!(
            changed(&start) < changed(&held) / 4,
            "{}: almost nothing at the start ({} vs {})",
            p.id,
            changed(&start),
            changed(&held)
        );
        assert!(
            part.rgba != held.rgba && part.rgba != start.rgba,
            "{}: part way in is its own picture",
            p.id
        );
        // Taken down: still drawn part way, gone at the end.
        let hide_at = tin + 2_000_000;
        s.overlay_hide(hide_at, Some("d")).unwrap();
        let out_part = at(&mut s, hide_at + tout / 3);
        dump(&format!("{}-3-out", p.id), &out_part);
        assert!(
            changed(&out_part) > 0,
            "{}: still showing part way out",
            p.id
        );
        assert!(
            s.overlay_layers(hide_at + tout + 1, OutputKind::Stream)
                .is_empty(),
            "{}: gone when the exit is over",
            p.id
        );
    }
}

#[test]
fn text_layers_come_in_after_the_bar_with_a_stagger() {
    let mut s = studio("lower-third-bar");
    s.overlay_show(0, "d").unwrap();
    // 120 ms in: the bar has begun (step 0), the words (step 1, 110 ms stagger) have only just begun.
    let early = changed(&draw(&mut s, 120_000));
    let late = changed(&draw(&mut s, 1_000_000));
    assert!(early > 0 && early < late, "{early} < {late}");
}

#[test]
fn long_words_shrink_to_fit_their_box() {
    let mut s = studio("lower-third-bar");
    let short = {
        s.overlay_show(0, "d").unwrap();
        draw(&mut s, 1_500_000)
    };
    let mut p = Project::new("t");
    let mut o = Overlay::from_design_preset("lower-third-bar", "d", "d").unwrap();
    o.fields.insert(
        "name".into(),
        "A very long name that would never fit on one line of this strap".into(),
    );
    p.overlays.push(o);
    let mut long = Studio::new(p);
    long.overlay_show(0, "d").unwrap();
    let f = draw(&mut long, 1_500_000);
    // The title stays inside the same box: the same rows and columns hold everything it drew.
    let bounds = |f: &Frame| {
        let (mut x0, mut y0, mut x1, mut y1) = (W, H, 0, 0);
        for y in 0..H {
            for x in 0..W {
                let i = ((y * W + x) * 4) as usize;
                if f.rgba[i..i + 3] != BASE {
                    x0 = x0.min(x);
                    x1 = x1.max(x);
                    y0 = y0.min(y);
                    y1 = y1.max(y);
                }
            }
        }
        (x0, y0, x1, y1)
    };
    assert_eq!(bounds(&short), bounds(&f), "the box is the same size");
}

#[test]
fn an_overlay_with_a_design_round_trips_through_the_project_file() {
    let o = Overlay::from_design_preset("end-card", "e", "End").unwrap();
    let j = serde_json::to_string(&o).unwrap();
    assert_eq!(serde_json::from_str::<Overlay>(&j).unwrap(), o);
    // An older overlay with no design still loads.
    let mut v: serde_json::Value = serde_json::from_str(&j).unwrap();
    v.as_object_mut().unwrap().remove("design");
    v["kind"] = "banner".into();
    let old: Overlay = serde_json::from_value(v).unwrap();
    assert!(old.design.is_none());
}

#[test]
fn names_in_any_script_draw_in_a_preset() {
    let held = |name: &str| {
        let mut p = Project::new("t");
        let mut o = Overlay::from_design_preset("lower-third-bar", "d", "d").unwrap();
        o.fields.insert("name".into(), name.into());
        p.overlays.push(o);
        let mut s = Studio::new(p);
        s.overlay_show(0, "d").unwrap();
        draw(&mut s, 2_000_000)
    };
    let plain = held("Jose Nandu");
    for name in [
        "José Ñandú",
        "Александр Петров",
        "Σωκράτης",
        "Nguyễn Văn An",
    ] {
        let f = held(name);
        assert_ne!(f.rgba, plain.rgba, "{name} is drawn");
    }
    // CJK needs a system font; where the machine has none the line keeps its width and is blank.
    if studio_video::fonts::system_glyph_font('中').is_some() {
        let f = held("王小明 田中太郎 김민수");
        assert_ne!(f.rgba, plain.rgba);
        assert!(changed(&f) > changed(&plain) / 2);
    }
}

/// What a re-render draws from the edit list is what the live program drew, frame for frame, through
/// the entrance, the hold and the exit (the overlay's draws come from `EditList::overlay_draws_at`).
#[test]
fn a_recorded_designed_title_is_redrawn_from_the_edit_list_as_it_was_live() {
    use studio_core::bug::SafeArea;
    use studio_core::time::secs;
    for preset in ["lower-third-split", "title-card", "headline-bar"] {
        let mut s = studio(preset);
        let started = secs(10);
        s.start_recording(started).unwrap();
        let mut live: Vec<(u64, Frame)> = Vec::new();
        let mut sample = |s: &mut Studio, program_t: u64| {
            let now = started + program_t;
            let mut f = canvas();
            OverlayPainter::new().paint(&mut f, &s.overlay_layers(now, OutputKind::Recording));
            live.push((program_t, f));
        };
        sample(&mut s, secs(1) / 2); // nothing yet
        s.overlay_show(started + secs(1), "d").unwrap();
        for ms in [20, 120, 250, 400, 700, 1500, 3000] {
            sample(&mut s, secs(1) + ms * 1000);
        }
        s.overlay_hide(started + secs(5), Some("d")).unwrap();
        for ms in [20, 150, 300, 450, 2000] {
            sample(&mut s, secs(5) + ms * 1000);
        }
        let (list, _len) = s.stop_recording(started + secs(9)).unwrap();
        let mut seen_in_between = 0;
        for (t, want) in &live {
            let mut got = canvas();
            OverlayPainter::new().paint(&mut got, &list.overlay_draws_at(*t, SafeArea::Off));
            assert_eq!(
                got.rgba,
                want.rgba,
                "{preset}: re-render matches live at {} ms",
                t / 1000
            );
            if changed(&got) > 0 && got.rgba != canvas().rgba {
                seen_in_between += 1;
            }
        }
        // The check is not vacuous: the title was on screen in most of the sampled frames.
        assert!(seen_in_between >= 8, "{preset}: {seen_in_between}");
    }
}

#[test]
fn a_title_at_a_free_position_draws_there_live_and_when_redrawn_and_round_trips() {
    use studio_core::bug::SafeArea;
    use studio_core::time::secs;
    // Where the changed pixels are, as (left, top) fractions of the frame.
    let ink_at = |f: &Frame| {
        let blank = canvas();
        let (mut x0, mut y0) = (f.width, f.height);
        for y in 0..f.height {
            for x in 0..f.width {
                let i = ((y * f.width + x) * 4) as usize;
                if f.rgba[i..i + 4] != blank.rgba[i..i + 4] {
                    (x0, y0) = (x0.min(x), y0.min(y));
                }
            }
        }
        (x0 as f32 / f.width as f32, y0 as f32 / f.height as f32)
    };
    let mut o = Overlay::from_design_preset("lower-third-bar", "d", "Design").unwrap();
    let anchored = serde_json::to_string(&o).unwrap();
    assert!(!anchored.contains("\"x\":null"), "old shape is unchanged");
    (o.x, o.y) = (Some(0.4), Some(0.1));
    assert!(o.problems().is_empty(), "{:?}", o.problems());
    let back: Overlay = serde_json::from_str(&serde_json::to_string(&o).unwrap()).unwrap();
    assert_eq!(back, o);

    let mut p = Project::new("t");
    p.overlays.push(o);
    let mut s = Studio::new(p);
    let started = secs(10);
    s.start_recording(started).unwrap();
    s.overlay_show(started + secs(1), "d").unwrap();
    let mut live = canvas();
    OverlayPainter::new().paint(
        &mut live,
        &s.overlay_layers(started + secs(3), OutputKind::Recording),
    );
    let (left, top) = ink_at(&live);
    assert!(
        (left - 0.4).abs() < 0.02 && (top - 0.1).abs() < 0.02,
        "{left} {top}"
    );
    let (list, _) = s.stop_recording(started + secs(6)).unwrap();
    // The safe area does not move a free title, and the re-render puts it in the same place.
    let mut again = canvas();
    OverlayPainter::new().paint(&mut again, &list.overlay_draws_at(secs(3), SafeArea::Off));
    assert_eq!(again.rgba, live.rgba);
    let mut safe = canvas();
    OverlayPainter::new().paint(&mut safe, &list.overlay_draws_at(secs(3), SafeArea::Title));
    assert_eq!(safe.rgba, live.rgba);
}
