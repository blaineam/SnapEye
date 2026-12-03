//! Imported fixture slides drawn through the slide engine: where the text lands, its colour,
//! outline and background, and the deck/song conversions. These assert measured pixels and
//! structure rather than stored images, so engine tweaks that keep the layout do not break them.

use studio_import_propresenter::fixtures::*;
use studio_import_propresenter::{import_bytes, map, pb, ImportOptions};
use studio_slides::render::render_slide;
use studio_slides::{Background, Color, Frame};

const W: u32 = 640;
const H: u32 = 360;

fn import(p: &pb::Presentation) -> studio_import_propresenter::ImportOutcome {
    import_bytes("t.pro", &encode(p), &ImportOptions::default()).unwrap()
}

/// Bounding box (x0, y0, x1, y1) of pixels that differ from `bg`.
fn bbox(f: &Frame, bg: [u8; 4]) -> Option<(u32, u32, u32, u32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    let mut any = false;
    for y in 0..f.height {
        for x in 0..f.width {
            let p = f.px(x, y);
            if p != bg {
                any = true;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    any.then_some((x0, y0, x1, y1))
}

fn one_slide(el: pb::SlideElement, bg: Option<pb::Color>) -> pb::Presentation {
    let mut p = song("R", &[("V", &[&["x"]])], &[]);
    p.cues[0].actions[0] = slide_action(vec![el], None, bg);
    p
}

#[test]
fn text_lands_in_its_box_centred_with_its_colour() {
    // A box in the upper-left quarter, red text on a dark blue slide.
    let el = text_element(
        "T",
        rect(192.0, 108.0, 960.0, 360.0),
        rtf(&["Amazing grace"], "ArialMT", 72, (255, 0, 0), true),
    );
    let out = import(&one_slide(el, Some(color(0.0, 0.0, 0.25))));
    let mut rep = out.report.clone();
    let deck = map::deck(&out.presentations[0], &mut rep);
    assert_eq!(deck.slides.len(), 1);
    let (frame, r) = render_slide(&deck.slides[0], W, H);
    let bg = frame.px(2, 2);
    assert_eq!(bg, [0, 0, 64, 255], "slide background colour");
    let (x0, y0, x1, y1) = bbox(&frame, bg).expect("text drawn");
    // Box is x 64..384, y 36..156 at this size (fractions .1/.1 to .6/.43).
    assert!(
        x0 >= 62 && x1 <= 386,
        "text stays inside the box horizontally: {x0}..{x1}"
    );
    assert!(
        y0 >= 34 && y1 <= 158,
        "text stays inside the box vertically: {y0}..{y1}"
    );
    let cx = (x0 + x1) / 2;
    assert!((cx as i32 - 224).abs() < 14, "centred in the box, got {cx}");
    // Some glyph pixel is (almost) pure red.
    let mut red = 0;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let p = frame.px(x, y);
            if p[0] > 230 && p[1] < 30 && p[2] < 60 {
                red += 1;
            }
        }
    }
    assert!(red > 50, "red text pixels: {red}");
    // The requested font is reported as substituted by the engine, not silently swapped.
    assert!(
        r.substituted_fonts.iter().any(|f| f == "ArialMT"),
        "{:?}",
        r.substituted_fonts
    );
}

#[test]
fn outline_is_drawn_around_the_text() {
    let mut el = text_element(
        "T",
        rect(0.0, 0.0, 1920.0, 1080.0),
        rtf(&["OUTLINE"], "ArialMT", 160, (255, 255, 255), true),
    );
    {
        let t = el.element.as_mut().unwrap().text.as_mut().unwrap();
        t.attributes = Some(pb::TextAttributes {
            stroke_width: 12.0,
            stroke_color: Some(color(0.0, 1.0, 0.0)),
            ..Default::default()
        });
    }
    let out = import(&one_slide(el, Some(color(0.0, 0.0, 0.0))));
    let deck = map::deck(&out.presentations[0], &mut out.report.clone());
    let (frame, _) = render_slide(&deck.slides[0], W, H);
    let mut green = 0;
    let mut white = 0;
    for y in 0..H {
        for x in 0..W {
            let p = frame.px(x, y);
            if p[1] > 200 && p[0] < 60 && p[2] < 60 {
                green += 1;
            }
            if p[0] > 230 && p[1] > 230 && p[2] > 230 {
                white += 1;
            }
        }
    }
    assert!(
        green > 100 && white > 100,
        "green outline {green}, white fill {white}"
    );
}

#[test]
fn image_background_from_a_bundle_fills_the_slide() {
    let green = Frame::solid(8, 8, Color::rgb(0, 128, 0)).to_png();
    let mut p = song("B", &[("V", &[&["x"]])], &[]);
    p.cues[0]
        .actions
        .push(media_action("/Users/me/bg.png", "image"));
    let bundle = zip(&[("bg.png", &green), ("B.pro", &encode(&p))], true);
    let out = import_bytes("B.probundle", &bundle, &ImportOptions::default()).unwrap();
    let deck = map::deck(&out.presentations[0], &mut out.report.clone());
    assert!(matches!(
        deck.slides[0].background,
        Background::Image { .. }
    ));
    let (frame, _) = render_slide(&deck.slides[0], W, H);
    assert_eq!(frame.px(2, 2), [0, 128, 0, 255]);
    assert_eq!(frame.px(W - 3, H - 3), [0, 128, 0, 255]);
}

#[test]
fn video_background_maps_to_a_motion_source_under_the_media_folder() {
    let mut p = song("V", &[("V", &[&["x"]])], &[]);
    p.cues[0]
        .actions
        .push(media_action("/Users/me/Movies/loop.mp4", "video"));
    let bundle = zip(
        &[("loop.mp4", b"not really video"), ("V.pro", &encode(&p))],
        false,
    );
    let out = import_bytes("V.probundle", &bundle, &ImportOptions::default()).unwrap();
    let deck = map::deck(&out.presentations[0], &mut out.report.clone());
    match &deck.slides[0].background {
        Background::Motion { source, .. } => assert_eq!(source, "media/loop.mp4"),
        other => panic!("{other:?}"),
    }
    let _ = render_slide(&deck.slides[0], W, H);
}

#[test]
fn missing_image_background_degrades_to_black_and_says_so() {
    let mut p = song("M", &[("V", &[&["x"]])], &[]);
    p.cues[0]
        .actions
        .push(media_action("/Users/me/gone.png", "image"));
    let out = import(&p);
    let mut rep = out.report.clone();
    let deck = map::deck(&out.presentations[0], &mut rep);
    assert!(matches!(
        deck.slides[0].background,
        Background::Solid { .. }
    ));
    assert!(rep.to_text().contains("is missing"));
}

#[test]
fn arranged_deck_repeats_groups_with_unique_ids_and_keeps_group_names() {
    let p = song(
        "A",
        &[("Verse 1", &[&["v"]]), ("Chorus", &[&["c1"], &["c2"]])],
        &[
            ("Default", &["Verse 1", "Chorus"]),
            ("Twice", &["Chorus", "Verse 1", "Chorus"]),
        ],
    );
    let out = import(&p);
    let pres = &out.presentations[0];
    let mut rep = out.report.clone();
    assert_eq!(map::deck(pres, &mut rep).slides.len(), 3);
    let d = map::arranged_deck(pres, Some(1), &mut rep);
    assert_eq!(d.slides.len(), 5);
    let ids: std::collections::HashSet<_> = d.slides.iter().map(|s| s.id.clone()).collect();
    assert_eq!(ids.len(), 5, "repeated slides get fresh ids");
    assert_eq!(d.slides[0].group, "Chorus");
    assert_eq!(d.slides[2].group, "Verse 1");
}

#[test]
fn songs_keep_sections_arrangement_and_ccli() {
    let mut p = song(
        "Grace",
        &[
            ("Verse 1", &[&["Amazing grace", "how sweet"]]),
            ("Chorus", &[&["Chains gone"]]),
            ("Verse 2", &[&["Twas grace"]]),
        ],
        &[("Default", &["Verse 1", "Chorus", "Verse 2", "Chorus"])],
    );
    p.selected_arrangement = uuid("arr-Default");
    p.ccli = Some(pb::Ccli {
        author: "John Newton".into(),
        song_number: 22025,
        publisher: "Public Domain".into(),
        copyright_year: 1779,
        ..Default::default()
    });
    let out = import(&p);
    let s = map::song(&out.presentations[0]).expect("a song");
    assert_eq!(s.authors, vec!["John Newton"]);
    assert_eq!(s.ccli_number.as_deref(), Some("22025"));
    assert_eq!(s.copyright, "1779 Public Domain");
    assert_eq!(s.sections.len(), 3);
    assert_eq!(s.sections[0].key, "v1");
    assert_eq!(s.sections[2].key, "v2");
    assert_eq!(
        s.sections[0].parts,
        vec![vec!["Amazing grace".to_string(), "how sweet".to_string()]]
    );
    assert_eq!(s.arrangement, vec!["v1", "c1", "v2", "c1"]);
}

#[test]
fn a_deck_without_text_is_not_a_song() {
    let mut p = song("N", &[("V", &[&["x"]])], &[]);
    p.cues[0].actions[0] = slide_action(vec![], None, None);
    let out = import(&p);
    assert!(map::song(&out.presentations[0]).is_none());
}

#[test]
fn deck_carries_the_import_report() {
    let mut p = song("Rp", &[("V", &[&["x"]])], &[]);
    p.cues[0].actions.push(macro_action());
    let out = import(&p);
    let mut rep = out.report.clone();
    let deck = map::deck(&out.presentations[0], &mut rep);
    assert!(deck
        .report
        .iter()
        .any(|i| i.status == studio_slides::ReportStatus::Dropped && i.area == "cues and actions"));
    assert!(deck
        .report
        .iter()
        .any(|i| i.status == studio_slides::ReportStatus::Preserved));
}
