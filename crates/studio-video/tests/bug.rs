//! The bug (corner brand mark): placement at known pixels, opacity in linear light, per-output
//! switches, odd and 4K canvases, SVG at the final size, and what it costs.

use std::path::{Path, PathBuf};
use std::time::Instant;

use studio_core::bug::{Anchor, BugDraw, Mark, OutputKind, SafeArea};
use studio_core::project::Project;
use studio_core::studio::Studio;
use studio_video::bug::BugPainter;
use studio_video::Frame;

fn solid(w: u32, h: u32, rgb: [u8; 3]) -> Frame {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..w * h {
        px.extend([rgb[0], rgb[1], rgb[2], 255]);
    }
    Frame::new(w, h, px, 0)
}

/// A logo `w` x `h`: opaque `rgb` inside, a fully transparent 1 px border.
fn logo(dir: &Path, name: &str, w: u32, h: u32, rgb: [u8; 3]) -> PathBuf {
    let path = dir.join(name);
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let edge = x == 0 || y == 0 || x == w - 1 || y == h - 1;
            px.extend([rgb[0], rgb[1], rgb[2], if edge { 0 } else { 255 }]);
        }
    }
    let file = std::fs::File::create(&path).unwrap();
    let mut enc = png::Encoder::new(file, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&px).unwrap();
    path
}

fn draw(mark: &Mark, alpha: f32) -> BugDraw {
    BugDraw {
        mark: mark.clone(),
        alpha,
        safe_area: SafeArea::Off,
    }
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2]]
}

#[test]
fn the_mark_sits_in_each_corner_at_known_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let path = logo(dir.path(), "l.png", 40, 20, [255, 0, 0]);
    // 640 x 360, mark 10% wide = 64 x 32, margin 2% = 12.8 px.
    for (anchor, want_x, want_y) in [
        (Anchor::TopLeft, 13u32, 13u32),
        (Anchor::TopRight, 640 - 13 - 64, 13),
        (Anchor::BottomLeft, 13, 360 - 13 - 32),
        (Anchor::BottomRight, 640 - 13 - 64, 360 - 13 - 32),
    ] {
        let mut m = Mark::new("a", path.to_str().unwrap());
        m.anchor = anchor;
        m.size_pct = 10.0;
        m.margin_pct = 2.0;
        let mut f = solid(640, 360, [0, 0, 0]);
        BugPainter::new().paint(&mut f, &[draw(&m, 1.0)]);
        // Inside the mark (clear of its 1 px transparent border, scaled to ~1.6 px): red.
        assert_eq!(
            px(&f, want_x + 32, want_y + 16),
            [255, 0, 0],
            "{anchor:?} centre"
        );
        // Well outside it: untouched.
        let (ox, oy) = if want_x > 100 { (20, 200) } else { (600, 200) };
        assert_eq!(px(&f, ox, oy), [0, 0, 0]);
        // Just outside its left edge: untouched (the border is transparent).
        assert_eq!(
            px(&f, want_x.saturating_sub(3), want_y + 16),
            [0, 0, 0],
            "{anchor:?} left of the mark"
        );
    }
}

#[test]
fn opacity_is_blended_in_linear_light_and_nothing_at_zero() {
    let dir = tempfile::tempdir().unwrap();
    let path = logo(dir.path(), "w.png", 40, 20, [255, 255, 255]);
    let mut m = Mark::new("a", path.to_str().unwrap());
    m.anchor = Anchor::TopLeft;
    let (cx, cy) = (13 + 32, 13 + 16);
    let mut p = BugPainter::new();
    // White at half opacity over black: half the light, which is 188 in sRGB (not 128).
    let mut f = solid(640, 360, [0, 0, 0]);
    p.paint(&mut f, &[draw(&m, 0.5)]);
    let v = px(&f, cx, cy)[0];
    assert!((i32::from(v) - 188).abs() <= 2, "half-light white is {v}");
    // Over white, white stays white at any opacity.
    let mut f = solid(640, 360, [255, 255, 255]);
    p.paint(&mut f, &[draw(&m, 0.3)]);
    assert_eq!(px(&f, cx, cy), [255, 255, 255]);
    // Zero opacity changes nothing.
    let mut f = solid(640, 360, [10, 20, 30]);
    p.paint(&mut f, &[draw(&m, 0.0)]);
    assert_eq!(px(&f, cx, cy), [10, 20, 30]);
    // A fade is monotonic.
    let mut last = 0u8;
    for a in [0.0, 0.2, 0.4, 0.6, 0.8, 1.0] {
        let mut f = solid(640, 360, [0, 0, 0]);
        p.paint(&mut f, &[draw(&m, a)]);
        let v = px(&f, cx, cy)[0];
        assert!(v >= last, "fade steps up: {last} then {v}");
        last = v;
    }
    assert_eq!(last, 255);
}

