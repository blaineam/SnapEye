//! Animations: the build model, the PowerPoint timing importer, the show stepping through clicks and the
//! renderer drawing the in-between states. All fixtures are generated here.
use studio_slides::anim::*;
use studio_slides::import::pptx;
use studio_slides::output::effective_slide;
use studio_slides::render::render_slide;
use studio_slides::show::*;
use studio_slides::*;

fn block(x: f32, color: Color) -> Element {
    Element::Shape(Shape {
        kind: ShapeKind::Rect,
        rect: Rect::new(x, 0.3, 0.2, 0.4),
        fill: Some(color),
        stroke: None,
        radius: 0.0,
        text: None,
    })
}

fn slide_with(builds: Vec<Build>) -> Slide {
    let mut s = Slide::new("a");
    s.background = Background::Solid {
        color: Color::BLACK,
    };
    s.elements = vec![
        block(0.1, Color::rgb(255, 0, 0)),
        block(0.4, Color::rgb(0, 255, 0)),
        block(0.7, Color::rgb(0, 0, 255)),
    ];
    s.builds = builds;
    s
}

fn b(element: usize, effect: BuildEffect, click: u32) -> Build {
    Build {
        element,
        effect,
        edge: Edge::Left,
        exit: false,
        click,
        delay_ms: 0,
        ms: 400,
    }
}

#[test]
fn views_follow_clicks_and_time() {
    let s = slide_with(vec![
        b(0, BuildEffect::Fade, 1),
        b(1, BuildEffect::Appear, 2),
    ]);
    assert_eq!(s.clicks(), 2);
    // before any click both entrance targets are hidden and the third element is plain
    let v = build_view(&s, 0, 0);
    assert!(!v[0].visible && !v[1].visible && v[2].is_plain());
    // click 1, half way through the fade
    let v = build_view(&s, 1, 200);
    assert!(v[0].visible && (v[0].opacity - 0.5).abs() < 1e-3 && !v[1].visible);
    // click 1 finished: plain; click 2 appears at once
    let v = build_view(&s, 1, 400);
    assert!(v[0].is_plain() && !v[1].visible);
    assert!(build_view(&s, 2, 0)[1].visible);
}

#[test]
fn fly_wipe_zoom_and_exit_states() {
    let mut fly = b(0, BuildEffect::Fly, 1);
    fly.edge = Edge::Left;
    let v = &build_view(&slide_with(vec![fly.clone()]), 1, 0)[0];
    assert!(
        v.visible && v.dx < -0.2,
        "starts off the left edge: {}",
        v.dx
    );
    let v = &build_view(&slide_with(vec![fly]), 1, 200)[0];
    assert!(v.dx < 0.0 && v.dx > -0.3, "half way in: {}", v.dx);

    let mut wipe = b(0, BuildEffect::Wipe, 1);
    wipe.edge = Edge::Left;
    let v = &build_view(&slide_with(vec![wipe]), 1, 200)[0];
    let c = v.clip.expect("wipe clips");
    assert!((c.w - 0.1).abs() < 1e-3 && (c.x - 0.1).abs() < 1e-3);

    let v = &build_view(&slide_with(vec![b(0, BuildEffect::Zoom, 1)]), 1, 200)[0];
    assert!((v.scale - 0.5).abs() < 1e-3);

    let mut exit = b(0, BuildEffect::Fade, 1);
    exit.exit = true;
    let s = slide_with(vec![exit]);
    assert!(
        build_view(&s, 0, 0)[0].is_plain(),
        "an element with an exit starts shown"
    );
    assert!((build_view(&s, 1, 100)[0].opacity - 0.75).abs() < 1e-3);
    assert!(!build_view(&s, 1, 400)[0].visible, "and ends hidden");
}

#[test]
fn builds_that_play_by_themselves_and_delays() {
    let mut auto = b(1, BuildEffect::Fade, 0);
    auto.delay_ms = 300;
    let s = slide_with(vec![auto]);
    assert_eq!(s.clicks(), 0);
    assert!(!build_view(&s, 0, 100)[1].visible, "waiting for its delay");
    assert!(build_view(&s, 0, 500)[1].opacity < 1.0);
    assert!(build_view(&s, 0, 700)[1].is_plain());
    assert_eq!(s.build_end_ms(0), 700);
}

