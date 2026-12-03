//! Linux backend. X11 sessions are read directly; Wayland sessions go through the XDG desktop
//! portal (Screenshot, GlobalShortcuts) with `grim` as the fallback on wlroots compositors.

mod pipeline;
mod portal;
mod record;
mod session;
mod x11;
mod x11_hotkeys;
mod x11_overlay;

use crate::pngdec::decode_png;
use session::Session;
use snapeye_core::{
    frame_ops::{compose, Placed},
    hotkey::Hotkey,
    Capabilities, CaptureBackend, CaptureTarget, Error, Frame, MonitorInfo, Rect, Result,
    WindowInfo,
};
use std::sync::mpsc::Receiver;

/// Registered global shortcuts; dropping it releases them.
pub struct Listener {
    pub events: Receiver<u32>,
    on_drop: Option<Box<dyn FnOnce() + Send>>,
}

/// VR eye capture (SteamVR on Linux) is not built yet; Windows has it.
const VR_NOT_YET: &str = "VR eye capture is only available on Windows so far";

impl Listener {
    pub(crate) fn new(events: Receiver<u32>, on_drop: impl FnOnce() + Send + 'static) -> Self {
        Listener {
            events,
            on_drop: Some(Box::new(on_drop)),
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Some(f) = self.on_drop.take() {
            f();
        }
    }
}

/// What to tell a user whose desktop gives programs no way to register global shortcuts.
pub const COMPOSITOR_BINDING_HINT: &str =
    "This desktop does not let programs register global shortcuts. \
Bind these commands to keys in your desktop's keyboard settings instead: \
`snapeye-cli shot` (whole screen), `snapeye-cli shot --region X,Y,W,H` (an area), \
`snapeye-cli shot --window active` (the focused window). Run `snapeye-cli --help` for the rest.";

pub fn listen(bindings: &[(u32, Hotkey)]) -> Result<Listener> {
    match Session::current() {
        Session::X11 => x11_hotkeys::listen(bindings),
        Session::Wayland => portal::listen_shortcuts(bindings).map_err(|e| match e {
            Error::PermissionDenied => e,
            other => Error::Backend(format!("{other}. {COMPOSITOR_BINDING_HINT}")),
        }),
        Session::None => Err(Error::Backend(
            "there is no graphical session to register shortcuts in".into(),
        )),
    }
}

pub struct LinuxBackend {
    session: Session,
    x11: Option<x11::X11>,
}

impl LinuxBackend {
    pub fn new() -> Self {
        let session = Session::current();
        // Under Wayland the X connection (XWayland) is only good for the display layout.
        let x11 = (session != Session::None)
            .then(|| x11::X11::connect().ok())
            .flatten();
        LinuxBackend { session, x11 }
    }

