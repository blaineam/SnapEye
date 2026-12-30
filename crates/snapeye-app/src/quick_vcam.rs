//! Quick mode's virtual camera (Windows): the screen with the webcam overlay, sent to the SnapEye
//! virtual camera so Zoom, Teams, Meet or OBS can pick it as a camera. Turned on and off from the
//! tray menu. The camera itself, its registration and the no-signal card are `studio-vcam`.

use crate::i18n::t;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use snapeye_core::{backend::PixelFormat, camera::CameraChoice, settings::Corner, CaptureTarget};
use studio_vcam::compose::{overlay_corner, Corner as VCorner, Overlay};
use studio_vcam::config::{VcamConfig, VcamFormat};
use studio_vcam::platform::windows::{register_source, unregister_source, Scope, VirtualCamera};
use studio_vcam::platform::windows_layout::ring_path;
use studio_vcam::ring::{Ring, DEFAULT_SLOTS};
use studio_vcam::session::Session;

struct Running {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

static ACTIVE: Mutex<Option<Running>> = Mutex::new(None);

pub fn is_on() -> bool {
    ACTIVE.lock().map(|g| g.is_some()).unwrap_or(false)
}

/// The tray menu line for the current state. `locked`: starting it needs the Studio plan, and the
/// line says so, as every paid control does (it is not greyed out: picking it opens the paywall).
pub fn menu_text(locked: bool) -> String {
    if is_on() {
        t("Turn off the virtual camera")
    } else if locked {
        format!(
            "{} ({})",
            t("Virtual camera: screen and webcam"),
            t("Needs SnapEye Studio")
        )
    } else {
        t("Virtual camera: screen and webcam")
    }
}

/// Why [`toggle`] did not start the camera.
pub enum Refused {
    /// The plan's gate said no (its answer).
    Plan(serde_json::Value),
    Failed(String),
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Refused::Failed(why)
    }
}

fn corner(c: Corner) -> VCorner {
    match c {
        Corner::TopLeft => VCorner::TopLeft,
        Corner::TopRight => VCorner::TopRight,
        Corner::BottomLeft => VCorner::BottomLeft,
        Corner::BottomRight => VCorner::BottomRight,
    }
}

fn camera_dll() -> Option<PathBuf> {
    let dll = std::env::current_exe()
        .ok()?
        .with_file_name("studio_vcam_mf.dll");
    dll.exists().then_some(dll)
}

/// Turn the virtual camera on or off. Returns a message for a toast: what happened, or why not.
/// `gate` is asked under the lock, just before a start and never when turning off, so two quick
/// picks cannot start it unasked.
pub fn toggle(
    settings: &snapeye_core::settings::Settings,
    gate: impl FnOnce() -> Option<serde_json::Value>,
) -> Result<String, Refused> {
    let mut g = ACTIVE.lock().map_err(|e| e.to_string())?;
    if let Some(mut r) = g.take() {
        r.stop.store(true, Ordering::SeqCst);
        if let Some(t) = r.thread.take() {
            let _ = t.join();
        }
        return Ok(t("Virtual camera off"));
    }
    if let Some(no) = gate() {
        return Err(Refused::Plan(no));
    }
    if !studio_vcam::platform::windows::supported() {
        return Err(
            studio_vcam::capability::capability(studio_vcam::capability::Os::Windows { build: 0 })
                .camera_text
                .into(),
        );
    }
    let dll = camera_dll()
        .ok_or_else(|| t("The camera component (studio_vcam_mf.dll) is not next to SnapEye."))?;
    let pd = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .ok_or_else(|| t("ProgramData is not set"))?;
    let ring_file = ring_path(&pd, "camera");
    studio_vcam::platform::windows::prepare_ring_dir(&ring_file).map_err(|e| e.to_string())?;
    let fmt = VcamFormat::DEFAULT;
    let ring = Ring::create_file(&ring_file, DEFAULT_SLOTS, VcamFormat::MAX, fmt)
        .map_err(|e| e.to_string())?;
    register_source(&dll, Scope::CurrentUser).map_err(|e| e.to_string())?;
    let cam = VirtualCamera::start("SnapEye Camera").map_err(|e| {
        let _ = unregister_source(Scope::CurrentUser);
        e.to_string()
    })?;
    let session = Session::start(
        ring,
        VcamConfig {
            format: fmt,
            ..Default::default()
        },
        Instant::now(),
    )
    .map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    // The camera is dropped on the worker thread (see `studio::CamHandle` for why that is allowed).
    let cam = crate::studio::CamHandle(cam);
    let (stop2, webcam) = (stop.clone(), settings.video.webcam.clone());
    let thread = std::thread::spawn(move || {
        run(session, &stop2, &webcam);
        drop(cam);
        let _ = unregister_source(Scope::CurrentUser);
        studio_vcam::platform::windows::remove_ring_dir(&ring_file);
    });
    *g = Some(Running {
        stop,
        thread: Some(thread),
    });
    Ok(t(
        "Virtual camera on: pick \"SnapEye Camera\" in your meeting app",
    ))
}

/// Stop it if it is running (on quit).
pub fn stop() {
    if let Ok(mut g) = ACTIVE.lock() {
        if let Some(mut r) = g.take() {
            r.stop.store(true, Ordering::SeqCst);
            if let Some(t) = r.thread.take() {
                let _ = t.join();
            }
        }
    }
}

fn run(mut session: Session, stop: &AtomicBool, webcam: &snapeye_core::settings::WebcamSettings) {
    let mut backend = snapeye_platform::default_backend();
    let cam = if webcam.overlay {
        snapeye_platform::studio_win::open_camera(&CameraChoice::Default, None).ok()
    } else {
        None
    };
    let frame_gap = Duration::from_millis(1000 / 15);
    while !stop.load(Ordering::SeqCst) {
        let t0 = Instant::now();
        if let Ok(frame) = backend.capture_still(&CaptureTarget::Screen { monitor: Some(0) }) {
            let (w, h) = (frame.width as usize, frame.height as usize);
            let mut px = Vec::with_capacity(w * h * 4);
            for row in 0..h {
                px.extend_from_slice(&frame.data[row * frame.stride..row * frame.stride + w * 4]);
            }
            if frame.format == PixelFormat::Rgba8 {
                studio_vcam::transform::swap_rb(&mut px);
            }
            if let Some(c) = cam.as_ref().and_then(|c| c.latest.get()) {
                overlay_corner(
                    &mut px,
                    (w, h),
                    &c.bgra,
                    (c.width as usize, c.height as usize),
                    Overlay {
                        corner: corner(webcam.corner),
                        fraction: webcam.size_fraction,
                        mirror: false,
                    },
                );
            }
            let _ = session.send_bgra_fit(&px, frame.width, frame.height, Instant::now());
        }
        let _ = session.tick(Instant::now());
        if let Some(rest) = frame_gap.checked_sub(t0.elapsed()) {
            std::thread::sleep(rest);
        }
    }
    session.stop();
}
