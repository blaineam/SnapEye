//! Output formats: a vertical, square or portrait output cut from the 16:9 program: the window
//! maths, the crop and scale, following a camera with easing, and an engine with a vertical
//! stream beside a full-size recording.

use studio_core::bug::{Anchor, OutputKind};
use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Rect, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::engine::Engine;
use studio_video::format::{crop_scale, window_for, CanvasPreset, CropMode, Follow, OutputFormat};
use studio_video::program::Program;
use studio_video::sources::ColorSource;
use studio_video::{gpu_for_tests, Frame};

fn px(f: &Frame, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2]]
}

/// 160 x 90: the left half red, the right half blue.
fn halves() -> Frame {
    let mut px = Vec::new();
    for _y in 0..90 {
        for x in 0..160 {
            px.extend(if x < 80 {
                [255u8, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            });
        }
    }
    Frame::new(160, 90, px, 0)
}

#[test]
fn presets_have_their_shapes() {
    for (name, w, h) in [
        ("16:9", 1920, 1080),
        ("9:16", 1080, 1920),
        ("1:1", 1080, 1080),
        ("4:5", 1080, 1350),
    ] {
        let p = CanvasPreset::parse(name).unwrap();
        assert_eq!(p.size(), (w, h));
        assert_eq!(p.name(), name);
    }
    assert!(CanvasPreset::parse("3:2").is_none());
}

#[test]
fn the_window_is_the_output_shape_centred_where_asked_and_kept_on_the_program() {
    // 9:16 out of 1920 x 1080: a 607.5 x 1080 window.
    let (x, y, w, h) = window_for((1920, 1080), (1080, 1920), (0.5, 0.5), None);
    assert!((w - 607.5).abs() < 0.5 && (h - 1080.0).abs() < 0.01 && y == 0.0);
    assert!((x - (960.0 - 303.75)).abs() < 0.5, "centred: {x}");
    // Asked for the far left or right edge: kept inside the picture.
    assert_eq!(
        window_for((1920, 1080), (1080, 1920), (0.0, 0.5), None).0,
        0.0
    );
    let right = window_for((1920, 1080), (1080, 1920), (1.0, 0.5), None);
    assert!((right.0 + right.2 - 1920.0).abs() < 0.01);
    // A square from the same: 1080 wide.
    let sq = window_for((1920, 1080), (1080, 1080), (0.25, 0.5), None);
    assert!(
        (sq.2 - 1080.0).abs() < 0.01 && sq.0 == 0.0,
        "kept on the picture: {sq:?}"
    );
    // A limit rectangle: the window fits inside it, around its middle.
    let r = Rect {
        x: 0.5,
        y: 0.0,
        w: 0.4,
        h: 1.0,
    };
    let w = window_for((1920, 1080), (1080, 1920), (0.7, 0.5), Some(r));
    assert!(
        w.0 >= 960.0 - 0.5 && w.0 + w.2 <= 960.0 + 768.0 + 0.5,
        "{w:?}"
    );
}

#[test]
fn crop_and_scale_pick_the_right_part_of_the_picture() {
    let f = halves();
    // The right half, scaled up: blue.
    let right = crop_scale(&f, (80.0, 0.0, 80.0, 90.0), 40, 45);
    assert_eq!(px(&right, 20, 22), [0, 0, 255]);
    let left = crop_scale(&f, (0.0, 0.0, 80.0, 90.0), 40, 45);
    assert_eq!(px(&left, 20, 22), [255, 0, 0]);
    // A window across the join shows both, red then blue, about in the middle.
    let mid = crop_scale(&f, (40.0, 0.0, 80.0, 90.0), 80, 90);
    assert_eq!(px(&mid, 10, 45), [255, 0, 0]);
    assert_eq!(px(&mid, 70, 45), [0, 0, 255]);
    assert_eq!((mid.width, mid.height), (80, 90));
}

#[test]
fn a_following_window_glides_to_its_target() {
    let mut f = Follow::default();
    assert_eq!(f.step((0.2, 0.5), 0.2), (0.2, 0.5), "the first look snaps");
    let mut x = 0.2;
    let mut last = 0.0;
    for _ in 0..30 {
        x = f.step((0.8, 0.5), 0.2).0;
        assert!(x > last, "moves one way");
        last = x;
    }
    assert!((x - 0.8).abs() < 0.01, "arrives: {x}");
    // It never overshoots.
    let mut g = Follow::default();
    g.step((0.0, 0.0), 0.5);
    for _ in 0..20 {
        assert!(g.step((1.0, 1.0), 0.5).0 <= 1.0);
    }
}

fn engine() -> Option<Engine> {
    let mut p = Project::new("t");
    p.canvas.width = 320;
    p.canvas.height = 180;
    p.fps = Fps::F25;
    for id in ["a", "b"] {
        p.sources.push(Source {
            id: id.into(),
            name: id.into(),
            kind: SourceKind::Camera { device: id.into() },
        });
    }
    // Two cameras side by side in one scene, and each full-frame on its own.
    let mut l = Layer::full("a");
    l.transform.rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 0.5,
        h: 1.0,
    };
    let mut r = Layer::full("b");
    r.transform.rect = Rect {
        x: 0.5,
        y: 0.0,
        w: 0.5,
        h: 1.0,
    };
    p.scenes.push(Scene {
        id: "both".into(),
        name: "both".into(),
        layers: vec![l, r],
    });
    let mut e = Engine::new(Studio::new(p), Program::new(gpu_for_tests()?, 320, 180));
    e.add_source("a", Box::new(ColorSource::new(320, 180, [255, 0, 0, 255])));
    e.add_source("b", Box::new(ColorSource::new(320, 180, [0, 0, 255, 255])));
    e.studio.switch(0, "both", None, Origin::Manual).unwrap();
    Some(e)
}

