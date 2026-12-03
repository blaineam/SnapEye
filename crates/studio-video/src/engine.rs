//! The live engine: one tick per program frame polls the sources, draws the program through the
//! compositor, feeds the delay buffer and the recorders. The driver (a timer thread in the app,
//! a loop in a test) calls [`Engine::tick`] with the show clock.

use std::collections::BTreeMap;
use std::path::Path;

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

pub struct TickOutput {
    /// The program as it is right now (what the sanctuary screens and the local recording get).
    pub live: Frame,
    /// What the stream gets: the program `delay` ago. `None` until the delay has passed, or when
    /// no delay is set (then `live` is what goes out).
    pub delayed: Option<Frame>,
}

pub struct Engine {
    pub studio: Studio,
    pub program: Program,
    sources: BTreeMap<String, Box<dyn VideoSource>>,
    iso: Option<IsoRecorder>,
    delay: Option<DelayBuffer>,
    fps: Fps,
    fx: SceneFx,
    last: BTreeMap<String, Frame>,
    stream_captions: Option<crate::caption::CaptionLayer>,
    stinger: Option<crate::stinger::Stinger>,
    sanctuary_scene: Option<String>,
}

impl Engine {
    pub fn new(studio: Studio, program: Program) -> Engine {
        let fps = studio.project().fps;
        Engine {
            studio,
            program,
            sources: BTreeMap::new(),
            iso: None,
            delay: None,
            fps,
            fx: SceneFx::default(),
            last: BTreeMap::new(),
            stream_captions: None,
            stinger: None,
            sanctuary_scene: None,
        }
    }

    pub fn add_source(&mut self, id: &str, source: Box<dyn VideoSource>) {
        self.sources.insert(id.into(), source);
    }

    pub fn remove_source(&mut self, id: &str) {
        self.sources.remove(id);
        self.program.forget_source(id);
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
        self.program.set_captions(layer);
    }

    pub fn push_caption(&mut self, cue: crate::caption::CaptionCue) {
        if let Some(l) = self.program.captions_mut() {
            l.push(cue);
        }
    }

    /// The animation played over stinger transitions.
    pub fn set_stinger(&mut self, s: Option<crate::stinger::Stinger>) {
        self.stinger = s;
    }

    /// The scene the sanctuary screens show, independent of the program (slides to the room while
    /// the stream shows cameras). `None` mirrors the program.
    pub fn set_sanctuary_scene(&mut self, scene: Option<&str>) {
        self.sanctuary_scene = scene.map(String::from);
    }

    /// The preview (what the next take will put on air) as a picture.
    pub fn render_preview(&mut self) -> Option<Frame> {
        let id = self.studio.preview()?.clone();
        Some(
            self.program
                .render_scene(self.studio.project(), &id, &self.fx)
                .0,
        )
    }

    /// Show this tick on the open outputs: program, preview and the sanctuary screens.
    pub fn present(&mut self, outputs: &mut crate::outputs::OutputSet, out: &TickOutput) {
        use crate::outputs::OutputRole;
        outputs.present(OutputRole::Program, &out.live);
        if outputs.count(OutputRole::Preview) > 0 {
            if let Some(p) = self.render_preview() {
                outputs.present(OutputRole::Preview, &p);
            }
        }
        if outputs.count(OutputRole::Sanctuary) > 0 {
            match self.sanctuary_scene.clone() {
                Some(id) => {
                    let f = self
                        .program
                        .render_scene(self.studio.project(), &id, &self.fx)
                        .0;
                    outputs.present(OutputRole::Sanctuary, &f);
                }
                None => outputs.present(OutputRole::Sanctuary, &out.live),
            }
        }
    }

    pub fn set_fx(&mut self, fx: SceneFx) {
        self.fx = fx;
    }

    pub fn set_delay(&mut self, delay: Option<DelayBuffer>) {
        self.delay = delay;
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
        self.studio
            .start_recording(now)
            .map_err(|e| EngineError::Studio(e.to_string()))?;
        let c = &self.studio.project().canvas;
        let mut iso = IsoRecorder::start(dir, now, self.fps, (c.width, c.height), factory, true)?;
        // Every file starts with the picture its source is showing at this moment.
        for (id, f) in &self.last {
            iso.source_frame(id, f)?;
        }
        self.iso = Some(iso);
        Ok(())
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
        let captions = self.program.captions_mut().map(|c| c.clone());
        Ok(iso.finish(&edit, len, captions.as_ref())?)
    }

    pub fn edit_list(&self) -> Option<&EditList> {
        self.studio.edit_list()
    }

    /// One program frame at `now` on the show clock.
    pub fn tick(&mut self, now: Micros) -> Result<TickOutput, EngineError> {
        self.studio
            .tick(now)
            .map_err(|e| EngineError::Studio(e.to_string()))?;
        for (id, src) in self.sources.iter_mut() {
            if let Some(f) = src.poll(now) {
                self.program.set_source_frame(id, &f);
                if let Some(iso) = &mut self.iso {
                    iso.source_frame(id, &f)?;
                }
                self.last.insert(id.clone(), f);
            }
        }
        let plan = Plan::from_studio(&mut self.studio, now);
        let stinger_frame = plan
            .transition
            .as_ref()
            .and_then(|t| t.stinger)
            .and_then(|st| self.stinger.as_ref()?.frame_at(st.position_us));
        let live = self
            .program
            .render(self.studio.project(), &plan, &self.fx, stinger_frame, now);
        if let Some(iso) = &mut self.iso {
            iso.program_frame(&live)?;
        }
        let delayed = match &mut self.delay {
            Some(d) => {
                d.push(live.clone())?;
                d.pop(now)?
            }
            None => None,
        };
        let delayed = match (delayed, &self.stream_captions) {
            (Some(f), Some(l)) => Some(self.program.burn_captions(&f, l, now)),
            (d, _) => d,
        };
        Ok(TickOutput { live, delayed })
    }
}
