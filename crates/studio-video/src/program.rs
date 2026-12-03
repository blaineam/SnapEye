//! The program: what is on air at a moment, drawn through the compositor. The same code draws a
//! live show (from a running `Studio`) and a re-render (from an edit list and the ISO files), so
//! the two come out identical.

use std::collections::HashMap;
use std::sync::Arc;

use studio_core::edit::EditList;
use studio_core::project::Project;
use studio_core::studio::Studio;
use studio_core::time::Micros;
use studio_core::title::TitleLook;
use studio_core::transition::TransitionFrame;

use crate::caption::CaptionLayer;
use crate::compositor::{Compositor, GpuImage, SceneFx};
use crate::frame::Frame;
use crate::gpu::Gpu;
use crate::titleraster::{RenderedTitle, SimpleTitleRaster, TitleRasterizer};

/// Everything needed to draw one program frame.
#[derive(Clone, Debug)]
pub struct Plan {
    /// The scene that is going out in a transition (or `None`).
    pub outgoing: Option<String>,
    pub incoming: Option<String>,
    /// The transition in flight, with its colour for dips; `None` is a steady picture.
    pub transition: Option<TransitionFrame>,
    /// Titles on air: rendered HTML and animation.
    pub titles: Vec<(String, TitleLook)>,
}

impl Plan {
    /// What the live show shows at `now` on the show clock.
    pub fn from_studio(studio: &mut Studio, now: Micros) -> Plan {
        let titles = studio.title_looks(now);
        let program = studio.program().cloned();
        let mut plan = Plan {
            outgoing: None,
            incoming: program,
            transition: None,
            titles,
        };
        if let Some((from, to, tf)) = studio.transition_frame(now) {
            if !tf.done {
                plan.outgoing = from.cloned();
                plan.incoming = Some(to.clone());
                plan.transition = Some(tf);
            }
        }
        plan
    }

    /// What the recorded edit list shows `t` after the recording started.
    pub fn from_edit_list(list: &EditList, t: Micros) -> Plan {
        let idx = list.events.iter().rposition(|e| e.at <= t);
        let Some(i) = idx else {
            return Plan {
                outgoing: None,
                incoming: None,
                transition: None,
                titles: vec![],
            };
        };
        let ev = &list.events[i];
        let mut plan = Plan {
            outgoing: None,
            incoming: Some(ev.scene.clone()),
            transition: None,
            titles: vec![],
        };
        let elapsed = t - ev.at;
        if i > 0 && elapsed < ev.transition.duration_us() {
            let tf = ev.transition.frame(elapsed);
            if !tf.done {
                plan.outgoing = Some(list.events[i - 1].scene.clone());
                plan.transition = Some(tf);
            }
        }
        plan
    }
}

struct Slot {
    image: GpuImage,
    last_pts: Micros,
}

/// Owns the compositor, the source pictures on the GPU and the scratch targets.
pub struct Program {
    comp: Compositor,
    slots: HashMap<String, Slot>,
    a: GpuImage,
    b: GpuImage,
    out: GpuImage,
    raster: Box<dyn TitleRasterizer + Send>,
    title_cache: HashMap<String, (GpuImage, studio_core::scene::Rect)>,
    captions: Option<CaptionLayer>,
}

impl Program {
    pub fn new(gpu: Arc<Gpu>, width: u32, height: u32) -> Program {
        let comp = Compositor::new(gpu, width, height);
        Program {
            a: comp.target(),
            b: comp.target(),
            out: comp.target(),
            comp,
            slots: HashMap::new(),
            raster: Box::new(SimpleTitleRaster),
            title_cache: HashMap::new(),
            captions: None,
        }
    }

    /// Burn captions into every frame rendered from now on. The cues must be on the same clock as
    /// the `pts` passed to [`Program::render`].
    pub fn set_captions(&mut self, layer: Option<CaptionLayer>) {
        self.captions = layer;
    }

