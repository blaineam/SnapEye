//! The program: what is on air at a moment, drawn through the compositor. The same code draws a
//! live show (from a running `Studio`) and a re-render (from an edit list and the ISO files), so
//! the two come out identical.

use std::collections::HashMap;
use std::sync::Arc;

use studio_core::edit::EditList;
use studio_core::project::Project;
use studio_core::scene::Scene;
use studio_core::studio::Studio;
use studio_core::time::Micros;
use studio_core::title::TitleLook;
use studio_core::transition::TransitionFrame;

use crate::caption::CaptionLayer;
use crate::colorstage::{ColorStage, PreparedGrade};
use crate::compositor::{Compositor, GpuImage, SceneFx};
use crate::frame::Frame;
use crate::gpu::Gpu;
use crate::titleraster::{RenderedTitle, SimpleTitleRaster, TitleRasterizer};
use studio_color::Grade;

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
    /// The picture after the per-source colour stage (when the source has a grade).
    graded: Option<GpuImage>,
    last_pts: Micros,
}

impl Slot {
    /// What the compositor should draw for this source.
    fn shown(&self) -> &GpuImage {
        self.graded.as_ref().unwrap_or(&self.image)
    }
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
    stage: ColorStage,
    grades: HashMap<String, PreparedGrade>,
    layout_keys: HashMap<String, crate::compositor::ChromaKey>,
    label_cache: HashMap<(String, u32), Frame>,
    layout: Option<crate::layout::LayoutFrame>,
    scene_tiles: HashMap<String, Vec<studio_core::layout::TileLayer>>,
    speaking: std::collections::BTreeMap<String, f32>,
}

impl Program {
    pub fn new(gpu: Arc<Gpu>, width: u32, height: u32) -> Program {
        let stage = ColorStage::new(gpu.clone());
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
            stage,
            grades: HashMap::new(),
            layout_keys: HashMap::new(),
            label_cache: HashMap::new(),
            layout: None,
            scene_tiles: HashMap::new(),
            speaking: Default::default(),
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

    /// Put a layout on air (drawn instead of the plan's scene) or take it off. Set before each
    /// [`Program::render`]; the live engine and the re-render both do, from the same timeline.
    pub fn set_layout(&mut self, frame: Option<crate::layout::LayoutFrame>) {
        self.layout = frame;
    }

    /// The resolved tiles of scenes that use a layout (`Studio::scene_tiles`, or `tiles_at` in a
    /// re-render): drawn instead of those scenes' plain layers.
    pub fn set_scene_tiles(&mut self, tiles: HashMap<String, Vec<studio_core::layout::TileLayer>>) {
        self.scene_tiles = tiles;
    }

    /// How much each source is speaking (0..1), for tile highlights.
    pub fn set_speaking_levels(&mut self, levels: std::collections::BTreeMap<String, f32>) {
        self.speaking = levels;
    }

    /// A scene made of layout tiles, with their styles as effects.
    fn tiles_scene(
        &mut self,
        project: &Project,
        id: &str,
        tiles: &[studio_core::layout::TileLayer],
        fx: &SceneFx,
    ) -> (Scene, SceneFx) {
        let mut order: Vec<&studio_core::layout::TileLayer> = tiles.iter().collect();
        order.sort_by_key(|t| t.z);
        let (cw, ch) = (self.comp.width as f32, self.comp.height as f32);
        let mut out = fx.clone();
        let mut layers = Vec::new();
        for (i, t) in order.iter().enumerate() {
            let st = &t.style;
            let r = t.layer.transform.rect;
            let sp = if st.highlight_speaking {
                self.speaking
                    .get(&t.layer.source)
                    .copied()
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0)
            } else {
                0.0
            };
            let radius = st.corner_radius * (r.w * cw).min(r.h * ch);
            let (mut border_px, mut col) = st.border.map_or((0.0, [255u8, 255, 255, 255]), |b| {
                (b.width * cw, [b.color[0], b.color[1], b.color[2], 255])
            });
            if sp > 0.0 {
                let hl = [60u8, 180, 120, 255];
                for k in 0..4 {
                    col[k] = (f32::from(col[k]) + (f32::from(hl[k]) - f32::from(col[k])) * sp)
                        .round() as u8;
                }
                border_px = border_px.max(0.004 * cw) + sp * 0.004 * cw;
            }
            let label = if st.label {
                project
                    .sources
                    .iter()
                    .find(|s| s.id == t.layer.source)
                    .map(|s| {
                        let key = (s.name.clone(), self.comp.height);
                        self.label_cache
                            .entry(key)
                            .or_insert_with(|| name_plate(&s.name, self.comp.height))
                            .clone()
                    })
            } else {
                None
            };
            if radius > 0.0 || border_px > 0.0 || st.shadow || label.is_some() {
                out.tiles.insert(
                    (id.to_string(), i),
                    crate::compositor::TileFx {
                        radius_px: radius,
                        border_px,
                        border_rgba: col,
                        shadow: st.shadow,
                        label,
                    },
                );
            }
            let mut layer = t.layer.clone();
            layer.visible = layer.visible && layer.opacity > 0.0;
            layers.push(layer);
        }
        (
            Scene {
                id: id.into(),
                name: id.into(),
                layers,
            },
            out,
        )
    }

