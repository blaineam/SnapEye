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
use crate::compositor::{Compositor, GpuImage, PendingRead, SceneFx};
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
    /// The newest pictures of sources whose program picture is held back to meet the sound, for the operator's own view: beside the
    /// held ones, so neither is sent to the GPU twice.
    newest: HashMap<String, (Slot, crate::frame::Pixels)>,
    a: GpuImage,
    b: GpuImage,
    out: GpuImage,
    raster: Box<dyn TitleRasterizer + Send>,
    title_cache: HashMap<String, (GpuImage, studio_core::scene::Rect)>,
    /// When each title on air first appeared (on the render clock), so a title's CSS animation
    /// has an age.
    title_seen: HashMap<String, Micros>,
    captions: Option<CaptionLayer>,
    stage: ColorStage,
    grades: HashMap<String, PreparedGrade>,
    layout_keys: HashMap<String, crate::compositor::ChromaKey>,
    label_cache: HashMap<(String, u32), Frame>,
    scene_tiles: HashMap<String, Vec<studio_core::layout::TileLayer>>,
    /// While the program is drawn small for a preview nobody records or sends (see [`Program::set_lite`]): the canvas-sized
    /// targets and the canvas size, kept to swap back to without making them again.
    full: Option<Full>,
    /// The targets of the last lighter size, kept while the program is at the canvas: a recording's turn draws the program at the
    /// canvas and the operator's view at the screen's size, thirty times a second.
    spare: Option<Full>,
}

/// Title pictures kept hold at most this much (an animated title leaves one behind for every picture).
const TITLES_KEPT_BYTES: u64 = 192 << 20;

/// The canvas-sized targets and size set aside while the program is drawn at a lighter size.
struct Full {
    a: GpuImage,
    b: GpuImage,
    out: GpuImage,
    size: (u32, u32),
}

impl Program {
    /// The size the program renders at (what the program file is made at).
    pub fn size(&self) -> (u32, u32) {
        (self.comp.width, self.comp.height)
    }

    /// Make the program at a new size from the next picture on, keeping every source picture, grade, title and the rest of what is
    /// loaded. Pictures already rendered are untouched. (Targets the size of the canvas are rebuilt; cached title and label pictures
    /// were drawn for the old size and are dropped to be drawn again.)
    pub fn resize(&mut self, width: u32, height: u32) {
        self.set_lite(None);
        self.spare = None;
        if (width, height) == self.size() {
            return;
        }
        self.comp.width = width;
        self.comp.height = height;
        self.a = self.comp.target();
        self.b = self.comp.target();
        self.out = self.comp.target();
        self.title_cache.clear();
        self.label_cache.clear();
    }

    pub fn new(gpu: Arc<Gpu>, width: u32, height: u32) -> Program {
        let stage = ColorStage::new(gpu.clone());
        let comp = Compositor::new(gpu, width, height);
        Program {
            a: comp.target(),
            b: comp.target(),
            out: comp.target(),
            comp,
            slots: HashMap::new(),
            newest: HashMap::new(),
            raster: Box::new(SimpleTitleRaster),
            title_cache: HashMap::new(),
            title_seen: HashMap::new(),
            captions: None,
            stage,
            grades: HashMap::new(),
            layout_keys: HashMap::new(),
            label_cache: HashMap::new(),
            scene_tiles: HashMap::new(),
            full: None,
            spare: None,
        }
    }

    /// The size the program is made at when it is not drawn lighter: the canvas.
    pub fn canvas_size(&self) -> (u32, u32) {
        self.full.as_ref().map_or_else(|| self.size(), |f| f.size)
    }

    /// Draw the program (and its read-back) at `size` instead of the canvas from the next picture on, or back at the canvas with
    /// `None`. Nothing is lost that a person looking at the picture could see: it is for a preview that only needs the pixels the
    /// screen shows, while nothing is recorded or sent (the caller decides; a recording or a stream is always made at the canvas).
    /// The canvas-sized targets are kept, so going back is a swap, not a new allocation. A size at or above the canvas is the canvas.
    pub fn set_lite(&mut self, size: Option<(u32, u32)>) {
        let canvas = self.canvas_size();
        let size = size
            .map(|(w, h)| (w.clamp(2, canvas.0), h.clamp(2, canvas.1)))
            .filter(|s| *s != canvas);
        if size == self.full.is_some().then(|| self.size()) {
            return;
        }
        if let Some(f) = self.full.take() {
            self.spare = Some(self.swap_targets(f));
        }
        if let Some((w, h)) = size {
            let next = match self.spare.take() {
                Some(s) if s.size == (w, h) => s,
                _ => Full {
                    a: self.comp.new_image(w, h),
                    b: self.comp.new_image(w, h),
                    out: self.comp.new_image(w, h),
                    size: (w, h),
                },
            };
            self.full = Some(self.swap_targets(next));
        }
        // (Titles and name plates are kept by the size they were drawn for.)
    }

