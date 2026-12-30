//! The live engine: one tick per program frame polls the sources, draws the program through the
//! compositor, feeds the delay buffer and the recorders. The driver (a timer thread in the app,
//! a loop in a test) calls [`Engine::tick`] with the show clock.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use studio_core::edit::EditList;
use studio_core::studio::Studio;
use studio_core::time::{Fps, Micros};

use crate::compositor::SceneFx;
use crate::delay::{DelayBuffer, DelayError};
use crate::frame::Frame;
use crate::program::{Plan, Program};
use crate::record::{IsoRecorder, Manifest, RecordError, SinkFactory};
use crate::sources::VideoSource;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error(transparent)]
    Record(#[from] RecordError),
    #[error(transparent)]
    Delay(#[from] DelayError),
    #[error("{0}")]
    Studio(String),
}

/// A recording whose files are open but whose clock has not started (see
/// [`Engine::prepare_recording`]).
pub struct PreparedRecording {
    iso: IsoRecorder,
}

/// A recording that stopped on its own because a file writer failed.
#[derive(Debug)]
pub struct FailedRecording {
    /// What the writer said.
    pub reason: String,
    /// The finished files' manifest (its problems name the reason), or why even that failed.
    pub manifest: Result<Manifest, String>,
}

/// Where a recording is, for the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingPhase {
    Idle,
    /// Opening files and encoders ("Starting...").
    Preparing,
    /// Everything is open; waiting for the origin.
    Ready,
    Recording,
}

/// Everything the slow part of starting needs, copied out of the engine so it can run on a thread.
struct PrepJob {
    dir: std::path::PathBuf,
    fps: studio_core::time::Fps,
    canvas: (u32, u32),
    program: (u32, u32),
    sources: Vec<(String, (u32, u32))>,
    audio: Option<crate::record::AudioFormat>,
    program_format: Option<crate::format::OutputFormat>,
}

impl PrepJob {
    fn run(self, factory: Box<dyn SinkFactory>) -> Result<IsoRecorder, crate::record::RecordError> {
        let mut iso = IsoRecorder::start(&self.dir, 0, self.fps, self.canvas, factory, true)?;
        iso.set_audio_format(self.audio);
        iso.set_program_format(self.program_format.clone());
        iso.open_program(self.program)?;
        for (id, size) in &self.sources {
            iso.open_source(id, *size)?;
        }
        Ok(iso)
    }
}

struct PendingPrep {
    handle: std::thread::JoinHandle<Result<IsoRecorder, crate::record::RecordError>>,
    done: Arc<std::sync::atomic::AtomicBool>,
}

pub struct TickOutput {
    /// `live` and the drawn scenes are at a lighter size than the canvas (see [`Engine::set_lite_view`]): nothing was recording
    /// or sending the program when the picture began.
    pub lite: bool,
    /// The program as it is right now (what the monitor screens and the local recording get).
    pub live: Frame,
    /// What the stream gets: the program `delay` ago. `None` until the delay has passed, or when
    /// no delay is set (then `live` is what goes out).
    pub delayed: Option<Frame>,
    /// What the stream gets when a bug (corner mark) is on for it: the stream's picture (`delayed`,
    /// or `live` when there is no delay) with the mark drawn in. `None` when no mark applies; the
    /// stream then gets `delayed` or `live` as they are (see [`TickOutput::for_stream`]).
    pub stream_bugged: Option<Frame>,
    /// The program as the operator's own view should show it: made of the newest picture of each
    /// camera, not of the pictures held to meet the sound ([`Engine::set_fresh_view`]). `None`
    /// when `live` already is that: nothing is held and it is drawn at the view's size.
    pub fresh: Option<Frame>,
    /// How old, at the tick, the newest camera picture is since it arrived at the host (µs);
    /// `None` with no camera pictures.
    pub view_age_us: Option<Micros>,
    /// The operator's preview picture (the scene a take would put on air), drawn in the render
    /// phase when [`Engine::set_aux_renders`] asked for it.
    pub preview: Option<Frame>,
    /// The monitor screens' picture, when they show a scene of their own and it was asked for.
    pub monitor: Option<Frame>,
    /// The scenes asked for with [`AuxRenders::scenes`] (by the key they were asked with).
    pub scene_frames: std::collections::HashMap<String, Frame>,
    /// Thumbnails made this tick for the operator's strip (see [`Engine::set_thumbnails`]); the
    /// newest of every one is [`Engine::thumbnail`].
    pub thumbnails: std::collections::HashMap<String, Frame>,
}

/// Extra pictures to draw in each tick's render phase (off the host's lock), instead of with
/// [`Engine::render_preview`] and [`Engine::render_scene_frame`] after it.
#[derive(Clone, Debug, Default)]
pub struct AuxRenders {
    pub preview: bool,
    pub monitor: bool,
    /// Scenes (by id or name) to draw on their own: the virtual camera's layout, slides-only sources.
    pub scenes: Vec<String>,
}

impl TickOutput {
    /// The picture the operator's own view starts from: the program made of the newest camera
    /// pictures when pictures are held for the recording, else the program itself.
    pub fn operator_view(&self) -> &Frame {
        self.fresh.as_ref().unwrap_or(&self.live)
    }

    /// The picture to send to the stream.
    pub fn for_stream(&self) -> &Frame {
        self.stream_bugged
            .as_ref()
            .or(self.delayed.as_ref())
            .unwrap_or(&self.live)
    }
}

/// A change to the compositor, held until it is back from a tick.
type ProgramChange = Box<dyn FnOnce(&mut Program) + Send>;

/// A tick between [`Engine::begin_tick`] and [`Engine::finish_tick`]: everything the render
/// needs, and the compositor. It owns all of it, so it can be rendered on another thread while
/// the engine is used for presses.
pub struct TickJob {
    now: Micros,
    program: Program,
    project: studio_core::project::Project,
    plan: Plan,
    fx: SceneFx,
    stinger_frame: Option<Frame>,
    uploads: Vec<(String, Frame)>,
    /// Scenes to draw besides the program: (key, scene id), plus the preview and monitor ones.
    aux: Vec<(AuxKind, String)>,
    /// Test hook: how long `render` pretends the GPU takes.
    delay: Option<std::time::Duration>,
    made_thumbs: Vec<String>,
    tiles: std::collections::HashMap<String, Vec<studio_core::layout::TileLayer>>,
    /// Draw (and read back) the program at this size instead of the canvas for this one picture (see [`Engine::set_lite_view`]).
    lite: Option<(u32, u32)>,
    /// A second draw of the program at the operator's view size from the newest pictures.
    fresh: Option<FreshPass>,
    /// The size the operator's preview is drawn at (`None`: the program's).
    preview_size: Option<(u32, u32)>,
    view_age_us: Option<Micros>,
}