    /// Burn a caption layer into a picture that has already been rendered (the delayed stream
    /// output) at display time `t`.
    pub fn burn_captions(&mut self, frame: &Frame, layer: &CaptionLayer, t: Micros) -> Frame {
        let Some(c) = layer.render(t, frame.width, frame.height) else {
            return frame.clone();
        };
        let base = self.comp.upload(frame);
        let img = self.comp.upload(&c.frame);
        self.comp.overlay(&base, &img, c.rect, c.alpha, 0.0, 0.0);
        self.comp.read(&base, frame.pts)
    }

    pub fn captions_mut(&mut self) -> Option<&mut CaptionLayer> {
        self.captions.as_mut()
    }

    pub fn compositor(&self) -> &Compositor {
        &self.comp
    }

    pub fn set_title_rasterizer(&mut self, r: Box<dyn TitleRasterizer + Send>) {
        self.raster = r;
        self.title_cache.clear();
    }

    /// Give the latest picture of a source. The GPU image is reused while the size stays.
    pub fn set_source_frame(&mut self, id: &str, f: &Frame) {
        match self.slots.get_mut(id) {
            Some(s) if (s.image.width, s.image.height) == (f.width, f.height) => {
                self.comp.write(&s.image, f);
                s.last_pts = f.pts;
            }
            _ => {
                self.slots.insert(
                    id.into(),
                    Slot {
                        image: self.comp.upload(f),
                        last_pts: f.pts,
                    },
                );
            }
        }
    }

    pub fn forget_source(&mut self, id: &str) {
        self.slots.remove(id);
    }

    pub fn source_pts(&self, id: &str) -> Option<Micros> {
        self.slots.get(id).map(|s| s.last_pts)
    }

    /// Draw one scene on its own (preview, thumbnails). Returns sources that had no picture.
    pub fn render_scene(
        &mut self,
        project: &Project,
        scene: &str,
        fx: &SceneFx,
    ) -> (Frame, Vec<String>) {
        let slots = &self.slots;
        let missing = match project.scene(scene) {
            Some(s) => {
                self.comp
                    .render_scene(s, &|id| slots.get(id).map(|x| &x.image), fx, &self.out)
            }
            None => {
                self.comp.clear(&self.out);
                vec![]
            }
        };
        (self.comp.read(&self.out, 0), missing)
    }

    /// Draw the program for `plan`. `stinger` is the stinger video's current frame, if the plan
    /// has a stinger in flight.
    pub fn render(
        &mut self,
        project: &Project,
        plan: &Plan,
        fx: &SceneFx,
        stinger: Option<&Frame>,
        pts: Micros,
    ) -> Frame {
        let slots = &self.slots;
        let images = |id: &str| slots.get(id).map(|x| &x.image);
        let scene = |id: &Option<String>| id.as_deref().and_then(|i| project.scene(i));
        match (
            &plan.transition,
            scene(&plan.outgoing),
            scene(&plan.incoming),
        ) {
            (Some(tf), Some(from), Some(to)) => {
                self.comp.render_scene(from, &images, fx, &self.a);
                self.comp.render_scene(to, &images, fx, &self.b);
                let st = stinger.map(|f| self.comp.upload(f));
                self.comp
                    .render_transition(&self.a, &self.b, tf, st.as_ref(), &self.out);
            }
            (_, _, Some(to)) => {
                self.comp.render_scene(to, &images, fx, &self.out);
            }
            _ => self.comp.clear(&self.out),
        }
        for (html, look) in &plan.titles {
            let (w, h) = (self.comp.width, self.comp.height);
            let raster = &self.raster;
            let (img, rect) = self.title_cache.entry(html.clone()).or_insert_with(|| {
                let RenderedTitle { frame, rect } = raster.rasterize(html, w, h);
                (self.comp.upload(&frame), rect)
            });
            self.comp
                .overlay(&self.out, img, *rect, look.alpha, look.dx, look.dy);
        }
        if let Some(c) = self
            .captions
            .as_ref()
            .and_then(|l| l.render(pts, self.comp.width, self.comp.height))
        {
            let img = self.comp.upload(&c.frame);
            self.comp
                .overlay(&self.out, &img, c.rect, c.alpha, 0.0, 0.0);
        }
        self.comp.read(&self.out, pts)
    }
}
