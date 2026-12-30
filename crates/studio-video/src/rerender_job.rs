//! Re-render as a background job the editor can start, watch and cancel: take a recording's ISO
//! files and an (edited) edit list and write a new program file, honouring cuts, transitions,
//! scene swaps and title spans (drawn with the HTML/CSS title renderer).
//!
//! The job owns its GPU program and its files; the page only sees [`RerenderStatus`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use studio_core::edit::EditList;
use studio_core::project::Project;
use studio_core::time::{Fps, Micros};

use crate::gpu::Gpu;
use crate::program::Program;
use crate::record::{Manifest, RecordError, SinkFactory};
use crate::rerender::{render_kept_media, IsoReader, TitleSource};

/// Where a job is.
#[derive(Clone, Debug, PartialEq)]
pub enum RerenderStatus {
    /// Opening the recording's files.
    Starting,
    /// `done` of `total` pictures written.
    Running {
        done: u64,
        total: u64,
    },
    /// Finished: the file at `path` holds `frames` pictures.
    Done {
        path: PathBuf,
        frames: u64,
    },
    /// Stopped by the user; the partial file was deleted.
    Cancelled,
    Failed(String),
}

impl RerenderStatus {
    pub fn finished(&self) -> bool {
        !matches!(
            self,
            RerenderStatus::Starting | RerenderStatus::Running { .. }
        )
    }

    /// 0..1 for a progress bar.
    pub fn fraction(&self) -> f32 {
        match self {
            RerenderStatus::Running { done, total } if *total > 0 => *done as f32 / *total as f32,
            RerenderStatus::Done { .. } => 1.0,
            _ => 0.0,
        }
    }
}

/// What to re-render.
pub struct RerenderRequest {
    /// The recording folder (`iso.json` and the ISO files).
    pub dir: PathBuf,
    pub project: Project,
    /// The edit list as it is now (after the editor's changes).
    pub edit: EditList,
    /// How long the result is (the editor's trimmed end).
    pub length_us: Micros,
    /// The new program file.
    pub out: PathBuf,
}

/// Opens one recorded file for reading: the platform's decoder, or a test's memory reader.
pub type OpenIso =
    Box<dyn Fn(&Path, u32, u32, Fps) -> Result<Box<dyn IsoReader>, String> + Send + Sync>;

/// The platform's own decoder (Media Foundation, GStreamer).
pub fn platform_open() -> OpenIso {
    Box::new(|p, w, h, fps| crate::open_iso(p, w, h, fps).map_err(|e| e.to_string()))
}

struct Shared {
    status: Mutex<RerenderStatus>,
    cancel: AtomicBool,
    done: AtomicU64,
}

/// A running (or finished) re-render.
pub struct RerenderJob {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl RerenderJob {
    /// Start in the background. `sinks` makes the output file; `open` opens each ISO file.
    pub fn start(
        req: RerenderRequest,
        gpu: Arc<Gpu>,
        sinks: Box<dyn SinkFactory>,
        open: OpenIso,
    ) -> RerenderJob {
        Self::start_with_audio(
            req,
            gpu,
            sinks,
            open,
            Some(crate::rerender_audio::platform_audio()),
        )
    }

    /// As [`RerenderJob::start`], reading the recorded program audio with `audio` (`None`: the
    /// result is silent). `start` uses the platform's decoder.
    pub fn start_with_audio(
        req: RerenderRequest,
        gpu: Arc<Gpu>,
        sinks: Box<dyn SinkFactory>,
        open: OpenIso,
        audio: Option<crate::rerender_audio::OpenAudio>,
    ) -> RerenderJob {
        Self::start_with_media(
            req,
            gpu,
            sinks,
            open,
            audio,
            Some(crate::rerender_media::platform_media()),
        )
    }

    /// As [`RerenderJob::start_with_audio`], opening the project's media clips (video files played
    /// on a cue) with `media` (`None`: they are left out of the re-render).
    pub fn start_with_media(
        req: RerenderRequest,
        gpu: Arc<Gpu>,
        mut sinks: Box<dyn SinkFactory>,
        open: OpenIso,
        audio: Option<crate::rerender_audio::OpenAudio>,
        media: Option<crate::rerender_media::OpenMedia>,
    ) -> RerenderJob {
        let shared = Arc::new(Shared {
            status: Mutex::new(RerenderStatus::Starting),
            cancel: AtomicBool::new(false),
            done: AtomicU64::new(0),
        });
        let s2 = shared.clone();
        let thread = std::thread::Builder::new()
            .name("studio-rerender".into())
            .spawn(move || {
                crate::qos::background();
                let result = run(
                    &req,
                    gpu,
                    sinks.as_mut(),
                    &open,
                    audio.as_ref(),
                    media.as_ref(),
                    &s2,
                );
                let status = match result {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = std::fs::remove_file(&req.out);
                        RerenderStatus::Failed(e.to_string())
                    }
                };
                *s2.status.lock().expect("status lock") = status;
            })
            .expect("a thread can be spawned");
        RerenderJob {
            shared,
            thread: Some(thread),
        }
    }

    pub fn status(&self) -> RerenderStatus {
        self.shared.status.lock().expect("status lock").clone()
    }

    /// Ask the job to stop; it deletes its partial file.
    pub fn cancel(&self) {
        self.shared.cancel.store(true, Ordering::SeqCst);
    }

    /// Wait for the job to end and return its last status.
    pub fn wait(&mut self) -> RerenderStatus {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.status()
    }
}