/// The operator's view when the program itself cannot be it: the program is drawn again at the view's size, from the newest
/// pictures of the sources whose own are held for the recording.
struct FreshPass {
    size: (u32, u32),
    newest: Vec<(String, Frame)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AuxKind {
    Preview,
    Monitor,
    Scene(String),
}

/// A rendered tick, to hand to [`Engine::finish_tick`].
pub struct RenderedTick {
    program: Program,
    live: Frame,
    now: Micros,
    aux: Vec<(AuxKind, Frame)>,
    made_thumbs: Vec<String>,
    render_time: std::time::Duration,
    /// `live` and the drawn scenes are at this lighter size, not the canvas's.
    lite: Option<(u32, u32)>,
    fresh: Option<Frame>,
    view_age_us: Option<Micros>,
}

impl TickJob {
    /// The GPU work: upload the new source pictures and draw the program. Takes as long as the
    /// machine takes; holds no lock.
    pub fn render(mut self) -> RenderedTick {
        let started = std::time::Instant::now();
        if let Some(d) = self.delay {
            std::thread::sleep(d);
        }
        use crate::perf::STAGES;
        let p = &mut self.program;
        p.set_lite(self.lite);
        let mut fresh = self.fresh.take();
        STAGES.upload.time(|| {
            for (id, f) in &self.uploads {
                p.set_source_frame(id, f);
            }
            p.set_newest(fresh.as_ref().map_or(&[], |v| &v.newest));
        });
        p.set_scene_tiles(std::mem::take(&mut self.tiles));
        // Every picture of this turn is asked for first and waited for once: the GPU works on the next while nobody waits.
        let drawing = std::time::Instant::now();
        let stinger = self.stinger_frame.as_ref();
        let live = p.begin_render(&self.project, &self.plan, &self.fx, stinger, self.now);
        let mut aux = Vec::new();
        for (kind, scene) in &self.aux {
            let size = match kind {
                AuxKind::Preview => self.preview_size.or(self.lite),
                _ => self.lite,
            };
            p.set_lite(size);
            let read = p.begin_scene(&self.project, scene, &self.fx).0;
            aux.push((kind.clone(), read));
        }
        let fresh = fresh.take().map(|v| {
            p.set_lite(Some(v.size));
            p.begin_newest(&self.project, &self.plan, &self.fx, stinger, self.now)
        });
        p.set_lite(self.lite);
        STAGES.draw.add(drawing.elapsed());
        STAGES.gpu.time(|| p.compositor().wait());
        let (live, aux, fresh) = STAGES.read_back.time(|| {
            let c = p.compositor();
            (
                c.end_read(live),
                aux.into_iter().map(|(k, r)| (k, c.end_read(r))).collect(),
                fresh.map(|r| c.end_read(r)),
            )
        });
        RenderedTick {
            fresh,
            view_age_us: self.view_age_us,
            program: self.program,
            live,
            now: self.now,
            aux,
            made_thumbs: std::mem::take(&mut self.made_thumbs),
            render_time: started.elapsed(),
            lite: self.lite,
        }
    }
}

/// What [`Engine::set_output`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputChange {
    /// The program is made at the new size and rate from the next picture.
    Applied,
    /// It cannot change now; the words say why ("a recording is running"). Ask again when that ends.
    Busy(&'static str),
}

pub struct Engine {
    pub studio: Studio,
    /// The canvas and rate the engine started with: what "Automatic" means for the output.
    base_output: ((u32, u32), Fps),
    /// The graphics device the program was made on, so a program lost to a failed draw can be made again.
    gpu: Option<std::sync::Arc<crate::gpu::Gpu>>,
    /// The compositor. `None` while a [`TickJob`] has it out for rendering (see
    /// [`Engine::begin_tick`]); use [`Engine::program_mut`].
    program: Option<Program>,
    program_size: (u32, u32),
    /// Changes to the compositor asked for while it was out rendering, applied when it is back.
    queued: Vec<ProgramChange>,
    /// The program's burned-in captions as the engine knows them (the compositor's own copy
    /// follows, once it is back).
    captions: Option<crate::caption::CaptionLayer>,
    sources: BTreeMap<String, Box<dyn VideoSource>>,
    pushers: BTreeMap<String, crate::sources::PushHandle>,
    iso: Option<IsoRecorder>,
    /// A recording a failing writer stopped, until the host takes it (see
    /// [`Engine::take_failed_recording`]).
    failed: Option<FailedRecording>,
    pending: Option<PendingPrep>,
    delay: Option<DelayBuffer>,
    fps: Fps,
    fx: SceneFx,
    chroma: crate::chroma::ChromaControls,
    external: Option<crate::keyer::ExternalKeyer>,
    last: BTreeMap<String, Frame>,
    stream_captions: Option<crate::caption::CaptionLayer>,
    grades: BTreeMap<String, studio_color::Grade>,
    stinger: Option<crate::stinger::Stinger>,
    monitor_scene: Option<String>,
    aux: AuxRenders,
    render_delay: Option<std::time::Duration>,
    bug: crate::bug::BugPainter,
    overlays: crate::overlay::OverlayPainter,
    thumbs: crate::thumbs::Thumbnails,
    guides: crate::guides::Guides,
    /// Outputs that are a different shape from the program, with where each window is looking.
    formats: Vec<(studio_core::bug::OutputKind, crate::format::OutputFormat)>,
    follows: Vec<crate::format::Follow>,
    centers: Vec<(f32, f32)>,
    /// A preview-only size the host allows (see [`Engine::set_lite_view`]).
    lite_view: Option<(u32, u32)>,
    /// The last render took longer than the tick allows: skip optional work this time.
    behind: bool,
    /// The show time of the last tick begun.
    last_tick: Micros,
    /// The size of the operator's own view, drawn from the newest pictures (see [`Engine::set_fresh_view`]).
    fresh_view: Option<(u32, u32)>,
    /// The size of the operator's preview (see [`Engine::set_preview_size`]).
    preview_size: Option<(u32, u32)>,
}

impl Engine {
    pub fn new(studio: Studio, program: Program) -> Engine {
        let fps = studio.project().fps;
        Engine {
            base_output: (
                (
                    studio.project().canvas.width,
                    studio.project().canvas.height,
                ),
                fps,
            ),
            gpu: None,
            studio,
            program_size: program.size(),
            program: Some(program),
            queued: Vec::new(),
            captions: None,
            sources: BTreeMap::new(),
            pushers: BTreeMap::new(),
            iso: None,
            failed: None,
            pending: None,
            delay: None,
            fps,
            fx: SceneFx::default(),
            chroma: Default::default(),
            external: None,
            last: BTreeMap::new(),
            stream_captions: None,
            bug: crate::bug::BugPainter::new(),
            overlays: crate::overlay::OverlayPainter::new(),
            thumbs: Default::default(),
            guides: Default::default(),
            formats: Vec::new(),
            follows: Vec::new(),
            centers: Vec::new(),
            lite_view: None,
            behind: false,
            last_tick: 0,
            fresh_view: None,
            preview_size: None,
            grades: BTreeMap::new(),
            stinger: None,
            monitor_scene: None,
            aux: AuxRenders::default(),
            render_delay: None,
        }
    }

    /// The compositor, for setup (title renderers, layouts) while no tick is rendering. Panics if
    /// a tick has it out: between [`Engine::begin_tick`] and [`Engine::finish_tick`] use the
    /// engine's own setters, which queue.
    pub fn program_mut(&mut self) -> &mut Program {
        self.program
            .as_mut()
            .expect("the compositor is out rendering a tick")
    }