#[test]
fn a_vertical_stream_follows_a_camera_beside_the_full_size_program() {
    let Some(mut e) = engine() else { return };
    e.set_output_format(
        OutputKind::Stream,
        Some(OutputFormat {
            width: 90,
            height: 160,
            crop: CropMode::FollowSource { source: "b".into() },
            follow_speed: 1.0,
        }),
    );
    let out = e.tick(0).unwrap();
    assert_eq!((out.live.width, out.live.height), (320, 180));
    let v = out.for_stream();
    assert_eq!((v.width, v.height), (90, 160), "the stream is vertical");
    assert_eq!(px(v, 45, 80), [0, 0, 255], "it follows the second camera");
    // Following the other one.
    e.set_output_format(
        OutputKind::Stream,
        Some(OutputFormat {
            width: 90,
            height: 160,
            crop: CropMode::FollowSource { source: "a".into() },
            follow_speed: 1.0,
        }),
    );
    let out = e.tick(40_000).unwrap();
    assert_eq!(px(out.for_stream(), 45, 80), [255, 0, 0]);
    // The virtual camera is a square of the middle; the preview is not shaped at all.
    e.set_output_format(
        OutputKind::VirtualCamera,
        Some(OutputFormat::preset(CanvasPreset::Square, CropMode::Center)),
    );
    let sq = e
        .frame_for(OutputKind::VirtualCamera, &out.live, 80_000)
        .unwrap();
    assert_eq!((sq.width, sq.height), (1080, 1080));
    assert!(e
        .frame_for(OutputKind::Preview, &out.live, 80_000)
        .is_none());
}