    /// Draw into `t` from now on; returns the targets in use until now.
    fn swap_targets(&mut self, t: Full) -> Full {
        let size = self.size();
        (self.comp.width, self.comp.height) = t.size;
        Full {
            a: std::mem::replace(&mut self.a, t.a),
            b: std::mem::replace(&mut self.b, t.b),
            out: std::mem::replace(&mut self.out, t.out),
            size,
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

    /// The resolved tiles of scenes that use a layout (`Studio::scene_tiles`, or `tiles_at` in a
    /// re-render): drawn instead of those scenes' plain layers.
    pub fn set_scene_tiles(&mut self, tiles: HashMap<String, Vec<studio_core::layout::TileLayer>>) {
        self.scene_tiles = tiles;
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
            let sp = if st.highlight_speaking && t.speaking {
                1.0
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
            if let Some(k) = self.layout_keys.get(&t.layer.source) {
                out.by_scene.insert((id.to_string(), i), *k);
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
        let slot = self.slots.remove(id);
        let slot = self.filled(id, slot, f);
        self.slots.insert(id.into(), slot);
    }

    /// `slot` (or a new one, when there is none or the size changed) holding `f`, graded as the source is.
    fn filled(&self, id: &str, slot: Option<Slot>, f: &Frame) -> Slot {
        let mut slot = match slot {
            Some(mut s) if (s.image.width, s.image.height) == (f.width, f.height) => {
                self.comp.write(&s.image, f);
                s.last_pts = f.pts;
                s
            }
            _ => Slot {
                image: self.comp.upload(f),
                graded: None,
                last_pts: f.pts,
            },
        };
        self.grade_slot(id, &mut slot);
        slot
    }

    /// The newest pictures of the sources held back in the program (see [`Program::begin_newest`]). One already there is not sent
    /// to the GPU again; a source that is not named is drawn as the program has it.
    pub fn set_newest(&mut self, pictures: &[(String, Frame)]) {
        self.newest
            .retain(|id, _| pictures.iter().any(|(i, _)| i == id));
        for (id, f) in pictures {
            let was = self.newest.remove(id);
            let kept = match was {
                Some((s, px)) if px.same_as(&f.rgba) => (s, px),
                was => {
                    let slot = self.filled(id, was.map(|(s, _)| s), f);
                    (slot, f.rgba.clone())
                }
            };
            self.newest.insert(id.clone(), kept);
        }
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
            }
        }
        if let Some(mut s) = self.slots.remove(id) {
            self.grade_slot(id, &mut s);
            self.slots.insert(id.into(), s);
        }
        if let Some((mut s, px)) = self.newest.remove(id) {
            self.grade_slot(id, &mut s);
            self.newest.insert(id.into(), (s, px));
        }
    }

    fn grade_slot(&self, id: &str, s: &mut Slot) {
        let Some(g) = self.grades.get(id) else {
            s.graded = None;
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
        self.newest.remove(id);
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
        let (read, missing) = self.begin_scene(project, scene, fx);
        self.comp.wait();
        (self.comp.end_read(read), missing)
    }

    /// As [`Program::render_scene`], asking the GPU for the picture without waiting for it (see [`Compositor::begin_read`]).
    pub fn begin_scene(
        &mut self,
        project: &Project,
        scene: &str,
        fx: &SceneFx,
    ) -> (PendingRead, Vec<String>) {
        // A scene that uses a layout is drawn from its resolved tiles, as on air.
        let tiled = self
            .scene_tiles
            .get(scene)
            .cloned()
            .map(|tiles| self.tiles_scene(project, scene, &tiles, fx));
        let (tiled, mut fx) = match tiled {
            Some((s, f)) => (Some(s), f),
            None => (None, fx.clone()),
        };
        let slots = &self.slots;
        fx.whole.extend(shown_whole(project));
        fx.fixes = project.orientations.clone().into_iter().collect();
        let missing = match tiled.as_ref().or_else(|| project.scene(scene)) {
            Some(s) => {
                self.comp
                    .render_scene(s, &|id| slots.get(id).map(Slot::shown), &fx, &self.out)
            }
            None => {
                self.comp.clear(&self.out);
                vec![]
            }
        };
        (self.comp.begin_read(&self.out, 0), missing)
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
        let read = self.begin_render(project, plan, fx, stinger, pts);
        self.comp.wait();
        self.comp.end_read(read)
    }

    /// As [`Program::render`], asking the GPU for the picture without waiting for it (see [`Compositor::begin_read`]).
    pub fn begin_render(
        &mut self,
        project: &Project,
        plan: &Plan,
        fx: &SceneFx,
        stinger: Option<&Frame>,
        pts: Micros,
    ) -> PendingRead {
        self.begin(project, plan, fx, stinger, pts, false)
    }

    /// As [`Program::begin_render`], made of the pictures given to [`Program::set_newest`] where there are any: the operator's own
    /// view while the program's pictures wait for the sound.
    pub fn begin_newest(
        &mut self,
        project: &Project,
        plan: &Plan,
        fx: &SceneFx,
        stinger: Option<&Frame>,
        pts: Micros,
    ) -> PendingRead {
        self.begin(project, plan, fx, stinger, pts, true)
    }

    fn begin(
        &mut self,
        project: &Project,
        plan: &Plan,
        fx: &SceneFx,
        stinger: Option<&Frame>,
        pts: Micros,
        newest: bool,
    ) -> PendingRead {
        // Scenes that use a layout are drawn from their resolved tiles.
        let mut over: HashMap<String, Scene> = HashMap::new();
        let mut fx = fx.clone();
        fx.whole.extend(shown_whole(project));
        fx.fixes = project.orientations.clone().into_iter().collect();
        for id in plan.outgoing.iter().chain(plan.incoming.iter()) {
            if let Some(tiles) = self.scene_tiles.get(id).cloned() {
                let (sc, f2) = self.tiles_scene(project, id, &tiles, &fx);
                fx = f2;
                over.insert(id.clone(), sc);
            }
        }
        let fx = &fx;
        let (slots, fresh) = (&self.slots, &self.newest);
        let images = |id: &str| {
            newest
                .then(|| fresh.get(id).map(|(s, _)| s))
                .flatten()
                .or_else(|| slots.get(id))
                .map(Slot::shown)
        };
        let scene = |id: &Option<String>| {
            id.as_deref()
                .and_then(|i| over.get(i).or_else(|| project.scene(i)))
        };
        {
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
        // A title's age starts when it first appears and ends when it goes.
        self.title_seen
            .retain(|h, _| plan.titles.iter().any(|(t, _)| t == h));
        let held: u64 = (self.title_cache.values())
            .map(|(i, _)| u64::from(i.width) * u64::from(i.height) * 4)
            .sum();
        if self.title_cache.len() > 96 || held > TITLES_KEPT_BYTES {
            self.title_cache.clear(); // animated titles leave one picture per frame behind
        }
        for (html, look) in &plan.titles {
            let (w, h) = (self.comp.width, self.comp.height);
            let raster = &self.raster;
            let animated = raster.animated(html);
            let key = if animated {
                let seen = *self.title_seen.entry(html.clone()).or_insert(pts);
                // One picture per 1/60 s of age: the same frame asked for twice (a re-render, a
                // preview beside the live picture) is drawn once.
                format!(
                    "{html}\u{0}{w}x{h}\u{0}{}",
                    pts.saturating_sub(seen) / 16_667
                )
            } else {
                self.title_seen.entry(html.clone()).or_insert(pts);
                format!("{html}\u{0}{w}x{h}")
            };
            let age = pts.saturating_sub(self.title_seen[html]);
            let (img, rect) = self.title_cache.entry(key).or_insert_with(|| {
                let RenderedTitle { frame, rect } = if animated {
                    raster.rasterize_at(html, w, h, age)
                } else {
                    raster.rasterize(html, w, h)
                };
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
        self.comp.begin_read(&self.out, pts)
    }
}

/// The sources whose picture is never trimmed to fill a rectangle: screens, windows, text,
/// slides' own layer, the cards the engine draws and video files (a portrait or square clip is
/// shown whole, centred, in a landscape program, as the Effects picture shows it). Cameras,
/// phones and images cover.
pub fn shown_whole(project: &Project) -> impl Iterator<Item = String> + '_ {
    use studio_core::scene::SourceKind as K;
    project
        .sources
        .iter()
        .filter(|s| {
            matches!(
                s.kind,
                K::Screen { .. }
                    | K::Media { .. }
                    | K::Window { .. }
                    | K::Text { .. }
                    | K::Generated { .. }
                    | K::PresentationOverlay
            )
        })
        .map(|s| s.id.clone())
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