    /// Change the compositor now, or when it is back from a tick that has it.
    fn with_program(&mut self, f: impl FnOnce(&mut Program) + Send + 'static) {
        match &mut self.program {
            Some(p) => f(p),
            None => self.queued.push(Box::new(f)),
        }
    }

    fn apply_queued(&mut self) {
        if let Some(p) = &mut self.program {
            for f in std::mem::take(&mut self.queued) {
                f(p);
            }
        }
    }

    /// An engine whose program renders at the project's canvas size (1080p by default): what
    /// recordings and outputs get. Scale `TickOutput::live` down with [`Frame::scaled`] for a
    /// small on-screen preview.
    pub fn at_canvas_size(studio: Studio, gpu: std::sync::Arc<crate::gpu::Gpu>) -> Engine {
        let (w, h) = {
            let c = &studio.project().canvas;
            (c.width, c.height)
        };
        let mut e = Engine::new(studio, Program::new(gpu.clone(), w, h));
        e.gpu = Some(gpu);
        e
    }

    /// What "Automatic" means for the output (the size and rate the person's project has, not a chosen override).
    pub fn set_base_output(&mut self, size: (u32, u32), fps: Fps) {
        self.base_output = (size, fps);
    }

    /// A draw that failed (a panic in the graphics code) takes the program with it and every turn after says "still rendering".
    /// Make the program again at the current size, from the same device. Pictures of the sources come back with their next frame.
    /// False when it was not lost, or there is no device to make it from.
    pub fn recover_program(&mut self) -> bool {
        if self.program.is_some() {
            return false;
        }
        let Some(gpu) = self.gpu.clone() else {
            return false;
        };
        self.program = Some(Program::new(gpu, self.program_size.0, self.program_size.1));
        self.queued.clear();
        true
    }

    pub fn add_source(&mut self, id: &str, source: Box<dyn VideoSource>) {
        self.sources.insert(id.into(), source);
    }

    /// Whether a source with this id is in the engine (added, or a push source).
    pub fn has_source(&self, id: &str) -> bool {
        self.sources.contains_key(id)
    }

    /// Add a source that is fed from outside; the handle can be cloned and used from any thread.
    /// The engine also keeps one, so [`Engine::set_source_frame`] reaches it by id.
    pub fn add_push_source(&mut self, id: &str, name: &str) -> crate::sources::PushHandle {
        let (src, handle) = crate::sources::PushSource::new(name);
        self.sources.insert(id.into(), Box::new(src));
        self.pushers.insert(id.into(), handle.clone());
        handle
    }

    /// How long since a pushed source last got a picture (`None` if it never has, or `id` is not
    /// a push source).
    pub fn push_age_us(&self, id: &str, now: Micros) -> Option<Micros> {
        self.pushers.get(id)?.age_us(now)
    }

    /// Give a pushed source its newest picture. False when `id` is not a push source.
    pub fn set_source_frame(&mut self, id: &str, f: Frame) -> bool {
        match self.pushers.get(id) {
            Some(h) => {
                h.set_frame(f);
                true
            }
            None => false,
        }
    }

    /// As [`Engine::set_source_frame`], for a picture captured at `captured` (show clock), earlier
    /// than it arrived (`f.pts`): see [`Engine::set_picture_latency`].
    pub fn set_source_frame_captured(&mut self, id: &str, f: Frame, captured: Micros) -> bool {
        match self.pushers.get(id) {
            Some(h) => {
                h.set_frame_captured(f, captured);
                true
            }
            None => false,
        }
    }

    /// Show every pushed picture that has a capture time `us` after it was captured instead of on
    /// arrival (pictures arrive sooner than the sound that went with them; the program picture
    /// waits for it). Within half a picture period either way, so a picture is shown at the tick
    /// nearest its time. 0 (the default) shows each picture on arrival.
    pub fn set_picture_latency(&mut self, us: Micros) {
        let half = 500_000 * u64::from(self.fps.den) / u64::from(self.fps.num.max(1));
        for h in self.pushers.values() {
            if h.hold_us() != us {
                h.set_hold(us, half);
            }
        }
    }

    /// The operator's own view of the program. While pictures are held to meet the sound
    /// ([`Engine::set_picture_latency`]), the recording and every output need the held pictures,
    /// but a person watching themselves needs the newest: with a size here, each tick draws the
    /// program a second time at that size from the newest picture of every camera
    /// ([`TickOutput::fresh`]). The same second draw makes the view when nothing is held but the
    /// program is made larger than it (a 4K recording): a GPU draw, where scaling the finished
    /// picture on the processor took most of a tick. `None` (the default) draws nothing extra.
    pub fn set_fresh_view(&mut self, size: Option<(u32, u32)>) {
        self.fresh_view = size;
    }

    /// Draw the operator's preview ([`AuxRenders::preview`]) at this size instead of the program's:
    /// it is only looked at. `None` (the default) is the program's size.
    pub fn set_preview_size(&mut self, size: Option<(u32, u32)>) {
        self.preview_size = size;
    }

    /// How old each picture waiting for its time is at `now`, per pushed source (for the diary).
    pub fn held_picture_ages_us(&self, now: Micros) -> Vec<(String, Vec<Micros>)> {
        let mut v: Vec<(String, Vec<Micros>)> = self
            .pushers
            .iter()
            .map(|(id, h)| (id.clone(), h.held_ages_us(now)))
            .collect();
        v.sort();
        v
    }

    /// The picture latency in force (see [`Engine::set_picture_latency`]).
    pub fn picture_latency(&self) -> Micros {
        self.pushers
            .values()
            .map(|h| h.hold_us())
            .max()
            .unwrap_or(0)
    }

    pub fn remove_source(&mut self, id: &str) {
        self.pushers.remove(id);
        self.sources.remove(id);
        let id = id.to_string();
        self.with_program(move |p| p.forget_source(&id));
    }

    /// Captions for the delayed stream output only: they are burned after the delay, so the layer
    /// should carry `shift_us` equal to the delay and the words meet the speech in the picture.
    pub fn set_stream_captions(&mut self, layer: Option<crate::caption::CaptionLayer>) {
        self.stream_captions = layer;
    }

    pub fn push_stream_caption(&mut self, cue: crate::caption::CaptionCue) {
        if let Some(l) = &mut self.stream_captions {
            l.push(cue);
        }
    }

    /// Burn captions into the program (cues on the show clock, shifted by the layer's delay).
    pub fn set_captions(&mut self, layer: Option<crate::caption::CaptionLayer>) {
        self.captions = layer.clone();
        self.with_program(move |p| p.set_captions(layer));
    }

    pub fn push_caption(&mut self, cue: crate::caption::CaptionCue) {
        if let Some(l) = &mut self.captions {
            l.push(cue.clone());
        }
        self.with_program(move |p| {
            if let Some(l) = p.captions_mut() {
                l.push(cue);
            }
        });
    }

    /// A slot's person started or stopped speaking (from the voice-activity levels): drives the
    /// tile highlight and is logged in the edit list for the re-render.
    pub fn set_speaking(&mut self, now: Micros, slot: &str, on: bool) {
        self.studio.set_speaking(now, slot, on);
    }

    /// Key a source wherever it appears as a layout tile.
    pub fn set_layout_key(&mut self, source: &str, key: Option<crate::compositor::ChromaKey>) {
        let source = source.to_string();
        self.with_program(move |p| p.set_layout_key(&source, key));
    }

