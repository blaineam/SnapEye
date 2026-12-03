//! Windows backend: Windows.Graphics.Capture for pixels, Win32 for the list of
//! displays and windows, `RegisterHotKey` for global shortcuts.

mod apps;
mod audio;
mod camera;
mod capture;
pub mod crash_trace;
pub mod hotkeys;
pub mod interrupt;
mod monitors;
mod overlay;
mod record;
mod replay;
pub mod studio_media;
pub mod trim;
mod vr;
mod windows_list;

use snapeye_core::{
    frame_ops::{compose, Placed},
    Capabilities, CaptureBackend, CaptureTarget, Error, Frame, FullscreenApp, HdrHandling,
    MonitorInfo, PickMode, PickOutcome, Rect, Result, WindowInfo,
};

pub struct WindowsBackend {
    hdr: HdrHandling,
}

impl WindowsBackend {
    pub fn new() -> Self {
        // Without this Windows lies about sizes on scaled displays and every
        // capture would be blurry or cropped. Fails harmlessly if the
        // process already chose (for example through a manifest).
        capture::make_dpi_aware();
        WindowsBackend {
            hdr: HdrHandling::ToneMap,
        }
    }
}

/// True if every pixel is black: a frame that carries nothing to show.
fn is_black(f: &Frame) -> bool {
    f.data
        .as_chunks::<4>()
        .0
        .iter()
        .all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0)
}

/// Windows' own answer to "is an exclusive Direct3D fullscreen app running?".
fn fullscreen_app_now() -> FullscreenApp {
    use windows::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    // SAFETY: no arguments beyond the return value.
    match unsafe { SHQueryUserNotificationState() } {
        Ok(s) if s == QUNS_RUNNING_D3D_FULL_SCREEN => FullscreenApp::Exclusive,
        Ok(s) if s == QUNS_BUSY || s == QUNS_PRESENTATION_MODE => FullscreenApp::Composed,
        _ => FullscreenApp::None,
    }
}

impl WindowsBackend {
    /// If Windows says an exclusive-fullscreen game is running, find out whether it can
    /// actually be seen. Some "exclusive" games are composed by Windows (fullscreen
    /// optimisations) and capture fine; true exclusive ones give a black window and a
    /// desktop with the game missing. Probe the game's own window, and only refuse (with an
    /// explanation) when that comes back unreadable.
    fn check_exclusive(
        &self,
        session: &capture::Session,
        target: Option<&CaptureTarget>,
    ) -> Result<()> {
        if fullscreen_app_now() != FullscreenApp::Exclusive {
            return Ok(());
        }
        let Some((id, rect)) = windows_list::foreground() else {
            return Ok(());
        };
        let affected = match target {
            Some(CaptureTarget::Window { id: wanted }) => *wanted == id,
            Some(CaptureTarget::Screen { monitor: Some(i) }) => monitors::list()
                .iter()
                .any(|m| m.index == *i && m.rect.intersect(&rect).is_some()),
            Some(CaptureTarget::Region { rect: r }) => r.intersect(&rect).is_some(),
            // Every display, or the picker (which freezes every display).
            Some(CaptureTarget::Screen { monitor: None }) | None => true,
            // The headset's picture comes from the compositor, not from a display.
            Some(CaptureTarget::VrEye { .. }) => false,
        };
        if !affected {
            return Ok(());
        }
        match session.grab_window(id, None) {
            Ok(f) if !is_black(&f) => Ok(()),
            _ => Err(Error::ExclusiveFullscreen),
        }
    }

    /// SDR white level to tone-map with, if this display is in HDR mode.
    fn hdr_white(&self, m: &MonitorInfo) -> Option<u32> {
        (m.hdr && self.hdr == HdrHandling::ToneMap).then_some(m.sdr_white_nits)
    }

    fn grab_monitors(
        &self,
        session: &capture::Session,
        chosen: &[&MonitorInfo],
    ) -> Result<Vec<Placed>> {
        chosen
            .iter()
            .map(|m| {
                Ok(Placed {
                    origin: (m.rect.x, m.rect.y),
                    frame: session.grab_monitor(m.handle_id()?, self.hdr_white(m))?,
                })
            })
            .collect()
    }
}

impl Default for WindowsBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn bounds(rects: impl Iterator<Item = Rect>) -> Option<Rect> {
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    let mut any = false;
    for r in rects {
        any = true;
        x0 = x0.min(r.x);
        y0 = y0.min(r.y);
        x1 = x1.max(r.x + r.width as i32);
        y1 = y1.max(r.y + r.height as i32);
    }
    any.then(|| Rect::new(x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
}

impl CaptureBackend for WindowsBackend {
    fn name(&self) -> &'static str {
        "windows (Graphics.Capture)"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            screen: true,
            window: true,
            region: true,
            hdr: true,
            video: true,
            replay: true,
            app_audio: true,
            global_hotkeys: true,
            vr: true,
            notes: vec!["video, audio and webcam are not implemented yet".into()],
            ..Default::default()
        }
    }