    /// Key a source wherever it appears as a tile (a keyed presenter over content).
    pub fn set_layout_key(&mut self, source: &str, key: Option<crate::compositor::ChromaKey>) {
        match key {
            Some(k) => self.layout_keys.insert(source.into(), k),
            None => self.layout_keys.remove(source),
        };
    }

    /// The scene and the tile effects for a layout frame.
    fn layout_scene(&mut self, f: &crate::layout::LayoutFrame, fx: &SceneFx) -> (Scene, SceneFx) {
        const ID: &str = "layout";
        let scene = f.to_scene(ID);
        let mut out = fx.clone();
        let h = self.comp.height as f32;
        for (i, t) in f.tiles.iter().enumerate() {
            let sp = t.speaking.clamp(0.0, 1.0);
            let mix =
                |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * sp).round() as u8;
            let (b, hl) = (t.style.border_rgba, t.style.highlight_rgba);
            let border_px = t.style.border * h + sp * 0.004 * h;
            let label = t.label.as_ref().map(|name| {
                let key = (name.clone(), self.comp.height);
                self.label_cache
                    .entry(key)
                    .or_insert_with(|| name_plate(name, self.comp.height))
                    .clone()
            });
            if t.style.radius > 0.0 || border_px > 0.0 || t.style.shadow || label.is_some() {
                out.tiles.insert(
                    (ID.into(), i),
                    crate::compositor::TileFx {
                        radius_px: t.style.radius * h,
                        border_px,
                        border_rgba: [
                            mix(b[0], hl[0]),
                            mix(b[1], hl[1]),
                            mix(b[2], hl[2]),
                            mix(b[3], hl[3]),
                        ],
                        shadow: t.style.shadow,
                        label,
                    },
                );
            }
            if let Some(k) = self.layout_keys.get(&t.source) {
                out.by_scene.insert((ID.into(), i), *k);
            }
        }
        (scene, out)
    }

    pub fn compositor(&self) -> &Compositor {
        &self.comp
    }

    pub fn set_title_rasterizer(&mut self, r: Box<dyn TitleRasterizer + Send>) {
        self.raster = r;
        self.title_cache.clear();
    }

    /// Give the latest picture of a source. The GPU image is reused while the size stays. If the
    /// source has a colour grade (see [`Program::set_source_grade`]) it is applied here, before
    /// the picture is keyed or composited.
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
                        graded: None,
                        last_pts: f.pts,
                    },
                );
            }
        }
        self.regrade(id);
    }

    /// Set (or clear, with `None` or an identity grade) the colour correction of a source: a 3x3
    /// matrix and CDL in linear light and an optional 3D LUT. Applied to every frame of the source
    /// before keying and compositing, identically in the live program and in the re-render.
    pub fn set_source_grade(&mut self, id: &str, grade: Option<&Grade>) {
        match grade {
            Some(g) if !g.is_identity() => {
                self.grades.insert(id.into(), self.stage.prepare(g));
            }
            _ => {
                self.grades.remove(id);
                if let Some(s) = self.slots.get_mut(id) {
                    s.graded = None;
                }
            }
        }
        self.regrade(id);
    }

    fn regrade(&mut self, id: &str) {
        let (Some(g), Some(s)) = (self.grades.get(id), self.slots.get_mut(id)) else {
            return;
        };
        let (w, h) = (s.image.width, s.image.height);
        if s.graded
            .as_ref()
            .is_none_or(|i| (i.width, i.height) != (w, h))
        {
            s.graded = Some(self.comp.new_image(w, h));
        }
        if let Some(out) = &s.graded {
            self.stage.apply(&s.image, g, out);
        }
    }

    pub fn forget_source(&mut self, id: &str) {
        self.slots.remove(id);
        self.grades.remove(id);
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
                    .render_scene(s, &|id| slots.get(id).map(Slot::shown), fx, &self.out)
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
        let layout = self.layout.clone();
        let layout_scene = layout.as_ref().map(|f| self.layout_scene(f, fx));
        // Scenes that use a layout are drawn from their resolved tiles.
        let mut over: HashMap<String, Scene> = HashMap::new();
        let mut fx = fx.clone();
        for id in plan.outgoing.iter().chain(plan.incoming.iter()) {
            if let Some(tiles) = self.scene_tiles.get(id).cloned() {
                let (sc, f2) = self.tiles_scene(project, id, &tiles, &fx);
                fx = f2;
                over.insert(id.clone(), sc);
            }
        }
        let fx = &fx;
        let slots = &self.slots;
        let images = |id: &str| slots.get(id).map(Slot::shown);
        let scene = |id: &Option<String>| {
            id.as_deref()
                .and_then(|i| over.get(i).or_else(|| project.scene(i)))
        };
        if let Some((sc, lfx)) = &layout_scene {
            self.comp.render_scene(sc, &images, lfx, &self.out);
        } else {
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

/// The name plate on a tile: white text on a translucent dark bar, sized to the canvas height.
fn name_plate(name: &str, canvas_h: u32) -> Frame {
    use crate::titleraster::blit_text;
    let scale = ((canvas_h as f32 * 0.03) / 8.0).round().max(1.0) as u32;
    let pad = scale * 2;
    let chars = name.chars().count().max(1) as u32;
    let (w, h) = (chars * 8 * scale + 2 * pad, 8 * scale + 2 * pad);
    let mut f = Frame::solid(w, h, [0, 0, 0, 170], 0);
    blit_text(&mut f, name, pad, pad, scale, [255, 255, 255, 255]);
    f
}