    /// Set (or clear) the colour grade of a source. It is applied before keying and compositing
    /// and stored with the recording, so a re-render can use the same grade.
    pub fn set_source_grade(&mut self, id: &str, grade: Option<studio_color::Grade>) {
        {
            let (id, g) = (id.to_string(), grade.clone());
            self.with_program(move |p| p.set_source_grade(&id, g.as_ref()));
        }
        match grade {
            Some(g) if !g.is_identity() => {
                self.grades.insert(id.to_string(), g);
            }
            _ => {
                self.grades.remove(id);
            }
        }
    }

    /// The animation played over stinger transitions.
    pub fn set_stinger(&mut self, s: Option<crate::stinger::Stinger>) {
        self.stinger = s;
    }

    /// The scene the monitor screens show, independent of the program (slides to the room while
    /// the stream shows cameras). `None` mirrors the program.
    pub fn set_monitor_scene(&mut self, scene: Option<&str>) {
        self.monitor_scene = scene.map(String::from);
    }

    /// For tests: make every tick's render phase take at least this long, as a slow GPU would
    /// (the sleep is in [`TickJob::render`], where no lock is held).
    pub fn set_render_delay_for_tests(&mut self, d: Option<std::time::Duration>) {
        self.render_delay = d;
    }

    /// Give an output its own shape (a vertical stream, a square virtual camera) cut out of the
    /// program, or `None` to send it the program as it is. The recording keeps the program's
    /// own shape. See [`crate::format`].
    pub fn set_output_format(
        &mut self,
        output: studio_core::bug::OutputKind,
        format: Option<crate::format::OutputFormat>,
    ) {
        self.formats.retain(|(k, _)| *k != output);
        if let Some(f) = format {
            self.formats.push((output, f));
        }
        self.follows = vec![Default::default(); self.formats.len()];
        self.centers = vec![(0.5, 0.5); self.formats.len()];
    }

    /// The shape an output has, if it has its own.
    pub fn output_format(
        &self,
        output: studio_core::bug::OutputKind,
    ) -> Option<&crate::format::OutputFormat> {
        self.formats
            .iter()
            .find(|(k, _)| *k == output)
            .map(|(_, f)| f)
    }

    /// Where each format's window looks this tick: the middle, the rectangle, or the layer being
    /// followed in the scene on air, eased.
    fn aim_windows(&mut self) {
        let on_air = self.studio.program().cloned();
        for (i, (_, f)) in self.formats.iter().enumerate() {
            let target =
                crate::format::target_center(self.studio.project(), on_air.as_deref(), &f.crop);
            self.centers[i] = self.follows[i].step(target, f.follow_speed);
        }
    }

    /// Guides on the operator's preview only (safe areas, thirds, centre, shape markers).
    pub fn set_guides(&mut self, guides: crate::guides::Guides) {
        self.guides = guides;
    }

    /// The preview guides now on.
    pub fn guides(&self) -> &crate::guides::Guides {
        &self.guides
    }

    /// Ask for live thumbnails of sources and scenes (for the operator's strip), or stop them.
    /// They are made from the newest source pictures at the requested rate, skipped while the
    /// show is behind, and never touch the GPU.
    pub fn set_thumbnails(&mut self, req: Option<crate::thumbs::ThumbRequest>) {
        self.thumbs.set_request(req);
    }

    /// The newest thumbnail of a source or scene.
    pub fn thumbnail(&self, id: &str) -> Option<&Frame> {
        self.thumbs.get(id)
    }

    /// Which extra pictures each tick draws in its render phase (see [`AuxRenders`]).
    pub fn set_aux_renders(&mut self, aux: AuxRenders) {
        self.aux = aux;
    }

    /// One scene drawn outside a tick, with its layout's tiles as they were last on the clock.
    fn draw_scene(&mut self, id: &str) -> Option<Frame> {
        let fx = self.effective_fx();
        let mut tiles = std::collections::HashMap::new();
        if self.studio.project().scene_layouts.contains_key(id) {
            let now = self.last_tick;
            tiles.insert(id.to_string(), self.studio.scene_tiles(id, now));
        }
        let program = self.program.as_mut()?;
        program.set_scene_tiles(tiles);
        Some(program.render_scene(self.studio.project(), id, &fx).0)
    }

    /// The preview (what the next take will put on air) as a picture.
    pub fn render_preview(&mut self) -> Option<Frame> {
        let id = self.studio.preview()?.clone();
        self.draw_scene(&id)
    }

    /// One scene drawn on its own, found by id or by name (the virtual camera's layout and
    /// slides-only sources). `None` when no scene has that id or name.
    pub fn render_scene_frame(&mut self, key: &str) -> Option<Frame> {
        let project = self.studio.project();
        let id = project
            .scenes
            .iter()
            .find(|s| s.id == key)
            .or_else(|| project.scenes.iter().find(|s| s.name == key))?
            .id
            .clone();
        self.draw_scene(&id)
    }

    /// Show this tick on the open outputs: program, preview and the monitor screens.
    pub fn present(&mut self, outputs: &mut crate::outputs::OutputSet, out: &TickOutput) {
        use crate::outputs::OutputRole;
        outputs.present(OutputRole::Program, &out.live);
        if outputs.count(OutputRole::Preview) > 0 {
            // Drawn in the tick's render phase when asked for (no GPU work here); otherwise now.
            match &out.preview {
                Some(p) => outputs.present(OutputRole::Preview, p),
                None => {
                    if let Some(p) = self.render_preview() {
                        outputs.present(OutputRole::Preview, &p);
                    }
                }
            }
        }
        if outputs.count(OutputRole::Monitor) > 0 {
            match (&out.monitor, self.monitor_scene.clone()) {
                (Some(f), _) => outputs.present(OutputRole::Monitor, f),
                (None, Some(id)) => {
                    if let Some(f) = self.draw_scene(&id) {
                        outputs.present(OutputRole::Monitor, &f);
                    }
                }
                (None, None) => outputs.present(OutputRole::Monitor, &out.live),
            }
        }
    }

    /// The effects in force: the ones set directly plus what the chroma controls ask for.
    fn effective_fx(&self) -> SceneFx {
        let mut fx = self.fx.clone();
        fx.by_scene.extend(self.chroma.fx().by_scene);
        fx
    }

    /// A chroma key press from the Studio page (`chroma_on`, `chroma_set`, `chroma_preset`,
    /// `chroma_pick`, `chroma_keyer`, `chroma_external`).
    pub fn chroma_press(&mut self, name: &str, args: &serde_json::Value) -> Result<(), String> {
        let picker = EnginePicker {
            project: self.studio.project(),
            last: &self.last,
        };
        self.chroma.press(name, args, &picker)?;
        if self.chroma.external_dirty {
            self.chroma.external_dirty = false;
            self.external = None;
            if let Some(p) = self.chroma.external_program.clone() {
                match crate::keyer::ExternalKeyer::spawn(&p, &[]) {
                    Ok(k) => self.external = Some(k),
                    Err(e) => {
                        self.chroma.external_program = None;
                        return Err(e.to_string());
                    }
                }
            }
        }
        Ok(())
    }