#[test]
fn the_bug_sits_in_the_corner_of_the_vertical_picture() {
    use studio_core::bug::Mark;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("l.png");
    let file = std::fs::File::create(&path).unwrap();
    let mut enc = png::Encoder::new(file, 8, 4);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .unwrap()
        .write_image_data(&[0u8, 255, 0, 255].repeat(32))
        .unwrap();
    let mut project = Project::new("t");
    project.canvas.width = 320;
    project.canvas.height = 180;
    let mut m = Mark::new("bug", path.to_str().unwrap());
    m.anchor = Anchor::TopLeft;
    m.enabled = true;
    m.fade_in_us = 0;
    m.size_pct = 20.0;
    project.bug.marks.push(m);
    project.sources.push(Source {
        id: "a".into(),
        name: "a".into(),
        kind: SourceKind::Camera { device: "a".into() },
    });
    project.scenes.push(Scene {
        id: "s".into(),
        name: "s".into(),
        layers: vec![Layer::full("a")],
    });
    let Some(gpu) = gpu_for_tests() else { return };
    let mut e = Engine::new(Studio::new(project), Program::new(gpu, 320, 180));
    e.add_source("a", Box::new(ColorSource::new(320, 180, [10, 10, 10, 255])));
    e.studio.switch(0, "s", None, Origin::Manual).unwrap();
    e.set_output_format(
        OutputKind::Stream,
        Some(OutputFormat {
            width: 90,
            height: 160,
            crop: CropMode::Center,
            follow_speed: 1.0,
        }),
    );
    let out = e.tick(1_000_000).unwrap();
    let v = out.for_stream();
    assert_eq!((v.width, v.height), (90, 160));
    // 20% of the vertical picture's width = 18 px, 2% margin: the green mark is at its top left.
    assert_eq!(px(v, 8, 6), [0, 255, 0]);
    assert_eq!(px(v, 70, 150), [10, 10, 10]);
}

#[test]
fn a_vertical_recording_is_made_at_that_shape_follows_the_camera_and_re_renders_the_same() {
    use std::collections::HashMap;
    use studio_core::edit::EditList;
    use studio_video::record::{Manifest, MemoryFactory, MemoryStore, SinkFactory, EDIT_LIST_NAME};
    use studio_video::rerender::{self, IsoReader, MemoryIso, RenderExtras};
    let Some(mut e) = engine() else { return };
    let gpu = gpu_for_tests().unwrap();
    let fmt = OutputFormat {
        width: 90,
        height: 160,
        crop: CropMode::FollowSource { source: "b".into() },
        follow_speed: 1.0,
    };
    e.set_output_format(OutputKind::Recording, Some(fmt.clone()));
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    e.tick(0).unwrap();
    e.start_recording(0, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    for n in 0..25u64 {
        e.tick(Fps::F25.time_of(n)).unwrap();
    }
    let m = e.stop_recording(1_000_000).unwrap();
    // The manifest keeps the canvas the show was drawn at and says what the program was cut to.
    assert_eq!((m.canvas_width, m.canvas_height), (320, 180));
    assert_eq!(m.program_format.as_ref(), Some(&fmt));
    let prog = store.frames(&dir.path().join(m.program.as_ref().unwrap()));
    assert!(prog.len() >= 20);
    assert_eq!(
        (prog[5].width, prog[5].height),
        (90, 160),
        "the program file is vertical"
    );
    assert_eq!(
        px(&prog[5], 45, 80),
        [0, 0, 255],
        "and shows the followed camera"
    );
    // The camera files keep their own size.
    let cam = store.frames(&dir.path().join(&m.sources[0].file));
    assert_eq!((cam[0].width, cam[0].height), (320, 180));
    // The manifest survives a round trip through its file.
    let back = Manifest::read(dir.path()).unwrap();
    assert_eq!(back.program_format, Some(fmt.clone()));
    // A re-render draws at the canvas and cuts the same way.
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
    let mut program = Program::new(gpu, 320, 180);
    let out = MemoryStore::default();
    let mut f = MemoryFactory(out.clone());
    let path = dir.path().join("final.mp4");
    let mut sink = f.create(&path, 90, 160, m.fps).unwrap();
    rerender::render_kept_media(
        &e.studio.project().clone(),
        &edit,
        &mut readers,
        RenderExtras {
            media: None,
            format: m.program_format.as_ref(),
        },
        &mut program,
        None,
        rerender::TitleSource::None,
        m.fps,
        m.length_us,
        None,
        sink.as_mut(),
        &mut |_, _| true,
    )
    .unwrap();
    let _ = sink.finish();
    let frames = out.frames(&path);
    assert!(frames.len() >= 20);
    assert_eq!((frames[5].width, frames[5].height), (90, 160));
    assert_eq!(px(&frames[5], 45, 80), [0, 0, 255]);
}
