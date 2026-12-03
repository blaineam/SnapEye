//! Slides as a layer in the program: lyrics over a camera picture, and a luma-keyed deck, through
//! the real compositor (software adapter in CI; set SLIDES_REQUIRE_GPU=1 there so a runner with no
//! adapter fails instead of skipping).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use studio_core::luma::LumaKey;
use studio_core::scene::{Layer, Scene};
use studio_slides::output::Feed;
use studio_slides::show::{Action, Show};
use studio_slides::songs::{lyrics_over_video_look, parse_plain};
use studio_slides::*;
use studio_slides_out::source::SlidesSource;
use studio_video::sources::VideoSource;
use studio_video::{gpu_for_tests, Compositor, Frame as VFrame, SceneFx};

const W: u32 = 320;
const H: u32 = 180;

fn compositor() -> Option<Compositor> {
    match gpu_for_tests() {
        Some(g) => Some(Compositor::new(g, W, H)),
        None => {
            assert!(
                std::env::var("SLIDES_REQUIRE_GPU").is_err(),
                "SLIDES_REQUIRE_GPU is set but no graphics adapter was found"
            );
            eprintln!("skipped: no graphics adapter");
            None
        }
    }
}

fn render(
    c: &Compositor,
    layers: Vec<Layer>,
    imgs: &HashMap<String, studio_video::GpuImage>,
) -> VFrame {
    let scene = Scene {
        id: "s".into(),
        name: "S".into(),
        layers,
    };
    let t = c.target();
    assert!(c
        .render_scene(&scene, &|id| imgs.get(id), &SceneFx::default(), &t)
        .is_empty());
    c.read(&t, 0)
}

#[test]
fn the_source_only_produces_a_frame_when_the_show_changes() {
    let show = Arc::new(Mutex::new(Show::from_slides(vec![
        Slide::new("a"),
        Slide::new("b"),
    ])));
    let mut src = SlidesSource::new(show.clone(), Feed::Fill, (64, 36), "Lyrics");
    assert!(src.poll(1).is_some(), "first poll draws");
    assert!(src.poll(2).is_none(), "nothing changed");
    show.lock().unwrap().apply(&Action::Next);
    let f = src.poll(3).expect("a change draws");
    assert_eq!((f.width, f.height, f.pts), (64, 36, 3));
    assert_eq!(src.size(), Some((64, 36)));
    assert_eq!(src.describe(), "Lyrics");
}

#[test]
fn lyrics_sit_over_the_camera_and_the_camera_shows_through_elsewhere() {
    let Some(c) = compositor() else { return };
    let song = parse_plain("S\n[Verse 1]\nHELLO");
    let slides = song.to_slides(&lyrics_over_video_look(), 4);
    let show = Arc::new(Mutex::new(Show::from_slides(slides)));
    show.lock().unwrap().apply(&Action::Next);
    let mut lyrics = SlidesSource::new(show, Feed::Fill, (W, H), "Lyrics");
    let overlay = lyrics.poll(0).unwrap();
    let green = VFrame::solid(W, H, [0, 160, 0, 255], 0);
    let mut imgs = HashMap::new();
    imgs.insert("cam".to_string(), c.upload(&green));
    imgs.insert("lyrics".to_string(), c.upload(&overlay));
    let out = render(&c, vec![Layer::full("cam"), Layer::full("lyrics")], &imgs);
    // the corner has no text: pure camera
    let p = out.pixel(3, 3);
    assert!(
        p[0] < 6 && (p[1] as i32 - 160).abs() < 6 && p[2] < 6,
        "camera shows at the corner: {p:?}"
    );
    // somewhere there are white lyric pixels on top of the camera
    let mut white = 0;
    for y in 0..H {
        for x in 0..W {
            let q = out.pixel(x, y);
            if q[0] > 200 && q[1] > 200 && q[2] > 200 {
                white += 1;
            }
        }
    }
    assert!(white > 200, "{white} lyric pixels over the camera");
}

#[test]
fn a_luma_keyed_deck_lets_the_camera_through_the_black() {
    let Some(c) = compositor() else { return };
    let mut s = Slide::new("k");
    s.background = Background::Solid {
        color: Color::BLACK,
    };
    let mut tb = TextBox::new(
        Rect::new(0.1, 0.3, 0.8, 0.4),
        vec![Paragraph {
            runs: vec![Run::new("DECK").sized(0.3).bold()],
            ..Default::default()
        }],
    );
    tb.autofit = AutoFit::Fill;
    s.elements.push(Element::Text(tb));
    let show = Arc::new(Mutex::new(Show::from_slides(vec![s])));
    show.lock().unwrap().apply(&Action::Next);
    let mut deck = SlidesSource::new(show, Feed::Main, (W, H), "Deck");
    let mut imgs = HashMap::new();
    imgs.insert(
        "cam".to_string(),
        c.upload(&VFrame::solid(W, H, [0, 0, 200, 255], 0)),
    );
    imgs.insert("deck".to_string(), c.upload(&deck.poll(0).unwrap()));
    let mut key = Layer::full("deck");
    key.luma_key = Some(LumaKey::default());
    let out = render(&c, vec![Layer::full("cam"), key], &imgs);
    let p = out.pixel(3, 3);
    assert!(
        p[0] < 6 && p[2] > 190,
        "black of the deck is keyed out, camera shows: {p:?}"
    );
    let any_white = (0..H).any(|y| (0..W).any(|x| out.pixel(x, y)[0] > 200));
    assert!(any_white, "the deck's white text stays");
}