    fn wayland_still(&self) -> Result<Frame> {
        let portal_err = match portal::Portal::connect().and_then(|p| p.screenshot()) {
            Ok(path) => {
                let bytes = std::fs::read(&path)
                    .map_err(|e| Error::Backend(format!("cannot read {}: {e}", path.display())))?;
                let in_temp = path.starts_with(std::env::temp_dir())
                    || std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|d| path.starts_with(d));
                if in_temp {
                    let _ = std::fs::remove_file(&path);
                }
                return decode_png(&bytes);
            }
            Err(Error::PermissionDenied) => return Err(Error::PermissionDenied),
            Err(e) => e,
        };
        // wlroots compositors (Sway, Hyprland, labwc on Raspberry Pi OS...) have no screenshot
        // portal, but `grim` speaks their screen-copy protocol.
        match std::process::Command::new("grim").arg("-").output() {
            Ok(out) if out.status.success() => decode_png(&out.stdout),
            Ok(out) => Err(Error::Backend(format!(
                "grim failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))),
            Err(_) => Err(Error::Backend(format!(
                "{portal_err}; install `grim` for wlroots compositors"
            ))),
        }
    }

    /// The pixels of `rect` (virtual desktop coordinates), black where nothing is.
    fn grab_area(&self, rect: Rect) -> Result<Frame> {
        match self.session {
            Session::X11 => {
                let x = self
                    .x11
                    .as_ref()
                    .ok_or_else(|| Error::Backend("cannot reach the X server".into()))?;
                let piece = x.grab(rect)?;
                let hit = rect
                    .intersect(&x.root_rect)
                    .ok_or_else(|| Error::Backend("that area is outside the screen".into()))?;
                compose(
                    &[Placed {
                        origin: (hit.x, hit.y),
                        frame: piece,
                    }],
                    rect,
                )
            }
            Session::Wayland => self.wayland_area(Some(rect), None),
            Session::None => Err(Error::Backend(
                "there is no graphical session to capture (no DISPLAY or WAYLAND_DISPLAY)".into(),
            )),
        }
    }

    /// Cut `rect` (or display number `monitor`, or the whole desktop) from one portal screenshot.
    /// The portal's picture starts at the desktop's top-left corner; when the display layout is
    /// unknown the picture itself defines the desktop.
    fn wayland_area(&self, rect: Option<Rect>, monitor: Option<u32>) -> Result<Frame> {
        let whole = self.wayland_still()?;
        let desk = self
            .desktop_rect()
            .unwrap_or_else(|| Rect::new(0, 0, whole.width, whole.height));
        let region = match (rect, monitor) {
            (Some(r), _) => r,
            (None, Some(i)) => self
                .monitors()
                .into_iter()
                .find(|m| m.index == i)
                .map(|m| m.rect)
                .ok_or_else(|| Error::Backend(format!("no display number {i}")))?,
            (None, None) => desk,
        };
        compose(
            &[Placed {
                origin: (desk.x, desk.y),
                frame: whole,
            }],
            region,
        )
    }

    fn desktop_rect(&self) -> Option<Rect> {
        let m = self.monitors();
        let x0 = m.iter().map(|m| m.rect.x).min()?;
        let y0 = m.iter().map(|m| m.rect.y).min()?;
        let x1 = m.iter().map(|m| m.rect.x + m.rect.width as i32).max()?;
        let y1 = m.iter().map(|m| m.rect.y + m.rect.height as i32).max()?;
        Some(Rect::new(x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
    }
}

impl Default for LinuxBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl CaptureBackend for LinuxBackend {
    fn name(&self) -> &'static str {
        match self.session {
            Session::X11 => "linux (X11)",
            Session::Wayland => "linux (Wayland, desktop portal)",
            Session::None => "linux (no graphical session)",
        }
    }

    fn capabilities(&self) -> Capabilities {
        let mut notes = Vec::new();
        let mut c = Capabilities::default();
        match self.session {
            Session::X11 => {
                c.screen = self.x11.is_some();
                c.window = c.screen;
                c.region = c.screen;
                c.global_hotkeys = c.screen;
            }
            Session::Wayland => {
                let portal = portal::Portal::connect().ok();
                let has_shot = portal
                    .as_ref()
                    .and_then(|p| p.version("org.freedesktop.portal.Screenshot"))
                    .is_some();
                c.screen = has_shot || which("grim");
                c.region = c.screen;
                c.global_hotkeys = portal
                    .as_ref()
                    .and_then(|p| p.version("org.freedesktop.portal.GlobalShortcuts"))
                    .is_some();
                if !c.screen {
                    notes.push(
                        "no screenshot portal and no `grim`: install xdg-desktop-portal with your desktop's backend".into(),
                    );
                }
                if !c.global_hotkeys {
                    notes.push(COMPOSITOR_BINDING_HINT.into());
                }
                notes.push("Wayland: capturing one window by id is not available; use a region or the whole screen".into());
            }
            Session::None => notes
                .push("no graphical session (neither DISPLAY nor WAYLAND_DISPLAY is set)".into()),
        }
        if self.session != Session::None {
            if record::gst_available() {
                let has = |e: &str| {
                    std::process::Command::new("gst-inspect-1.0")
                        .args(["--exists", e])
                        .status()
                        .is_ok_and(|s| s.success())
                };
                let encoder = has("x264enc")
                    || has("openh264enc")
                    || has("vah264enc")
                    || has("vaapih264enc")
                    || has("v4l2h264enc");
                let source_ok = match self.session {
                    Session::X11 => has("ximagesrc"),
                    _ => has("pipewiresrc") && c.screen,
                };
                c.video = encoder && source_ok;
                if !encoder {
                    notes.push("recording: no H.264 encoder found (install the x264 or OpenH264 GStreamer plugin)".into());
                }
                if !source_ok {
                    notes.push("recording: the GStreamer screen source plugin is missing (ximagesrc / pipewiresrc)".into());
                }
                let sound = has("pulsesrc");
                c.system_audio = c.video && sound;
                c.microphone = c.video && sound;
                c.webcam = c.video
                    && has("compositor")
                    && has("v4l2src")
                    && !record::list_cameras().is_empty();
            } else {
                notes.push(
                    "recording needs GStreamer (gst-launch-1.0); see `snapeye-cli record --help`"
                        .into(),
                );
            }
        }
        c.notes = notes;
        c
    }

    fn capture_still(&mut self, target: &CaptureTarget) -> Result<Frame> {
        let none = || Error::Backend("no displays found".into());
        if self.session == Session::Wayland {
            return match target {
                CaptureTarget::Screen { monitor } => self.wayland_area(None, *monitor),
                CaptureTarget::Region { rect } => self.wayland_area(Some(*rect), None),
                CaptureTarget::Window { .. } => Err(Error::Unsupported(
                    "capturing a single window is only possible in an X11 session; capture a region instead",
                )),
                CaptureTarget::VrEye { .. } => Err(Error::Unsupported(VR_NOT_YET)),
            };
        }
        match target {
            CaptureTarget::Screen { monitor: None } => {
                self.grab_area(self.desktop_rect().ok_or_else(none)?)
            }
            CaptureTarget::Screen { monitor: Some(i) } => {
                let m = self
                    .monitors()
                    .into_iter()
                    .find(|m| m.index == *i)
                    .ok_or_else(|| Error::Backend(format!("no display number {i}")))?;
                self.grab_area(m.rect)
            }
            CaptureTarget::Region { rect } => self.grab_area(*rect),
            CaptureTarget::Window { id } => {
                if self.session != Session::X11 {
                    return Err(Error::Unsupported(
                        "capturing a single window is only possible in an X11 session; capture a region instead",
                    ));
                }
                let w = self
                    .windows()
                    .into_iter()
                    .find(|w| w.id == *id)
                    .ok_or_else(|| Error::Backend("that window has gone away".into()))?;
                self.grab_area(w.rect)
            }
            CaptureTarget::VrEye { .. } => Err(Error::Unsupported(VR_NOT_YET)),
        }
    }

    fn start_recording(
        &mut self,
        target: &CaptureTarget,
        path: &std::path::Path,
        options: &snapeye_core::recording::RecordOptions,
    ) -> Result<Box<dyn snapeye_core::recording::Recording>> {
        let monitors = self.monitors();
        let windows = self.windows();
        record::start(
            &record::Env {
                session: self.session,
                root: self.x11.as_ref().map(|x| x.root_rect),
                monitors: &monitors,
                windows: &windows,
            },
            target,
            path,
            options,
        )
    }

    fn cameras(&self) -> Vec<snapeye_core::camera::CameraInfo> {
        record::list_cameras()
    }

    fn pick(&mut self, mode: snapeye_core::PickMode) -> Result<snapeye_core::PickOutcome> {
        match (&self.x11, self.session) {
            (Some(x), Session::X11) => {
                // Freeze the desktop first so the picker can't appear in what it picks from.
                let frozen = x.grab(x.root_rect)?;
                x11_overlay::pick(x, mode, frozen, x.windows())
            }
            _ => Err(Error::Unsupported(
                "the on-screen picker needs an X11 session; on Wayland give a region with --region",
            )),
        }
    }

    fn monitors(&self) -> Vec<MonitorInfo> {
        match &self.x11 {
            Some(x) => x.monitors(),
            None => Vec::new(),
        }
    }

    fn windows(&self) -> Vec<WindowInfo> {
        match (&self.x11, self.session) {
            (Some(x), Session::X11) => x.windows(),
            _ => Vec::new(),
        }
    }
}

fn which(cmd: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(cmd).is_file()))
}

/// Run `handler` once on Ctrl+C or a terminate signal, so a recording can finish its file.
pub fn install_interrupt(handler: Box<dyn Fn() + Send + Sync>) {
    use signal_hook::{
        consts::signal::{SIGINT, SIGTERM},
        iterator::Signals,
    };
    if let Ok(mut signals) = Signals::new([SIGINT, SIGTERM]) {
        std::thread::spawn(move || {
            if signals.forever().next().is_some() {
                handler();
            }
        });
    }
}

/// True if something on the session bus hosts tray icons (StatusNotifierWatcher).
pub fn tray_available() -> bool {
    use zbus::blocking::{fdo::DBusProxy, Connection};
    let Ok(conn) = Connection::session() else {
        return false;
    };
    let Ok(bus) = DBusProxy::new(&conn) else {
        return false;
    };
    [
        "org.kde.StatusNotifierWatcher",
        "org.freedesktop.StatusNotifierWatcher",
    ]
    .iter()
    .any(|n| {
        zbus::names::BusName::try_from(*n)
            .ok()
            .is_some_and(|n| bus.name_has_owner(n).unwrap_or(false))
    })
}