    /// The `chroma` state of one layer, for the page.
    pub fn chroma_state(&self, scene: &str, index: usize) -> serde_json::Value {
        self.chroma.state_json(scene, index)
    }

    pub fn keyers_state(&self) -> serde_json::Value {
        self.chroma.keyers_json()
    }

    pub fn set_fx(&mut self, fx: SceneFx) {
        self.fx = fx;
    }

    /// Change the size and rate of the program while the show runs (`None` for either goes back to what the engine started with).
    /// Scenes, sources, cues, grades and sound are untouched. Files already open (a recording, a prepared recording) and a stream
    /// delay hold pictures of the old size, so the change waits for them: [`OutputChange::Busy`].
    pub fn set_output(&mut self, size: Option<(u32, u32)>, fps: Option<Fps>) -> OutputChange {
        if self.iso.is_some() || self.pending.is_some() {
            return OutputChange::Busy("a recording is running");
        }
        if self.delay.is_some() {
            return OutputChange::Busy("the stream delay is on");
        }
        let size = size.unwrap_or(self.base_output.0);
        let fps = fps.unwrap_or(self.base_output.1);
        let Some(p) = self.program.as_mut() else {
            return OutputChange::Busy("a picture is being drawn");
        };
        p.resize(size.0, size.1);
        self.program_size = size;
        self.fps = fps;
        self.studio.set_output(size, fps);
        OutputChange::Applied
    }

    /// Let the program be drawn at `size` (the pixels the screen shows) instead of the canvas while nothing needs the canvas-sized
    /// picture. `None` (the default) always draws at the canvas. The host says `None` whenever a stream, a virtual camera, NDI or a
    /// scene watcher is on; the engine itself never draws light while a recording is running or starting, or a stream delay is on
    /// ([`Engine::lite_now`]), so a recording, a stream and every output are always made at the chosen size and rate. Asked for
    /// every tick; the canvas-sized targets are kept, so going back is a swap.
    pub fn set_lite_view(&mut self, size: Option<(u32, u32)>) {
        self.lite_view = size;
    }

    /// The size the next picture is drawn at when the host allows a lighter one, or `None` for the canvas.
    pub fn lite_now(&self) -> Option<(u32, u32)> {
        if self.iso.is_some() || self.pending.is_some() || self.delay.is_some() {
            return None;
        }
        self.lite_view.filter(|(w, h)| {
            (*w, *h) != self.program_size && *w <= self.program_size.0 && *h <= self.program_size.1
        })
    }

    /// The size and rate the program is made at now.
    pub fn output(&self) -> ((u32, u32), Fps) {
        (self.program_size, self.fps)
    }

    pub fn set_delay(&mut self, delay: Option<DelayBuffer>) {
        self.delay = delay;
    }

    /// Hold the program back by `delay_us` within `budget_bytes`, with the best codec this
    /// machine has (a hardware H.264 encoder, else software H.264 if `allow_software`, else the
    /// lossless codec). Returns what was chosen.
    pub fn enable_delay(
        &mut self,
        delay_us: Micros,
        budget_bytes: usize,
        allow_software: bool,
    ) -> crate::gstmedia::DelayCodecChoice {
        let (w, h) = {
            let c = &self.studio.project().canvas;
            (c.width, c.height)
        };
        let fps = self.studio.project().fps.nominal();
        let (choice, codec) = crate::gstmedia::delay_codec(allow_software, w, h, fps);
        // One second of pictures per segment: a hardware encoder's start-up cost is paid once a
        // second, and the buffer still drops whole seconds when it must shorten.
        self.delay = Some(DelayBuffer::new(
            delay_us,
            budget_bytes,
            fps.max(1) as usize,
            codec,
        ));
        choice
    }

    pub fn delay(&self) -> Option<&DelayBuffer> {
        self.delay.as_ref()
    }

    pub fn recording(&self) -> bool {
        self.iso.is_some()
    }

    /// Start recording: every source to its own file and the program to another, in `dir`.
    pub fn start_recording(
        &mut self,
        now: Micros,
        dir: &Path,
        factory: Box<dyn SinkFactory>,
    ) -> Result<(), EngineError> {
        self.start_recording_with_audio(now, dir, factory, None)
    }

    /// As [`Engine::start_recording`], declaring the audio the files will carry (so writers that
    /// need an audio stream up front, such as Media Foundation's, make one). Get the sinks to
    /// write into from [`Engine::audio_sinks`].
    pub fn start_recording_with_audio(
        &mut self,
        now: Micros,
        dir: &Path,
        factory: Box<dyn SinkFactory>,
        audio: Option<crate::record::AudioFormat>,
    ) -> Result<(), EngineError> {
        let prepared = self.prepare_recording(dir, factory, audio)?;
        self.begin_recording(prepared, now)
    }

    /// Step one of a recording: do all the slow setup (the folder, the program file at the size
    /// the engine renders, each source's file at its picture's size) without starting the clock.
    /// Then take the origin from the show clock once, and call [`Engine::begin_recording`] with it;
    /// the same origin goes to the audio side, so pictures and sound share one zero.
    pub fn prepare_recording(
        &mut self,
        dir: &Path,
        factory: Box<dyn SinkFactory>,
        audio: Option<crate::record::AudioFormat>,
    ) -> Result<PreparedRecording, EngineError> {
        let job = self.prep_job(dir, audio);
        Ok(PreparedRecording {
            iso: job.run(factory)?,
        })
    }

    fn prep_job(&self, dir: &Path, audio: Option<crate::record::AudioFormat>) -> PrepJob {
        let c = &self.studio.project().canvas;
        PrepJob {
            dir: dir.to_path_buf(),
            fps: self.fps,
            canvas: (c.width, c.height),
            program: self
                .output_format(studio_core::bug::OutputKind::Recording)
                .map_or(self.program_size, |f| (f.width, f.height)),
            program_format: self
                .output_format(studio_core::bug::OutputKind::Recording)
                .cloned(),
            // A light recording is the program file only.
            sources: if crate::record::light_recording() {
                Vec::new()
            } else {
                self.last
                    .iter()
                    .map(|(id, f)| (id.clone(), (f.width, f.height)))
                    .collect()
            },
            audio,
        }
    }

    /// Start the slow setup on a thread and return at once, so the show keeps ticking and the
    /// interface can say "Starting..." ([`Engine::recording_phase`]). When
    /// [`Engine::prepare_ready`] is true, take the origin and call
    /// [`Engine::commit_recording`].
    pub fn begin_prepare(
        &mut self,
        dir: &Path,
        factory: Box<dyn SinkFactory>,
        audio: Option<crate::record::AudioFormat>,
    ) -> Result<(), EngineError> {
        if self.iso.is_some() || self.pending.is_some() {
            return Err(EngineError::Studio("already recording or starting".into()));
        }
        let job = self.prep_job(dir, audio);
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let d2 = done.clone();
        let handle = std::thread::Builder::new()
            .name("studio-record-prepare".into())
            .spawn(move || {
                crate::qos::background();
                let r = job.run(factory);
                d2.store(true, std::sync::atomic::Ordering::SeqCst);
                r
            })
            .map_err(|e| EngineError::Studio(e.to_string()))?;
        self.pending = Some(PendingPrep { handle, done });
        Ok(())
    }