impl Drop for RerenderJob {
    fn drop(&mut self) {
        // Leaving a job behind must not leave a worker writing a file nobody watches.
        self.shared.cancel.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(
    req: &RerenderRequest,
    gpu: Arc<Gpu>,
    sinks: &mut dyn SinkFactory,
    open: &OpenIso,
    audio_open: Option<&crate::rerender_audio::OpenAudio>,
    media_open: Option<&crate::rerender_media::OpenMedia>,
    shared: &Shared,
) -> Result<RerenderStatus, RecordError> {
    let manifest = Manifest::read(&req.dir)?;
    // The stretches of the recording the program is made from: what a ripple delete left, cut to
    // the editor's end. With nothing deleted it is the recording from the start, `length` long.
    let kept: Vec<(u64, u64)> = if req.edit.removed.is_empty() {
        vec![(0, req.length_us)]
    } else {
        let mut left = req.length_us;
        let mut out = Vec::new();
        for r in req.edit.kept_ranges(manifest.length_us) {
            if left == 0 {
                break;
            }
            let len = (r.to_us - r.from_us).min(left);
            out.push((r.from_us, r.from_us + len));
            left -= len;
        }
        out
    };
    let mut readers: HashMap<String, Box<dyn IsoReader>> = HashMap::new();
    // A source that has more than one file (a writer failed and the file was started again) is read as one source through its parts.
    type Parts = Vec<(u64, Box<dyn IsoReader>)>;
    let mut by_source: std::collections::BTreeMap<String, Parts> = Default::default();
    for s in &manifest.sources {
        let r = open(&req.dir.join(&s.file), s.width, s.height, manifest.fps)
            .map_err(|e| RecordError::Manifest(format!("{}: {e}", s.file)))?;
        by_source
            .entry(s.source.clone())
            .or_default()
            .push((s.start_us.unwrap_or(0), r));
    }
    for (id, mut parts) in by_source {
        if parts.len() == 1 {
            readers.insert(id, parts.remove(0).1);
        } else {
            readers.insert(id, Box::new(crate::rerender::PartsIso::new(parts)));
        }
    }
    let mut program = Program::new(gpu, manifest.canvas_width, manifest.canvas_height);
    // Titles may name pictures and fonts that sit beside the recording.
    program.set_title_rasterizer(Box::new(crate::htmltitle::HtmlTitleRasterIn {
        base_dir: req.dir.clone(),
    }));
    // The recorded captions, moved onto the edited output's clock (today the edit only trims the
    // end, so the kept stretch is `0..length`) and burned in again.
    if let Some(cues) = manifest.read_captions(&req.dir)? {
        let cues = crate::caption::remap_cues(&cues, &kept);
        program.set_captions(Some(crate::caption::CaptionLayer {
            style: Default::default(),
            cues,
            shift_us: 0,
        }));
    }
    for (id, g) in manifest.read_grades(&req.dir)? {
        program.set_source_grade(&id, Some(&g));
    }
    // The recorded program sound, cut like the picture (today the edit only trims the end, so
    // the kept stretch is `0..length`), with short dips at the ends.
    let sound = manifest
        .program
        .as_ref()
        .and_then(|p| audio_open?(&req.dir.join(p)))
        .map(|a| {
            let samples = crate::rerender_audio::remap_audio(&a, &kept, 10_000);
            (a.rate, a.channels, samples)
        })
        .filter(|(_, _, s)| !s.is_empty());
    let mut sink = sinks.create_av(
        &req.out,
        manifest
            .program_format
            .as_ref()
            .map_or(manifest.canvas_width, |f| f.width),
        manifest
            .program_format
            .as_ref()
            .map_or(manifest.canvas_height, |f| f.height),
        manifest.fps,
        sound
            .as_ref()
            .map(|(rate, channels, _)| crate::record::AudioFormat {
                rate: *rate,
                channels: *channels,
            }),
    )?;
    let total = manifest.fps.frame_at(req.length_us);
    *shared.status.lock().expect("status lock") = RerenderStatus::Running { done: 0, total };
    let mut reels = media_open.map_or_else(Vec::new, |o| {
        crate::rerender_media::MediaReel::for_project(&req.project, o)
    });
    let summary = render_kept_media(
        &req.project,
        &req.edit,
        &mut readers,
        crate::rerender::RenderExtras {
            media: Some(&mut reels),
            format: manifest.program_format.as_ref(),
        },
        &mut program,
        None,
        TitleSource::EditList,
        manifest.fps,
        req.length_us,
        Some(&kept),
        sink.as_mut(),
        &mut |done, total| {
            shared.done.store(done, Ordering::SeqCst);
            // Progress every picture is cheap: a lock and a copy.
            if let Ok(mut st) = shared.status.lock() {
                *st = RerenderStatus::Running { done, total };
            }
            !shared.cancel.load(Ordering::SeqCst)
        },
    )?;
    if let Some((rate, channels, samples)) = &sound {
        if !summary.cancelled {
            // 10 ms blocks, in order and gap-free from the start of the file.
            let per = (*rate as usize / 100) * usize::from(*channels);
            let mut written = 0usize;
            for chunk in samples.chunks(per.max(1)) {
                let at = (written / usize::from(*channels)) as u128 * 1_000_000 / u128::from(*rate);
                sink.write_audio(&studio_core::audio_track::AudioBlock {
                    at_us: at as u64,
                    rate: *rate,
                    channels: *channels,
                    samples: chunk.to_vec(),
                })?;
                written += chunk.len();
            }
        }
    }
    let frames = sink.finish()?;
    if summary.cancelled {
        let _ = std::fs::remove_file(&req.out);
        return Ok(RerenderStatus::Cancelled);
    }
    Ok(RerenderStatus::Done {
        path: req.out.clone(),
        frames,
    })
}