#[test]
fn the_stream_has_the_mark_and_the_recording_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let path = logo(dir.path(), "l.png", 40, 20, [0, 255, 0]);
    let mut project = Project::new("t");
    let mut m = Mark::new("bug", path.to_str().unwrap());
    m.anchor = Anchor::TopLeft;
    m.enabled = true;
    m.fade_in_us = 0;
    m.outputs.recording = false;
    m.outputs.ndi = false;
    project.bug.marks.push(m);
    let s = Studio::new(project);
    let program = solid(640, 360, [0, 0, 0]);
    let mut p = BugPainter::new();
    let probe = |p: &mut BugPainter, s: &Studio, kind| {
        p.painted(&program, &s.bug_layers(1_000_000, kind))
            .map(|f| px(&f, 13 + 32, 13 + 16))
    };
    assert_eq!(probe(&mut p, &s, OutputKind::Stream), Some([0, 255, 0]));
    assert_eq!(
        probe(&mut p, &s, OutputKind::VirtualCamera),
        Some([0, 255, 0])
    );
    assert_eq!(probe(&mut p, &s, OutputKind::Preview), Some([0, 255, 0]));
    assert_eq!(
        probe(&mut p, &s, OutputKind::Recording),
        None,
        "no copy at all"
    );
    assert_eq!(probe(&mut p, &s, OutputKind::Ndi), None);
}

#[test]
fn odd_and_4k_canvases_place_the_mark_on_the_canvas() {
    let dir = tempfile::tempdir().unwrap();
    let path = logo(dir.path(), "l.png", 64, 32, [0, 0, 255]);
    let mut p = BugPainter::new();
    for (w, h) in [(1001u32, 563u32), (3840, 2160), (321, 181), (1920, 1080)] {
        for anchor in [
            Anchor::TopLeft,
            Anchor::BottomRight,
            Anchor::TopCenter,
            Anchor::BottomCenter,
        ] {
            let mut m = Mark::new("a", path.to_str().unwrap());
            m.anchor = anchor;
            let mut f = solid(w, h, [0, 0, 0]);
            p.paint(&mut f, &[draw(&m, 1.0)]);
            let drawn = f
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|q| q[2] > 0)
                .count();
            assert!(drawn > 0, "{w}x{h} {anchor:?}: something is drawn");
            // About 10% of the width times its aspect (the border is transparent).
            let want = (w as f32 * 0.1) * (w as f32 * 0.1 / 2.0);
            assert!(
                (drawn as f32) > want * 0.8 && (drawn as f32) < want * 1.1,
                "{w}x{h} {anchor:?}: {drawn} pixels, about {want}"
            );
        }
    }
}

#[test]
fn an_svg_is_drawn_at_the_final_size_with_crisp_edges() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("l.svg");
    std::fs::write(
        &p,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20" viewBox="0 0 40 20"><rect width="40" height="20" fill="#ff0000"/></svg>"##,
    )
    .unwrap();
    let mut m = Mark::new("a", p.to_str().unwrap());
    m.anchor = Anchor::TopLeft;
    m.size_pct = 25.0;
    m.margin_pct = 0.0;
    let mut f = solid(1600, 900, [0, 0, 0]);
    BugPainter::new().paint(&mut f, &[draw(&m, 1.0)]);
    // 25% of 1600 = 400 wide, 200 tall, at the corner: sharp, not a blown-up 40 px picture.
    assert_eq!(px(&f, 0, 0), [255, 0, 0]);
    assert_eq!(px(&f, 399, 199), [255, 0, 0]);
    assert_eq!(px(&f, 400, 100), [0, 0, 0]);
    assert_eq!(px(&f, 200, 200), [0, 0, 0]);
}