    fn capture_still(&mut self, target: &CaptureTarget) -> Result<Frame> {
        let session = capture::Session::new()?;
        self.check_exclusive(&session, Some(target))?;
        match target {
            CaptureTarget::Window { id } => {
                // The window's colours come from whichever display it mostly sits on.
                let white = windows_list::list()
                    .into_iter()
                    .find(|w| w.id == *id)
                    .and_then(|w| {
                        let c = (
                            w.rect.x + w.rect.width as i32 / 2,
                            w.rect.y + w.rect.height as i32 / 2,
                        );
                        monitors::list()
                            .into_iter()
                            .find(|m| Rect::new(c.0, c.1, 1, 1).intersect(&m.rect).is_some())
                    })
                    .and_then(|m| self.hdr_white(&m));
                session.grab_window(*id, white)
            }
            CaptureTarget::Screen { monitor } => {
                let all = monitors::list();
                let chosen: Vec<_> = match monitor {
                    Some(i) => vec![all
                        .iter()
                        .find(|m| m.index == *i)
                        .ok_or_else(|| Error::Backend(format!("no display number {i}")))?],
                    None => all.iter().collect(),
                };
                let region = bounds(chosen.iter().map(|m| m.rect))
                    .ok_or_else(|| Error::Backend("no displays found".into()))?;
                let pieces = self.grab_monitors(&session, &chosen)?;
                compose(&pieces, region)
            }
            CaptureTarget::VrEye { eye } => vr::capture_still(*eye),
            CaptureTarget::Region { rect } => {
                let all = monitors::list();
                let hit: Vec<_> = all
                    .iter()
                    .filter(|m| m.rect.intersect(rect).is_some())
                    .collect();
                if hit.is_empty() {
                    return Err(Error::Backend(
                        "that region is outside every display".into(),
                    ));
                }
                let pieces = self.grab_monitors(&session, &hit)?;
                compose(&pieces, *rect)
            }
        }
    }

    fn pick(&mut self, mode: PickMode) -> Result<PickOutcome> {
        let session = capture::Session::new()?;
        self.check_exclusive(&session, None)?;
        let all = monitors::list();
        // Freeze every display first, so the picker can't appear in what it picks from.
        let mut frozen = Vec::new();
        let mut pieces = Vec::new();
        for m in &all {
            let handle = monitors::handle_for(m.index).ok_or_else(|| {
                Error::Backend("display disappeared while starting the picker".into())
            })?;
            let frame = session.grab_monitor(handle, self.hdr_white(m))?;
            pieces.push(Placed {
                origin: (m.rect.x, m.rect.y),
                frame: frame.clone(),
            });
            frozen.push((m.clone(), frame));
        }
        let picked = overlay::run(&frozen, windows_list::list(), mode);
        // Let the overlay finish disappearing before anything else is captured.
        std::thread::sleep(std::time::Duration::from_millis(120));
        Ok(PickOutcome {
            picked,
            frozen: pieces,
        })
    }

    fn fullscreen_app(&self) -> FullscreenApp {
        fullscreen_app_now()
    }

    fn start_recording(
        &mut self,
        target: &CaptureTarget,
        path: &std::path::Path,
        options: &snapeye_core::recording::RecordOptions,
    ) -> Result<Box<dyn snapeye_core::recording::Recording>> {
        {
            let session = capture::Session::new()?;
            self.check_exclusive(&session, Some(target))?;
        }
        record::start(target, path, options, self.hdr)
    }

    fn start_replay(
        &mut self,
        target: &CaptureTarget,
        options: &snapeye_core::recording::RecordOptions,
        seconds: u32,
    ) -> Result<Box<dyn snapeye_core::replay::ReplayBuffer>> {
        {
            let session = capture::Session::new()?;
            self.check_exclusive(&session, Some(target))?;
        }
        replay::start(target, options, seconds, self.hdr)
    }

    fn cameras(&self) -> Vec<snapeye_core::camera::CameraInfo> {
        camera::list()
    }

    fn audio_apps(&self) -> Vec<snapeye_core::recording::AudioAppInfo> {
        apps::list()
    }

    fn set_hdr_handling(&mut self, handling: HdrHandling) {
        self.hdr = handling;
    }

    fn monitors(&self) -> Vec<MonitorInfo> {
        monitors::list()
    }

    fn vr_status(&self) -> snapeye_core::vr::VrStatus {
        vr::status()
    }

    fn windows(&self) -> Vec<WindowInfo> {
        windows_list::list()
    }
}

/// `MonitorInfo` doesn't carry the OS handle (it is cross-platform), so look
/// it up again by index when it's time to capture.
trait HandleLookup {
    fn handle_id(&self) -> Result<isize>;
}

impl HandleLookup for &MonitorInfo {
    fn handle_id(&self) -> Result<isize> {
        monitors::handle_for(self.index)
            .ok_or_else(|| Error::Backend("display disappeared while capturing".into()))
    }
}