    /// True once the files from [`Engine::begin_prepare`] are open (or setup failed).
    pub fn prepare_ready(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| p.done.load(std::sync::atomic::Ordering::SeqCst))
    }

    /// Where a recording is: not started, setting up, ready for its origin, or running.
    pub fn recording_phase(&self) -> RecordingPhase {
        if self.iso.is_some() {
            RecordingPhase::Recording
        } else if self.pending.is_some() {
            if self.prepare_ready() {
                RecordingPhase::Ready
            } else {
                RecordingPhase::Preparing
            }
        } else {
            RecordingPhase::Idle
        }
    }

    /// Start the clock at `origin` for the setup begun with [`Engine::begin_prepare`] (waiting
    /// for it if it is still running).
    pub fn commit_recording(&mut self, origin: Micros) -> Result<(), EngineError> {
        let p = self
            .pending
            .take()
            .ok_or_else(|| EngineError::Studio("no recording is being set up".into()))?;
        let iso = p
            .handle
            .join()
            .map_err(|_| EngineError::Studio("the setup thread stopped".into()))??;
        self.begin_recording(PreparedRecording { iso }, origin)
    }

    /// Give up on a setup in progress; its files are left as they are.
    pub fn cancel_prepare(&mut self) {
        if let Some(p) = self.pending.take() {
            let _ = p.handle.join();
        }
    }

    /// Step two: start the clock at `origin` (show-clock microseconds). Nothing before it is
    /// recorded, and no picture is made up for time before it.
    pub fn begin_recording(
        &mut self,
        prepared: PreparedRecording,
        origin: Micros,
    ) -> Result<(), EngineError> {
        self.studio
            .start_recording(origin)
            .map_err(|e| EngineError::Studio(e.to_string()))?;
        let mut iso = prepared.iso;
        iso.begin(origin);
        // Every file starts with the picture its source is showing at this moment.
        for (id, f) in &self.last {
            iso.source_frame_fit(id, f, self.iso_fit(id))?;
        }
        self.iso = Some(iso);
        Ok(())
    }

    /// The size a source's own recording must fit inside: the canvas for a video file played in a
    /// scene (its picture may be of any size, and is fitted on the recorder's own thread), none
    /// for a camera or any other source (those are recorded as they are).
    fn iso_fit(&self, id: &str) -> Option<(u32, u32)> {
        let p = self.studio.project();
        p.sources
            .iter()
            .any(|s| s.id == id && matches!(s.kind, studio_core::scene::SourceKind::Media { .. }))
            .then_some((p.canvas.width, p.canvas.height))
    }

    /// The show-clock time the recording in progress started at.
    pub fn recording_origin(&self) -> Option<Micros> {
        self.iso.as_ref().map(IsoRecorder::started_at)
    }

    /// Stop recording and write the edit list and manifest.
    pub fn stop_recording(&mut self, now: Micros) -> Result<Manifest, EngineError> {
        let (edit, len) = self
            .studio
            .stop_recording(now)
            .map_err(|e| EngineError::Studio(e.to_string()))?;
        let iso = self
            .iso
            .take()
            .ok_or_else(|| EngineError::Studio("not recording".into()))?;
        let captions = self.captions.clone();
        Ok(iso.finish(&edit, len, captions.as_ref(), &self.grades)?)
    }