#[test]
fn a_missing_logo_is_skipped_and_a_replaced_one_is_noticed() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = BugPainter::new();
    let gone = Mark::new("a", dir.path().join("nope.png").to_str().unwrap());
    let mut f = solid(320, 180, [1, 2, 3]);
    p.paint(&mut f, &[draw(&gone, 1.0)]);
    assert_eq!(px(&f, 5, 5), [1, 2, 3]);
    let path = logo(dir.path(), "l.png", 40, 20, [255, 0, 0]);
    let mut m = Mark::new("a", path.to_str().unwrap());
    m.anchor = Anchor::TopLeft;
    let mut f = solid(640, 360, [0, 0, 0]);
    p.paint(&mut f, &[draw(&m, 1.0)]);
    assert_eq!(px(&f, 13 + 32, 13 + 16), [255, 0, 0]);
    // The file is replaced (a different size, so the stamp changes): the new one is drawn.
    logo(dir.path(), "l.png", 80, 40, [0, 255, 0]);
    let mut f = solid(640, 360, [0, 0, 0]);
    p.paint(&mut f, &[draw(&m, 1.0)]);
    assert_eq!(px(&f, 13 + 32, 13 + 16), [0, 255, 0]);
}

#[test]
fn drawing_a_mark_costs_well_under_a_millisecond_per_output() {
    let dir = tempfile::tempdir().unwrap();
    let path = logo(dir.path(), "l.png", 256, 128, [200, 30, 30]);
    let mut m = Mark::new("a", path.to_str().unwrap());
    m.anchor = Anchor::BottomRight;
    let mut p = BugPainter::new();
    for (w, h) in [(1920u32, 1080u32), (3840, 2160)] {
        let mut f = solid(w, h, [20, 40, 60]);
        p.paint(&mut f, &[draw(&m, 0.8)]); // the first draw scales and caches
        let n = 50;
        let t = Instant::now();
        for _ in 0..n {
            p.paint(&mut f, &[draw(&m, 0.8)]);
        }
        let each = t.elapsed() / n;
        eprintln!("bug paint at {w}x{h}: {each:?} per output");
        // An unoptimised build is several times slower than the shipped one.
        let bound = if cfg!(debug_assertions) { 8 } else { 1 };
        assert!(
            each.as_millis() < bound,
            "{each:?} per output at {w}x{h} (bound {bound} ms)"
        );
    }
}

#[test]
fn a_re_render_draws_the_marks_that_were_up_with_their_fades() {
    use studio_core::edit::{BugEvent, BugOp, EditList};
    let mut m = Mark::new("bug", "/x.png");
    m.fade_in_us = 400_000;
    m.fade_out_us = 400_000;
    m.opacity = 0.8;
    let mut off = Mark::new("rec-off", "/y.png");
    off.outputs.recording = false;
    let mut list = EditList::new(studio_core::time::Fps::F25);
    list.record_bug(BugEvent {
        at: 1_000_000,
        mark: "bug".into(),
        op: BugOp::Set { def: m.clone() },
    });
    list.record_bug(BugEvent {
        at: 1_000_000,
        mark: "rec-off".into(),
        op: BugOp::Set { def: off },
    });
    list.record_bug(BugEvent {
        at: 1_000_000,
        mark: "bug".into(),
        op: BugOp::Enable,
    });
    list.record_bug(BugEvent {
        at: 1_000_000,
        mark: "rec-off".into(),
        op: BugOp::Enable,
    });
    list.record_bug(BugEvent {
        at: 5_000_000,
        mark: "bug".into(),
        op: BugOp::Disable,
    });
    let at = |t| studio_video::rerender::bug_draws_at(&list, t, SafeArea::Off);
    assert!(at(500_000).is_empty(), "before it went up");
    let half = at(1_200_000);
    assert_eq!(
        half.len(),
        1,
        "only the mark that is on the recording output"
    );
    assert!(
        (half[0].alpha - 0.4).abs() < 0.01,
        "halfway up: {}",
        half[0].alpha
    );
    assert!(
        (at(2_000_000)[0].alpha - 0.8).abs() < 1e-6,
        "fully up at its opacity"
    );
    assert!((at(5_200_000)[0].alpha - 0.4).abs() < 0.01, "halfway down");
    assert!(at(6_000_000).is_empty(), "gone");
}
