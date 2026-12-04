//! A title with a CSS `@keyframes` animation moves in the live program and in the re-render: the
//! engine draws it again each frame at its age, and a still title is drawn once.

use std::collections::{BTreeMap, HashMap};

use studio_core::edit::{EditList, Origin};
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{secs, Fps};
use studio_core::title::{TitleAnim, TitleTemplate};
use studio_video::engine::Engine;
use studio_video::htmltitle::HtmlTitleRaster;
use studio_video::program::Program;
use studio_video::record::{MemoryFactory, MemoryStore};
use studio_video::rerender::{self, IsoReader, MemoryIso, TitleSource};
use studio_video::sources::ColorSource;
use studio_video::{gpu_for_tests, Frame};

const W: u32 = 160;
const H: u32 = 90;

fn project() -> Project {
    let mut p = Project::new("t");
    p.canvas.width = W;
    p.canvas.height = H;
    p.fps = Fps::F25;
    p.sources.push(Source {
        id: "cam".into(),
        name: "cam".into(),
        kind: SourceKind::Camera {
            device: "cam".into(),
        },
    });
    p.scenes.push(Scene {
        id: "s".into(),
        name: "s".into(),
        layers: vec![Layer::full("cam")],
    });
    // A green bar across the top that fades in over one second and slides in from the left.
    let bar = |animated: bool| {
        format!(
            r#"<style>@keyframes in {{ from {{ opacity: 0; left: -80px }} to {{ opacity: 1; left: 0px }} }}</style>
               <div style="position:absolute;top:0;width:100%;height:30%;background:#00ff00;{}"></div>"#,
            if animated {
                "animation:in 1s linear"
            } else {
                ""
            }
        )
    };
    for (id, animated) in [("fader", true), ("still", false)] {
        p.titles.push(TitleTemplate {
            id: id.into(),
            name: id.into(),
            html: bar(animated),
            fields: vec![],
            anim: TitleAnim::Fade,
            anim_us: 0, // the engine's own fade is out of the way: only the CSS moves
        });
    }
    p
}

#[test]
fn an_animated_title_is_mid_animation_in_the_live_frame_and_the_re_render_matches() {
    let Some(gpu) = gpu_for_tests() else { return };
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let mut eng = Engine::new(Studio::new(project()), Program::new(gpu.clone(), W, H));
    eng.program_mut()
        .set_title_rasterizer(Box::new(HtmlTitleRaster));
    eng.add_source("cam", Box::new(ColorSource::new(W, H, [0, 0, 0, 255])));
    eng.studio.switch(0, "s", None, Origin::Manual).unwrap();
    eng.start_recording(0, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    let mut live = Vec::new();
    for n in 0..50u64 {
        let now = Fps::F25.time_of(n);
        if n == 0 {
            eng.studio
                .show_title(now, "fader", BTreeMap::new())
                .unwrap();
        }
        live.push(eng.tick(now).unwrap().live);
    }
    let m = eng.stop_recording(secs(2)).unwrap();
    // Top-right pixel of the bar: the bar slides in from the left, so the right edge is reached
    // only when it is nearly home; green rises with opacity.
    let green = |f: &Frame, x: u32| f.pixel(x, 5)[1];
    // t = 0: nothing yet (opacity 0).
    assert!(
        green(&live[0], 20) < 10,
        "invisible at the start: {}",
        green(&live[0], 20)
    );
    // t = 0.5 s: half opaque and half the way in (left is -40 of -80 to 0): the bar spans
    // -40 to 120 on this 160 px canvas, so the left part is green at half strength and the
    // right edge is not reached yet.
    let mid = &live[12];
    let g = green(mid, 10);
    assert!((100..=156).contains(&g), "half opaque at 0.5 s: {g}");
    assert!(
        green(mid, 150) < 10,
        "the right edge is still empty: {}",
        green(mid, 150)
    );
    // t >= 1 s: fully in.
    assert_eq!(green(&live[30], 10), 255);
    assert_eq!(green(&live[30], 150), 255);

    // The re-render draws the same frames from the edit list's title events.
    let edit =
        EditList::from_json(&std::fs::read_to_string(dir.path().join("edit-list.json")).unwrap())
            .unwrap();
    let mut readers: HashMap<String, Box<dyn IsoReader>> = HashMap::new();
    readers.insert(
        "cam".into(),
        Box::new(MemoryIso::new(
            store.frames(&dir.path().join(&m.sources[0].file)),
        )),
    );
    let mut program = Program::new(gpu, W, H);
    program.set_title_rasterizer(Box::new(HtmlTitleRaster));
    let sink_store = MemoryStore::default();
    let mut sink = studio_video::record::SinkFactory::create(
        &mut MemoryFactory(sink_store.clone()),
        &dir.path().join("out.mp4"),
        W,
        H,
        Fps::F25,
    )
    .unwrap();
    rerender::render_progress(
        &project(),
        &edit,
        &mut readers,
        &mut program,
        None,
        TitleSource::EditList,
        Fps::F25,
        secs(2),
        sink.as_mut(),
        &mut |_, _| true,
    )
    .unwrap();
    let again = sink_store.frames(&dir.path().join("out.mp4"));
    for n in [0usize, 6, 12, 18, 30] {
        for x in [10u32, 100, 150] {
            let (a, b) = (green(&live[n], x), green(&again[n], x));
            assert!(
                a.abs_diff(b) <= 6,
                "frame {n} x {x}: live {a}, re-render {b}"
            );
        }
    }
}

/// Counts how often each kind of drawing is asked for.
struct Counting {
    inner: HtmlTitleRaster,
    still: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    animated: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl studio_video::titleraster::TitleRasterizer for Counting {
    fn rasterize(&self, html: &str, w: u32, h: u32) -> studio_video::titleraster::RenderedTitle {
        self.still.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.rasterize(html, w, h)
    }
    fn animated(&self, html: &str) -> bool {
        self.inner.animated(html)
    }
    fn rasterize_at(
        &self,
        html: &str,
        w: u32,
        h: u32,
        age: u64,
    ) -> studio_video::titleraster::RenderedTitle {
        self.animated
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.rasterize_at(html, w, h, age)
    }
}

#[test]
fn a_still_title_is_drawn_once_and_kept_while_an_animated_one_is_drawn_each_frame() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let Some(gpu) = gpu_for_tests() else { return };
    let (still, animated) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let mut eng = Engine::new(Studio::new(project()), Program::new(gpu, W, H));
    eng.program_mut().set_title_rasterizer(Box::new(Counting {
        inner: HtmlTitleRaster,
        still: still.clone(),
        animated: animated.clone(),
    }));
    eng.add_source("cam", Box::new(ColorSource::new(W, H, [0, 0, 0, 255])));
    eng.studio.switch(0, "s", None, Origin::Manual).unwrap();
    eng.studio.show_title(0, "still", BTreeMap::new()).unwrap();
    for n in 0..20u64 {
        eng.tick(Fps::F25.time_of(n)).unwrap();
    }
    assert_eq!(still.load(Ordering::SeqCst), 1, "drawn once");
    assert_eq!(animated.load(Ordering::SeqCst), 0);
    eng.studio
        .show_title(Fps::F25.time_of(20), "fader", BTreeMap::new())
        .unwrap();
    for n in 20..40u64 {
        eng.tick(Fps::F25.time_of(n)).unwrap();
    }
    assert_eq!(
        still.load(Ordering::SeqCst),
        1,
        "the still one is still not drawn again"
    );
    let n = animated.load(Ordering::SeqCst);
    assert!(n >= 19, "the animated one is drawn about every frame: {n}");
}