fn px(f: &Frame, x: f32, y: f32) -> [u8; 4] {
    f.px((x * f.width as f32) as u32, (y * f.height as f32) as u32)
}

#[test]
fn the_show_plays_the_clicks_before_it_moves_on_and_the_pictures_follow() {
    let animated = slide_with(vec![
        b(0, BuildEffect::Fade, 1),
        b(1, BuildEffect::Appear, 2),
    ]);
    let mut other = Slide::new("b");
    other.background = Background::Solid {
        color: Color::rgb(9, 9, 9),
    };
    let mut show = Show::from_slides(vec![animated, other]);
    show.apply(&Action::Next); // shows slide 1 at its first state
    let draw = |show: &Show| render_slide(&effective_slide(&show.snapshot()), 200, 100).0;
    let f = draw(&show);
    assert_eq!(px(&f, 0.2, 0.5), [0, 0, 0, 255], "red block not there yet");

    show.apply(&Action::Next); // click 1
    assert_eq!(show.snapshot().index, 0, "still on the same slide");
    show.tick(200);
    let mid = px(&draw(&show), 0.2, 0.5);
    assert!(mid[0] > 80 && mid[0] < 180, "half faded in: {mid:?}");
    show.tick(300);
    assert_eq!(px(&draw(&show), 0.2, 0.5), [255, 0, 0, 255]);
    assert_eq!(
        px(&draw(&show), 0.5, 0.5),
        [0, 0, 0, 255],
        "second block waits for click 2"
    );

    show.apply(&Action::Next); // click 2
    show.tick(10);
    assert_eq!(px(&draw(&show), 0.5, 0.5), [0, 255, 0, 255]);
    show.apply(&Action::Next); // no clicks left: next slide
    assert_eq!(show.snapshot().index, 1);

    // Prev steps back one animation at a time, then one slide
    show.apply(&Action::Prev);
    assert_eq!(show.snapshot().index, 0);
    show.apply(&Action::Next);
    show.apply(&Action::Next);
    show.apply(&Action::Prev);
    show.tick(10);
    assert_eq!(px(&draw(&show), 0.5, 0.5), [0, 0, 0, 255], "click 2 undone");
    assert_eq!(px(&draw(&show), 0.2, 0.5), [255, 0, 0, 255], "click 1 kept");
}

#[test]
fn a_wipe_and_a_fly_draw_partial_elements() {
    let mut wipe = b(0, BuildEffect::Wipe, 1);
    wipe.edge = Edge::Left;
    let mut s = slide_with(vec![wipe]);
    s.view = build_view(&s, 1, 200); // half wiped: left half of the block shows
    let f = render_slide(&s, 200, 100).0;
    assert_eq!(px(&f, 0.15, 0.5), [255, 0, 0, 255]);
    assert_eq!(px(&f, 0.25, 0.5), [0, 0, 0, 255]);

    let mut fly = b(2, BuildEffect::Fly, 1);
    fly.edge = Edge::Right;
    let mut s = slide_with(vec![fly]);
    s.view = build_view(&s, 1, 0); // starts at the right edge, off the slide
    assert_eq!(px(&render_slide(&s, 200, 100).0, 0.8, 0.5), [0, 0, 0, 255]);
    s.view = build_view(&s, 1, 400);
    assert_eq!(
        px(&render_slide(&s, 200, 100).0, 0.8, 0.5),
        [0, 0, 255, 255]
    );
}

// ---- PowerPoint timing -----------------------------------------------------------------------------

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

fn shape(id: u32, x: u32) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="s{id}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="2000000"/><a:ext cx="1500000" cy="1500000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></p:spPr></p:sp>"#
    )
}

fn effect(
    preset: u32,
    class: &str,
    subtype: u32,
    node: &str,
    spid: u32,
    dur: u32,
    delay: u32,
) -> String {
    format!(
        r#"<p:par><p:cTn id="1" fill="hold"><p:stCondLst><p:cond delay="{delay}"/></p:stCondLst><p:childTnLst><p:par><p:cTn id="2" presetID="{preset}" presetClass="{class}" presetSubtype="{subtype}" fill="hold" nodeType="{node}"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst><p:animEffect transition="in" filter="fade"><p:cBhvr><p:cTn id="3" dur="{dur}"/><p:tgtEl><p:spTgt spid="{spid}"/></p:tgtEl></p:cBhvr></p:animEffect></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>"#
    )
}

