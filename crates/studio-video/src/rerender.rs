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

/// One source recorded in more than one file (its writer failed and the file was started again as a new part): each part is
/// asked for the time it covers, and the picture before a part's first one is the previous part's newest.
pub struct PartsIso {
    /// (where the part starts on the recording clock, the part), in time order.
    parts: Vec<(Micros, Box<dyn IsoReader>)>,
}

impl PartsIso {
    pub fn new(parts: Vec<(Micros, Box<dyn IsoReader>)>) -> Self {
        let mut parts = parts;
        parts.sort_by_key(|(start, _)| *start);
        PartsIso { parts }
    }
}

impl IsoReader for PartsIso {
    fn frame_at(&mut self, t: Micros) -> Option<Frame> {
        let mut i = self
            .parts
            .iter()
            .rposition(|(start, _)| *start <= t)
            .unwrap_or(0);
        loop {
            if let Some(f) = self.parts[i].1.frame_at(t) {
                return Some(f);
            }
            if i == 0 {
                return None;
            }
            i -= 1;
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct RenderSummary {
    pub frames: u64,
    pub length_us: Micros,
    /// True when the progress callback stopped the render early (`frames` were written).
    pub cancelled: bool,
}

/// The titles of an edit list over time: each `title_events` show and hide drives a title player,
/// so a title animates in and out as it did live, and a span the editor added is drawn the same.
struct EditTitles {
    players: std::collections::BTreeMap<String, studio_core::title::TitlePlayer>,
    next: usize,
    events: Vec<studio_core::edit::TitleEvent>,
}

impl EditTitles {
    fn new(edit: &EditList) -> Self {
        let mut events = edit.title_events.clone();
        events.sort_by_key(|e| e.at);
        EditTitles {
            players: Default::default(),
            next: 0,
            events,
        }
    }

    /// Times only go forward.
    fn at(&mut self, project: &Project, t: Micros) -> Vec<(String, studio_core::title::TitleLook)> {
        while self.next < self.events.len() && self.events[self.next].at <= t {
            let ev = &self.events[self.next];
            self.next += 1;
            if ev.template.is_empty() {
                for p in self.players.values_mut() {
                    p.hide(ev.at);
                }
                continue;
            }
            if ev.shown {
                if let Some(tpl) = project.titles.iter().find(|x| x.id == ev.template) {
                    let mut p = studio_core::title::TitlePlayer::new(tpl, ev.values.clone());
                    p.show(ev.at);
                    self.players.insert(ev.template.clone(), p);
                }
            } else if let Some(p) = self.players.get_mut(&ev.template) {
                p.hide(ev.at);
            }
        }
        let mut out = Vec::new();
        for (id, p) in &mut self.players {
            let look = p.look(t);
            if look.visible {
                let html = project
                    .titles
                    .iter()
                    .find(|x| x.id == *id)
                    .and_then(|x| x.render(&p.values).ok())
                    .unwrap_or_default();
                out.push((html, look));
            }
        }
        self.players.retain(|_, p| p.on_air());
        out
    }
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
        project, edit, readers, program, stinger, None, fps, length_us, sink,
    )
}

/// The full re-render: stinger animation, and the titles that were on air.
#[allow(clippy::too_many_arguments)]
pub fn render_full(
    project: &Project,
    edit: &EditList,
    readers: &mut HashMap<String, Box<dyn IsoReader>>,
    program: &mut Program,
    stinger: Option<&crate::stinger::Stinger>,
    titles: Option<&crate::record::TitleTrack>,
    fps: Fps,
    length_us: Micros,
    sink: &mut dyn FrameSink,
) -> Result<RenderSummary, RecordError> {
    render_progress(
        project,
        edit,
        readers,
        program,
        stinger,
        titles.map_or(TitleSource::None, TitleSource::Track),
        fps,
        length_us,
        sink,
        &mut |_, _| true,
    )
}

/// Where a re-render's titles come from.
#[derive(Clone, Copy)]
pub enum TitleSource<'a> {
    /// No titles.
    None,
    /// The frame-by-frame track recorded with the program.
    Track(&'a crate::record::TitleTrack),
    /// The edit list's title events: titles added or moved in the editor are drawn, and animate
    /// as they did live.
    EditList,
}

/// As [`render_full`], reporting `(frames done, frames in all)` after each picture; return false
/// from `progress` to stop (the sink is left for the caller to finish).
#[allow(clippy::too_many_arguments)]
pub fn render_progress(
    project: &Project,
    edit: &EditList,
    readers: &mut HashMap<String, Box<dyn IsoReader>>,
    program: &mut Program,
    stinger: Option<&crate::stinger::Stinger>,
    titles: TitleSource<'_>,
    fps: Fps,
    length_us: Micros,
    sink: &mut dyn FrameSink,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<RenderSummary, RecordError> {
    render_kept(
        project, edit, readers, program, stinger, titles, fps, length_us, None, sink, progress,
    )
}

/// The recording-clock time a program time falls at, given the kept stretches laid end to end.
/// Past the end of them it stays on the last picture.
pub fn source_time(kept: &[(Micros, Micros)], program: Micros) -> Micros {
    let mut acc = 0;
    for &(from, to) in kept {
        let len = to - from;
        if program < acc + len {
            return from + (program - acc);
        }
        acc += len;
    }
    kept.last().map_or(program, |&(_, to)| to)
}

/// The marks to draw into a re-render at program time `t`: the ones up in the edit list that are
/// on the recording output, with the opacity their fades give (ramped from the time of the last
/// up/down event, since the list keeps no per-frame alpha).
pub fn bug_draws_at(
    edit: &EditList,
    t: Micros,
    safe_area: studio_core::bug::SafeArea,
) -> Vec<studio_core::bug::BugDraw> {
    use studio_core::edit::BugOp;
    edit.bug_at(t)
        .into_iter()
        .filter(|m| m.outputs.recording)
        .filter_map(|m| {
            let since = edit
                .bug_events
                .iter()
                .filter(|e| e.mark == m.id && e.at <= t)
                .filter(|e| matches!(e.op, BugOp::Enable | BugOp::Disable | BugOp::Set { .. }))
                .map(|e| e.at)
                .max();
            let ramp = |dur: Micros| match since {
                Some(at) if dur > 0 => ((t - at) as f32 / dur as f32).min(1.0),
                _ => 1.0,
            };
            let alpha = if m.enabled {
                m.opacity * ramp(m.fade_in_us)
            } else {
                // Down: fading out only if it had been up (an event says when it went down).
                match since {
                    Some(_) => m.opacity * (1.0 - ramp(m.fade_out_us)),
                    None => 0.0,
                }
            };
            (alpha > 0.0).then_some(studio_core::bug::BugDraw {
                alpha,
                mark: m,
                safe_area,
            })
        })
        .collect()
}

/// As [`render_progress`], reading the recorded pictures through `kept` (the stretches of the
/// recording the program is made from, in order, as after a ripple delete): program time `t`
/// shows what was recorded at `source_time(kept, t)`, while the edit list, titles and layouts are
/// already on the program clock. `None` reads the recording as it is.
#[allow(clippy::too_many_arguments)]
pub fn render_kept(
    project: &Project,
    edit: &EditList,
    readers: &mut HashMap<String, Box<dyn IsoReader>>,
    program: &mut Program,
    stinger: Option<&crate::stinger::Stinger>,
    titles: TitleSource<'_>,
    fps: Fps,
    length_us: Micros,
    kept: Option<&[(Micros, Micros)]>,
    sink: &mut dyn FrameSink,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<RenderSummary, RecordError> {
    render_kept_media(
        project,
        edit,
        readers,
        RenderExtras::default(),
        program,
        stinger,
        titles,
        fps,
        length_us,
        kept,
        sink,
        progress,
    )
}

/// What a re-render adds to the recorded pictures.
#[derive(Default)]
pub struct RenderExtras<'a> {
    /// The project's media clips, from [`crate::rerender_media::MediaReel::for_project`].
    pub media: Option<&'a mut [crate::rerender_media::MediaReel]>,
    /// The shape the recorded program file was cut to (`Manifest::program_format`): the program
    /// is drawn at the canvas and cut the same way, then the bug and overlays go on.
    pub format: Option<&'a crate::format::OutputFormat>,
}

/// As [`render_kept`], with the media clips of the project (`media`, from
/// [`crate::rerender_media::MediaReel::for_project`]) drawn from their own files.
#[allow(clippy::too_many_arguments)]
pub fn render_kept_media(
    project: &Project,
    edit: &EditList,
    readers: &mut HashMap<String, Box<dyn IsoReader>>,
    extras: RenderExtras<'_>,
    program: &mut Program,
    stinger: Option<&crate::stinger::Stinger>,
    titles: TitleSource<'_>,
    fps: Fps,
    length_us: Micros,
    kept: Option<&[(Micros, Micros)]>,
    sink: &mut dyn FrameSink,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<RenderSummary, RecordError> {
    let total = fps.frame_at(length_us);
    let mut edit_titles = EditTitles::new(edit);
    let mut bug = crate::bug::BugPainter::new();
    let mut overlays = crate::overlay::OverlayPainter::new();
    let RenderExtras { media, format } = extras;
    let media: &mut [crate::rerender_media::MediaReel] = media.unwrap_or(&mut []);
    let mut follow = crate::format::Follow::default();
    for n in 0..total {
        let t = fps.time_of(n);
        let src_t = kept.map_or(t, |k| source_time(k, t));
        for (id, r) in readers.iter_mut() {
            if let Some(f) = r.frame_at(src_t) {
                // Only a changed picture needs sending to the GPU.
                if program.source_pts(id) != Some(f.pts) {
                    program.set_source_frame(id, &f);
                }
            }
        }
        for reel in media.iter_mut() {
            if let Some(f) = reel.picture_at(edit, t) {
                program.set_source_frame(reel.id(), &f);
            }
        }
        let mut plan = Plan::from_edit_list(edit, t);
        plan.titles = match titles {
            TitleSource::Track(track) => track.at(t, fps.time_of(1).max(1)),
            TitleSource::EditList => edit_titles.at(project, t),
            TitleSource::None => Vec::new(),
        };
        if !project.scene_layouts.is_empty() {
            // Every scene on air (the one going out during a transition too) from the edit list.
            let tiles: HashMap<_, _> = plan
                .outgoing
                .iter()
                .chain(plan.incoming.iter())
                .filter(|id| project.scene_layouts.contains_key(*id))
                .map(|id| {
                    (
                        id.clone(),
                        studio_core::layout::scene_tiles_at(project, edit, id, t),
                    )
                })
                .collect();
            program.set_scene_tiles(tiles);
        }
        let st = plan
            .transition
            .as_ref()
            .and_then(|tf| tf.stinger)
            .and_then(|s| stinger?.frame_at(s.position_us));
        let mut frame = program.render(project, &plan, &SceneFx::default(), st, t);
        if let Some(fmt) = format {
            let on_air = plan.incoming.clone().or_else(|| plan.outgoing.clone());
            let target = crate::format::target_center(project, on_air.as_deref(), &fmt.crop);
            let center = follow.step(target, fmt.follow_speed);
            frame = crate::format::shaped(&frame, fmt, center);
        }
        // The bug goes on last, as it did live (when the recording output carried it).
        let marks = bug_draws_at(edit, t, project.bug.safe_area);
        if !marks.is_empty() {
            bug.paint(&mut frame, &marks);
        }
        // The overlays that were on air, on top of it, in the phase they were in.
        let ovs = edit.overlay_draws_at(t, project.bug.safe_area);
        if !ovs.is_empty() {
            overlays.paint(&mut frame, &ovs);
        }
        sink.write(&frame)?;
        if !progress(n + 1, total) {
            return Ok(RenderSummary {
                frames: n + 1,
                length_us,
                cancelled: true,
            });
        }
    }
    Ok(RenderSummary {
        frames: total,
        length_us,
        cancelled: false,
    })
}