    /// A file writer failed while recording: stop at once (a writer that has failed does not
    /// recover: the app's gives up for good, and carrying on would only drop pictures and sound
    /// without saying so), finish the files that can be finished, and keep the reason for the
    /// host ([`Engine::take_failed_recording`]). The tick itself goes on, so the show does too.
    fn fail_recording(&mut self, now: Micros, e: &RecordError) {
        let reason = e.to_string();
        let Some(mut iso) = self.iso.take() else {
            return;
        };
        iso.note_problem(format!("recording stopped: {reason}"));
        let manifest = match self.studio.stop_recording(now) {
            Ok((edit, len)) => iso
                .finish(&edit, len, self.captions.as_ref(), &self.grades)
                .map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        self.failed = Some(FailedRecording { reason, manifest });
    }

    /// The recording a failing writer stopped, once (see [`FailedRecording`]).
    pub fn take_failed_recording(&mut self) -> Option<FailedRecording> {
        self.failed.take()
    }

    /// Audio sinks for the recording in progress: the program mix (before the delay, matching
    /// the live program picture) and one per source (that source's own sound, such as a camera's
    /// microphone). The audio runtime writes blocks into them; they land in the same MP4 as the
    /// matching pictures. `None` when not recording.
    pub fn audio_sinks(&mut self) -> Option<crate::record::RecordingAudio> {
        let ids: Vec<String> = self.sources.keys().cloned().collect();
        self.iso.as_mut().map(|iso| iso.audio_sinks(&ids))
    }

    pub fn edit_list(&self) -> Option<&EditList> {
        self.studio.edit_list()
    }

    /// One program frame at `now` on the show clock.
    pub fn tick(&mut self, now: Micros) -> Result<TickOutput, EngineError> {
        let job = self.begin_tick(now)?;
        let rendered = job.render();
        self.finish_tick(rendered)
    }

    /// First third of a tick, under the host's lock: step the show, poll the sources, make the
    /// plan, and take the compositor out of the engine inside the returned [`TickJob`]. The slow
    /// part, [`TickJob::render`], then runs on its own with no lock held, so a control press
    /// (which needs the engine) never waits for a frame; [`Engine::finish_tick`] takes the
    /// compositor back and finishes the tick. Changes asked for in between that touch the
    /// compositor (captions, grades, keys) are queued and applied by `finish_tick`.
    ///
    /// Sources are polled here, so a source whose `poll` can block should be wrapped in
    /// [`crate::sources::ThreadedSource`]. Errors if the previous tick has not been finished.
    pub fn begin_tick(&mut self, now: Micros) -> Result<TickJob, EngineError> {
        if self.program.is_none() {
            return Err(EngineError::Studio(
                "the previous tick is still rendering".into(),
            ));
        }
        self.apply_queued();
        self.last_tick = now;
        self.studio
            .tick(now)
            .map_err(|e| EngineError::Studio(e.to_string()))?;
        let external_sources: Vec<String> = self
            .chroma
            .external_layers()
            .iter()
            .filter_map(|(sc, i)| {
                self.studio
                    .project()
                    .scene(sc)
                    .and_then(|s| s.layers.get(*i))
                    .map(|l| l.source.clone())
            })
            .collect();
        let mut uploads = Vec::new();
        let mut write_failed: Option<RecordError> = None;
        let iso_fits: BTreeMap<String, (u32, u32)> = if self.iso.is_some() {
            self.sources
                .keys()
                .filter_map(|id| self.iso_fit(id).map(|c| (id.clone(), c)))
                .collect()
        } else {
            BTreeMap::new()
        };
        for (id, src) in self.sources.iter_mut() {
            if let Some(mut f) = src.poll(now) {
                if external_sources.contains(id) {
                    if let Some(k) = &mut self.external {
                        use crate::keyer::Keyer;
                        if let Ok(keyed) = k.key(&f) {
                            f = keyed;
                        }
                    }
                }
                if let Some(iso) = &mut self.iso {
                    if let Err(e) = iso.source_frame_fit(id, &f, iso_fits.get(id).copied()) {
                        write_failed = Some(e);
                    }
                }
                // (the pictures are shared, not copied: three holders of one picture)
                uploads.push((id.clone(), f.clone()));
                self.last.insert(id.clone(), f);
            }
        }
        if let Some(e) = write_failed {
            self.fail_recording(now, &e);
        }
        self.aim_windows();
        let studio = &self.studio;
        let made_thumbs = self.thumbs.update(
            now,
            &self.last,
            studio.project(),
            &|id| studio.scene_tiles(id, now),
            self.behind,
        );
        let plan = Plan::from_studio(&mut self.studio, now);
        if let Some(iso) = &mut self.iso {
            iso.title_frame(now, &plan.titles);
        }
        let fx = self.effective_fx();
        let stinger_frame = plan
            .transition
            .as_ref()
            .and_then(|t| t.stinger)
            .and_then(|st| self.stinger.as_ref()?.frame_at(st.position_us))
            .cloned();
        let mut aux = Vec::new();
        if self.aux.preview {
            if let Some(id) = self.studio.preview() {
                aux.push((AuxKind::Preview, id.clone()));
            }
        }
        if self.aux.monitor {
            if let Some(id) = &self.monitor_scene {
                aux.push((AuxKind::Monitor, id.clone()));
            }
        }
        for key in &self.aux.scenes {
            let project = self.studio.project();
            let found = project
                .scenes
                .iter()
                .find(|s| &s.id == key)
                .or_else(|| project.scenes.iter().find(|s| &s.name == key));
            if let Some(sc) = found {
                aux.push((AuxKind::Scene(key.clone()), sc.id.clone()));
            }
        }
        // The operator's view: the newest pictures, when the program's are held back.
        let fresh;
        let mut view_age_us: Option<Micros> = None;
        {
            let holding = self.pushers.values().any(|h| h.holding());
            let mut newest = Vec::new();
            for (id, h) in &self.pushers {
                if let Some(age) = h.age_us(now) {
                    view_age_us = Some(view_age_us.map_or(age, |a| a.min(age)));
                }
                if holding && h.holding() {
                    if let Some(f) = h.newest() {
                        newest.push((id.clone(), f));
                    }
                }
            }
            // Every tick: the program may have moved on.
            fresh = self
                .fresh_view
                .filter(|size| holding || self.lite_now().unwrap_or(self.program_size) != *size)
                .map(|size| FreshPass { size, newest });
        }
        let mut tiles = std::collections::HashMap::new();
        let drawn = plan.outgoing.iter().chain(plan.incoming.iter());
        for id in drawn.chain(aux.iter().map(|(_, id)| id)) {
            if self.studio.project().scene_layouts.contains_key(id) {
                tiles.insert(id.clone(), self.studio.scene_tiles(id, now));
            }
        }
        Ok(TickJob {
            made_thumbs,
            delay: self.render_delay,
            aux,
            now,
            program: self.program.take().expect("checked above"),
            project: self.studio.project().clone(),
            plan,
            fx,
            stinger_frame,
            uploads,
            tiles,
            lite: self.lite_now(),
            preview_size: self.preview_size,
            fresh,
            view_age_us,
        })
    }

    /// Last third of a tick, under the host's lock: take the compositor back, apply what was
    /// queued while it was out, and write the recording, the delay and the outputs.
    pub fn finish_tick(&mut self, rendered: RenderedTick) -> Result<TickOutput, EngineError> {
        let RenderedTick {
            program,
            live,
            now,
            aux,
            made_thumbs,
            render_time,
            lite,
            fresh,
            view_age_us,
        } = rendered;
        // Behind when drawing the picture took more than a frame and a half: skip the optional work.
        let period = 1_000_000 * u64::from(self.fps.den) / u64::from(self.fps.num.max(1));
        self.behind = render_time.as_micros() as u64 > period * 3 / 2;
        self.program = Some(program);
        self.apply_queued();
        // A recording that began while this picture was drawn light (it cannot be: the host commits one between pictures) still gets a
        // picture of the program's own size.
        let live = match lite {
            Some(_) if self.iso.is_some() || self.delay.is_some() => {
                live.scaled(self.program_size.0, self.program_size.1)
            }
            _ => live,
        };
        if self.iso.is_some() {
            // The recording carries the bug and the overlays only where their switches say so.
            let dressed = self.dress(&live, studio_core::bug::OutputKind::Recording, now);
            let mut write_failed = None;
            if let Some(iso) = &mut self.iso {
                write_failed = iso
                    .program_frame(dressed.as_ref().unwrap_or(&live))
                    .and_then(|()| iso.tick_audio(now))
                    .err();
            }
            // A writer that failed ends the recording here; the show goes on.
            if let Some(e) = write_failed {
                self.fail_recording(now, &e);
            }
        }
        let delayed = match &mut self.delay {
            Some(d) => {
                d.push(live.clone())?;
                d.pop(now)?
            }
            None => None,
        };
        let delayed = match (delayed, &self.stream_captions) {
            (Some(f), Some(l)) => {
                let p = self.program.as_mut().expect("just put back");
                Some(p.burn_captions(&f, l, now))
            }
            (d, _) => d,
        };
        let stream_bugged = self.dress(
            delayed.as_ref().unwrap_or(&live),
            studio_core::bug::OutputKind::Stream,
            now,
        );
        let (mut preview, mut monitor, mut scene_frames) =
            (None, None, std::collections::HashMap::new());
        for (kind, f) in aux {
            match kind {
                AuxKind::Preview => preview = Some(f),
                AuxKind::Monitor => monitor = Some(f),
                AuxKind::Scene(key) => {
                    scene_frames.insert(key, f);
                }
            }
        }
        let lite = lite.is_some() && live.width != self.program_size.0;
        Ok(TickOutput {
            lite,
            live,
            fresh,
            view_age_us,
            delayed,
            stream_bugged,
            preview,
            monitor,
            scene_frames,
            thumbnails: made_thumbs
                .into_iter()
                .filter_map(|id| self.thumbs.get(&id).cloned().map(|f| (id, f)))
                .collect(),
        })
    }

    /// `frame` (the program) with the marks that apply to `output` drawn in, or `None` when none
    /// do (send `frame` as it is). For the virtual camera, NDI, SRT and the operator's preview;
    /// the stream is [`TickOutput::for_stream`] and the recording is done inside the tick.
    pub fn frame_for(
        &mut self,
        output: studio_core::bug::OutputKind,
        frame: &Frame,
        now: Micros,
    ) -> Option<Frame> {
        self.dress(frame, output, now)
    }

    /// `frame` with the bug and then the overlays that apply to `output` drawn in (one copy), or
    /// `None` when none apply.
    fn dress(
        &mut self,
        frame: &Frame,
        output: studio_core::bug::OutputKind,
        now: Micros,
    ) -> Option<Frame> {
        let marks = self.studio.bug_layers(now, output);
        let ovs = self.studio.overlay_layers(now, output);
        let shaped = self.formats.iter().position(|(k, _)| *k == output);
        let guides = output == studio_core::bug::OutputKind::Preview && self.guides.any();
        if marks.is_empty() && ovs.is_empty() && shaped.is_none() && !guides {
            return None;
        }
        let mut f = match shaped {
            Some(i) => crate::format::shaped(frame, &self.formats[i].1, self.centers[i]),
            None => frame.clone(),
        };
        self.bug.paint(&mut f, &marks);
        self.overlays.paint(&mut f, &ovs);
        if guides {
            crate::guides::paint(&mut f, &self.guides);
        }
        Some(f)
    }
}

struct EnginePicker<'a> {
    project: &'a studio_core::project::Project,
    last: &'a BTreeMap<String, Frame>,
}

