//! Re-render: apply an edit list to the ISO recordings through the same compositor as the live
//! show, to produce the final program file. Because both paths call [`crate::program::Program`]
//! with a [`Plan`], what a recording looks like does not depend on whether it was made live.

use std::collections::HashMap;

use studio_core::edit::EditList;
use studio_core::project::Project;
use studio_core::time::{Fps, Micros};

use crate::compositor::SceneFx;
use crate::frame::Frame;
use crate::program::{Plan, Program};
use crate::record::{FrameSink, RecordError};

/// Random access into one recorded source: the newest picture at or before a time.
pub trait IsoReader {
    fn frame_at(&mut self, t: Micros) -> Option<Frame>;
}

/// An ISO file held in memory (tests, and short clips).
pub struct MemoryIso {
    frames: Vec<Frame>,
    next: usize,
}

impl MemoryIso {
    pub fn new(frames: Vec<Frame>) -> Self {
        MemoryIso { frames, next: 0 }
    }
}

impl IsoReader for MemoryIso {
    fn frame_at(&mut self, t: Micros) -> Option<Frame> {
        // Usually moving forward; step back only when asked to.
        while self.next > 0 && self.frames.get(self.next - 1).is_some_and(|f| f.pts > t) {
            self.next -= 1;
        }
        while self.frames.get(self.next).is_some_and(|f| f.pts <= t) {
            self.next += 1;
        }
        self.next.checked_sub(1).map(|i| self.frames[i].clone())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct RenderSummary {
    pub frames: u64,
    pub length_us: Micros,
}

/// Render `[0, length_us)` of the edit list at `fps` into `sink`.
pub fn render(
    project: &Project,
    edit: &EditList,
    readers: &mut HashMap<String, Box<dyn IsoReader>>,
    program: &mut Program,
    fps: Fps,
    length_us: Micros,
    sink: &mut dyn FrameSink,
) -> Result<RenderSummary, RecordError> {
    render_with_stinger(project, edit, readers, program, None, fps, length_us, sink)
}

/// As [`render`], with the stinger animation for stinger transitions.
#[allow(clippy::too_many_arguments)]
pub fn render_with_stinger(
    project: &Project,
    edit: &EditList,
    readers: &mut HashMap<String, Box<dyn IsoReader>>,
    program: &mut Program,
    stinger: Option<&crate::stinger::Stinger>,
    fps: Fps,
    length_us: Micros,
    sink: &mut dyn FrameSink,
) -> Result<RenderSummary, RecordError> {
    render_full(
        project, edit, readers, program, stinger, None, None, fps, length_us, sink,
    )
}

/// The full re-render: stinger animation, the titles that were on air and the layout log.
#[allow(clippy::too_many_arguments)]
pub fn render_full(
    project: &Project,
    edit: &EditList,
    readers: &mut HashMap<String, Box<dyn IsoReader>>,
    program: &mut Program,
    stinger: Option<&crate::stinger::Stinger>,
    titles: Option<&crate::record::TitleTrack>,
    layout: Option<&crate::layout::LayoutTimeline>,
    fps: Fps,
    length_us: Micros,
    sink: &mut dyn FrameSink,
) -> Result<RenderSummary, RecordError> {
    let total = fps.frame_at(length_us);
    for n in 0..total {
        let t = fps.time_of(n);
        for (id, r) in readers.iter_mut() {
            if let Some(f) = r.frame_at(t) {
                // Only a changed picture needs sending to the GPU.
                if program.source_pts(id) != Some(f.pts) {
                    program.set_source_frame(id, &f);
                }
            }
        }
        let mut plan = Plan::from_edit_list(edit, t);
        if let Some(track) = titles {
            plan.titles = track.at(t, fps.time_of(1).max(1));
        }
        program.set_layout(layout.and_then(|l| l.frame_at(t)));
        if let Some(l) = layout {
            program.set_speaking_levels(l.speaking_at(t));
        }
        if !project.scene_layouts.is_empty() {
            let mut tiles = HashMap::new();
            if let Some(m) = studio_core::layout::layout_at(project, edit, t) {
                // The program scene's tiles, moving through any layout change in progress.
                tiles.insert(
                    m.scene.clone(),
                    studio_core::layout::tiles_at(project, edit, t),
                );
            }
            program.set_scene_tiles(tiles);
        }
        let st = plan
            .transition
            .as_ref()
            .and_then(|tf| tf.stinger)
            .and_then(|s| stinger?.frame_at(s.position_us));
        let frame = program.render(project, &plan, &SceneFx::default(), st, t);
        sink.write(&frame)?;
    }
    Ok(RenderSummary {
        frames: total,
        length_us,
    })
}
