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
use crate::htmltitle::HtmlTitleRaster;
use crate::program::Program;
use crate::record::{Manifest, RecordError, SinkFactory};
use crate::rerender::{render_progress, IsoReader, TitleSource};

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
        mut sinks: Box<dyn SinkFactory>,
        open: OpenIso,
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
                let result = run(&req, gpu, sinks.as_mut(), &open, &s2);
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
    shared: &Shared,
) -> Result<RerenderStatus, RecordError> {
    let manifest = Manifest::read(&req.dir)?;
    let mut readers: HashMap<String, Box<dyn IsoReader>> = HashMap::new();
    for s in &manifest.sources {
        let r = open(&req.dir.join(&s.file), s.width, s.height, manifest.fps)
            .map_err(|e| RecordError::Manifest(format!("{}: {e}", s.file)))?;
        readers.insert(s.source.clone(), r);
    }
    let mut program = Program::new(gpu, manifest.canvas_width, manifest.canvas_height);
    program.set_title_rasterizer(Box::new(HtmlTitleRaster));
    // The recorded captions, moved onto the edited output's clock (today the edit only trims the
    // end, so the kept stretch is `0..length`) and burned in again.
    if let Some(cues) = manifest.read_captions(&req.dir)? {
        let cues = crate::caption::remap_cues(&cues, &[(0, req.length_us)]);
        program.set_captions(Some(crate::caption::CaptionLayer {
            style: Default::default(),
            cues,
            shift_us: 0,
        }));
    }
    for (id, g) in manifest.read_grades(&req.dir)? {
        program.set_source_grade(&id, Some(&g));
    }
    let mut sink = sinks.create(
        &req.out,
        manifest.canvas_width,
        manifest.canvas_height,
        manifest.fps,
    )?;
    let total = manifest.fps.frame_at(req.length_us);
    *shared.status.lock().expect("status lock") = RerenderStatus::Running { done: 0, total };
    let summary = render_progress(
        &req.project,
        &req.edit,
        &mut readers,
        &mut program,
        None,
        TitleSource::EditList,
        manifest.fps,
        req.length_us,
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