impl crate::chroma::Picker for EnginePicker<'_> {
    fn pick(&self, scene: &str, index: usize, x: f32, y: f32) -> Option<[u8; 3]> {
        let layer = self.project.scene(scene)?.layers.get(index)?;
        let f = self.last.get(&layer.source)?;
        let (px, py) = ((x * f.width as f32) as u32, (y * f.height as f32) as u32);
        Some(crate::compositor::pick_key_color(
            f,
            px.saturating_sub(2),
            py.saturating_sub(2),
            5,
            5,
        ))
    }
}

/// The ids of the chroma presses.
pub const CHROMA_PRESSES: [&str; 6] = [
    "chroma_on",
    "chroma_set",
    "chroma_preset",
    "chroma_pick",
    "chroma_keyer",
    "chroma_external",
];

impl Engine {
    /// The chroma part of a Surface's `StateView.items`: one `{"kind":"layer",...}` per layer of
    /// every scene and one `{"kind":"keyers",...}` (wire format in `design/STUDIO-UI.md`).
    pub fn chroma_items(&self) -> Vec<serde_json::Value> {
        let mut items = Vec::new();
        for scene in &self.studio.project().scenes {
            for index in 0..scene.layers.len() {
                items.push(serde_json::json!({
                    "kind": "layer",
                    "scene": scene.id,
                    "index": index,
                    "chroma": self.chroma_state(&scene.id, index),
                }));
            }
        }
        items.push(serde_json::json!({"kind": "keyers", "keyers": self.keyers_state()}));
        items
    }

    /// Handle a Surface press if it is a chroma press: `None` means "not mine".
    pub fn chroma_surface_press(
        &mut self,
        id: &str,
        arg: Option<&serde_json::Value>,
    ) -> Option<Result<(), studio_core::ui::PressError>> {
        if !CHROMA_PRESSES.contains(&id) {
            return None;
        }
        let null = serde_json::Value::Null;
        Some(
            self.chroma_press(id, arg.unwrap_or(&null))
                .map_err(studio_core::ui::PressError::Refused),
        )
    }
}

/// A small picture of a source for scopes and colour matching (same size for every source).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceThumb {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Box-average downscale to `w` x `h` (the picture is not enlarged; a smaller one is resampled).
pub fn thumb_of(f: &Frame, w: u32, h: u32) -> Vec<u8> {
    let (fw, fh) = (f.width as usize, f.height as usize);
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    // Each column's span of source pixels is the same on every row: worked out once.
    let spans: Vec<(usize, usize)> = (0..w)
        .map(|x| {
            let x0 = (u64::from(x) * fw as u64 / u64::from(w)) as usize;
            let x1 = ((u64::from(x) + 1) * fw as u64).div_ceil(u64::from(w)) as usize;
            let x1 = x1.min(fw);
            (x0.min(fw.saturating_sub(1)), x1.max(x0 + 1).min(fw))
        })
        .collect();
    for y in 0..h {
        let y0 = (u64::from(y) * fh as u64 / u64::from(h)) as usize;
        let y1 = (((u64::from(y) + 1) * fh as u64).div_ceil(u64::from(h)) as usize).min(fh);
        for &(x0, x1) in &spans {
            let mut sum = [0u64; 4];
            let mut n = 0u64;
            for yy in y0..y1.max(y0 + 1).min(fh) {
                let row = &f.rgba[(yy * fw + x0) * 4..(yy * fw + x1) * 4];
                for p in row.as_chunks::<4>().0 {
                    sum[0] += u64::from(p[0]);
                    sum[1] += u64::from(p[1]);
                    sum[2] += u64::from(p[2]);
                    sum[3] += u64::from(p[3]);
                    n += 1;
                }
            }
            let n = n.max(1);
            out.extend(sum.map(|s| (s / n) as u8));
        }
    }
    out
}

impl Engine {
    /// Thumbnails of every source's latest picture, all `w` x `h`, for the camera rig's scopes and
    /// matching. A few times a second is enough.
    pub fn source_thumbs(&self, w: u32, h: u32) -> Vec<SourceThumb> {
        self.last
            .iter()
            .map(|(id, f)| SourceThumb {
                id: id.clone(),
                width: w,
                height: h,
                rgba: thumb_of(f, w, h),
            })
            .collect()
    }

    /// The sources that are on air right now (the program scene's tiles or layers, and the
    /// scene it is moving away from during a transition): matching must not touch these.
    pub fn on_air_sources(&mut self, now: Micros) -> Vec<String> {
        let plan = crate::program::Plan::from_studio(&mut self.studio, now);
        let mut out: Vec<String> = Vec::new();
        for id in plan.outgoing.iter().chain(plan.incoming.iter()) {
            for t in self.studio.scene_tiles(id, now) {
                if t.layer.visible && !out.contains(&t.layer.source) {
                    out.push(t.layer.source);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod thumb_tests {
    use super::*;

    /// The plain per-pixel average the faster `thumb_of` replaced.
    fn reference(f: &Frame, w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        for y in 0..h {
            let (y0, y1) = (
                (u64::from(y) * u64::from(f.height) / u64::from(h)) as u32,
                (((u64::from(y) + 1) * u64::from(f.height)).div_ceil(u64::from(h)) as u32)
                    .min(f.height),
            );
            for x in 0..w {
                let (x0, x1) = (
                    (u64::from(x) * u64::from(f.width) / u64::from(w)) as u32,
                    (((u64::from(x) + 1) * u64::from(f.width)).div_ceil(u64::from(w)) as u32)
                        .min(f.width),
                );
                let (mut sum, mut n) = ([0u64; 4], 0u64);
                for yy in y0..y1.max(y0 + 1).min(f.height) {
                    for xx in x0..x1.max(x0 + 1).min(f.width) {
                        let p = f.pixel(xx, yy);
                        for k in 0..4 {
                            sum[k] += u64::from(p[k]);
                        }
                        n += 1;
                    }
                }
                out.extend(sum.map(|s| (s / n.max(1)) as u8));
            }
        }
        out
    }

    #[test]
    fn thumbnails_match_the_plain_average_shrinking_and_enlarging() {
        for (fw, fh, w, h) in [
            (1280, 720, 160, 90),
            (1920, 1080, 160, 90),
            (7, 5, 3, 2),
            (3, 2, 8, 6),
            (1, 1, 4, 4),
            (100, 3, 160, 90),
        ] {
            let px: Vec<u8> = (0..fw as usize * fh as usize * 4)
                .map(|i| (i * 37 % 253) as u8)
                .collect();
            let f = Frame::new(fw, fh, px, 0);
            assert_eq!(
                thumb_of(&f, w, h),
                reference(&f, w, h),
                "{fw}x{fh} -> {w}x{h}"
            );
        }
    }
}