fn deck_with_timing(effects: &[String]) -> Deck {
    let slide = format!(
        r#"<p:sld {NS}><p:cSld><p:spTree>{}{}{}{}</p:spTree></p:cSld><p:timing><p:tnLst><p:par><p:cTn id="0" dur="indefinite" restart="never" nodeType="tmRoot"><p:childTnLst><p:seq concurrent="1" nextAc="seek"><p:cTn id="0" dur="indefinite" nodeType="mainSeq"><p:childTnLst>{}</p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing></p:sld>"#,
        shape(2, 500000),
        shape(3, 2500000),
        shape(4, 4500000),
        shape(5, 6500000),
        effects.concat()
    );
    let pres = r#"<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/></p:presentation>"#;
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/></Relationships>"#;
    use std::io::Write;
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut out);
        for (n, d) in [
            ("ppt/presentation.xml", pres.to_string()),
            ("ppt/_rels/presentation.xml.rels", rels.to_string()),
            ("ppt/slides/slide1.xml", slide),
        ] {
            w.start_file(n, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(d.as_bytes()).unwrap();
        }
        w.finish().unwrap();
    }
    pptx::import(std::io::Cursor::new(out.into_inner()), "t").unwrap()
}

#[test]
fn powerpoint_timing_becomes_builds_and_the_report_says_what_was_approximated() {
    let d = deck_with_timing(&[
        effect(10, "entr", 0, "clickEffect", 2, 700, 0), // fade on click 1
        effect(2, "entr", 8, "withEffect", 3, 500, 0),   // fly from the left, with it
        effect(1, "entr", 0, "clickEffect", 4, 1, 0),    // appear on click 2
        effect(16, "entr", 0, "afterEffect", 5, 500, 500), // split: no counterpart, plays as fade, after previous
        effect(6, "emph", 0, "clickEffect", 2, 500, 0),    // emphasis: not played
        effect(10, "exit", 0, "clickEffect", 4, 500, 0), // fade out on click 4 (emphasis took click 3)
    ]);
    let s = &d.slides[0];
    assert_eq!(s.elements.len(), 4);
    let by = |el: usize, click: u32| {
        s.builds
            .iter()
            .find(|b| b.element == el && b.click == click)
    };
    let fade = by(0, 1).expect("fade on click 1");
    assert_eq!(
        (fade.effect, fade.ms, fade.exit),
        (BuildEffect::Fade, 700, false)
    );
    let fly = by(1, 1).expect("fly with it");
    assert_eq!((fly.effect, fly.edge), (BuildEffect::Fly, Edge::Left));
    assert_eq!(by(2, 2).unwrap().effect, BuildEffect::Appear);
    let split = by(3, 2).expect("after previous stays on click 2");
    assert_eq!((split.effect, split.delay_ms), (BuildEffect::Fade, 500));
    let out = s.builds.iter().find(|b| b.exit).unwrap();
    assert_eq!(
        (out.element, out.click),
        (2, 4),
        "the emphasis click still counts as a click"
    );

    let says = |st, text: &str| {
        d.report
            .iter()
            .any(|r| r.status == st && r.area == "Animations" && r.detail.contains(text))
    };
    assert!(says(ReportStatus::Preserved, "5 entrance/exit builds"));
    assert!(says(ReportStatus::Approximated, "split"));
    assert!(says(ReportStatus::Dropped, "1 emphasis"));
    // and it survives the project file
    let j = serde_json::to_string(&d).unwrap();
    assert_eq!(
        serde_json::from_str::<Deck>(&j).unwrap().slides[0].builds,
        s.builds
    );
}

#[test]
fn timing_that_names_nothing_we_have_is_dropped_not_crashed_on() {
    let d = deck_with_timing(&[effect(10, "entr", 0, "clickEffect", 99, 500, 0)]);
    assert!(d.slides[0].builds.is_empty());
    assert!(d
        .report
        .iter()
        .any(|r| r.status == ReportStatus::Dropped && r.area == "Animations"));
}
