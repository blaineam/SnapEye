//! The pause card, the preview guides and the audio visualizer.

use studio_core::bug::OutputKind;
use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_video::engine::Engine;
use studio_video::format::CanvasPreset;
use studio_video::guides::Guides;
use studio_video::pause::{PauseCard, PauseCardSource};
use studio_video::program::Program;
use studio_video::sources::{ColorSource, VideoSource};
use studio_video::visualizer::{VisualizerSource, VisualizerStyle};
use studio_video::{gpu_for_tests, Frame};

fn px(f: &Frame, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2]]
}

fn lit(f: &Frame, bg: [u8; 3]) -> usize {
    f.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[..3] != bg)
        .count()
}

#[test]
fn the_pause_card_shows_its_message_logo_and_countdown_and_redraws_only_when_it_changes() {
    let dir = tempfile::tempdir().unwrap();
    let logo = dir.path().join("logo.png");
    let file = std::fs::File::create(&logo).unwrap();
    let mut enc = png::Encoder::new(file, 16, 16);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .unwrap()
        .write_image_data(&[220u8, 40, 40, 255].repeat(256))
        .unwrap();
    let card = PauseCard {
        message: "Back in five minutes".into(),
        logo: Some(logo.display().to_string()),
        countdown_to_us: Some(300_000_000),
        ..PauseCard::default()
    };
    let bg = card.background;
    let (mut src, handle) = PauseCardSource::new((640, 360), card);
    let a = src.poll(10_000_000).expect("the first card");
    assert_eq!((a.width, a.height), (640, 360));
    // Opaque card: the corner is the background (the gradient is a little lighter at the bottom).
    assert!(px(&a, 2, 2)[0] < 40);
    assert!(lit(&a, bg) > 3_000, "text and a logo are drawn");
    // The logo's red is there.
    let red = a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] > 180 && p[1] < 90 && p[2] < 90)
        .count();
    assert!(red > 200, "the logo: {red} red pixels");
    // The same second: nothing new. The next second: the clock changed, so a new card.
    assert!(src.poll(10_400_000).is_none());
    let b = src.poll(11_100_000).expect("a new second");
    assert_ne!(a.rgba, b.rgba);
    // A new message changes it at once.
    handle.set(PauseCard {
        message: "Short break".into(),
        ..PauseCard::default()
    });
    assert!(src.poll(11_200_000).is_some());
}

#[test]
fn guides_are_drawn_on_the_preview_only() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut p = Project::new("t");
    p.canvas.width = 640;
    p.canvas.height = 360;
    p.sources.push(Source {
        id: "a".into(),
        name: "a".into(),
        kind: SourceKind::Camera { device: "a".into() },
    });
    p.scenes.push(Scene {
        id: "s".into(),
        name: "s".into(),
        layers: vec![Layer::full("a")],
    });
    let mut e = Engine::new(Studio::new(p), Program::new(gpu, 640, 360));
    e.add_source("a", Box::new(ColorSource::new(640, 360, [40, 40, 40, 255])));
    e.studio.switch(0, "s", None, Origin::Manual).unwrap();
    let out = e.tick(0).unwrap();
    assert!(
        e.frame_for(OutputKind::Preview, &out.live, 0).is_none(),
        "no guides asked for"
    );
    e.set_guides(Guides {
        action_safe: true,
        title_safe: true,
        thirds: true,
        center_cross: true,
        aspects: vec![CanvasPreset::Vertical, CanvasPreset::Square],
    });
    let g = e
        .frame_for(OutputKind::Preview, &out.live, 0)
        .expect("guides on the preview");
    assert!(lit(&g, [40, 40, 40]) > 2_000);
    // A third line, the 9:16 box edges and the title-safe line are bright; the middle of a cell is not.
    assert!(px(&g, 640 / 3, 100)[0] > 150, "a thirds line");
    assert_eq!(px(&g, 100, 100), [40, 40, 40], "inside a cell: untouched");
    // Not on the stream, the recording or anything else.
    for kind in [
        OutputKind::Stream,
        OutputKind::Recording,
        OutputKind::VirtualCamera,
        OutputKind::Ndi,
        OutputKind::Srt,
    ] {
        assert!(e.frame_for(kind, &out.live, 0).is_none(), "{kind:?}");
    }
    assert!(out.stream_bugged.is_none());
}

#[test]
fn the_visualizer_moves_with_the_sound_and_shows_its_cover() {
    let cover = Frame::new(32, 32, [230u8, 60, 60, 255].repeat(1024), 0);
    let (mut src, feed) = VisualizerSource::new((320, 180), VisualizerStyle::Bars, Some(cover));
    let bg = [15, 23, 42];
    let silent = src.poll(0).unwrap();
    assert!(lit(&silent, bg) > 100, "the cover is there with no sound");
    // A 1 kHz tone: bars rise.
    let tone: Vec<f32> = (0..4096)
        .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 48_000.0).sin())
        .collect();
    feed.push(&tone);
    let loud = src.poll(40_000).unwrap();
    assert!(
        lit(&loud, bg) > lit(&silent, bg) + 150,
        "bars are drawn for a tone"
    );
    // A low tone and a high tone put the energy in different places.
    let col_sum = |f: &Frame, from: u32, to: u32| {
        (from..to)
            .map(|x| (0..180).filter(|&y| px(f, x, y) == [125, 211, 252]).count())
            .sum::<usize>()
    };
    let (mut lo, flo) = VisualizerSource::new((320, 180), VisualizerStyle::Bars, None);
    let (mut hi, fhi) = VisualizerSource::new((320, 180), VisualizerStyle::Bars, None);
    let t = |hz: f32| -> Vec<f32> {
        (0..4096)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * hz * i as f32 / 48_000.0).sin())
            .collect()
    };
    flo.push(&t(150.0));
    fhi.push(&t(8000.0));
    let (lf, hf) = (lo.poll(0).unwrap(), hi.poll(0).unwrap());
    assert!(
        col_sum(&lf, 0, 160) > col_sum(&lf, 160, 320),
        "a low tone is on the left"
    );
    assert!(
        col_sum(&hf, 160, 320) > col_sum(&hf, 0, 160),
        "a high tone is on the right"
    );
    // The wave style draws a line.
    let (mut w, fw) = VisualizerSource::new((320, 180), VisualizerStyle::Wave, None);
    fw.push(&t(300.0));
    assert!(lit(&w.poll(0).unwrap(), bg) > 300);
}
