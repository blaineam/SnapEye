//! The Wayland path, against a mock desktop portal served on a private session bus. The mock
//! speaks the real protocol (request handles, `Response` signals, the GlobalShortcuts session),
//! so this checks SnapEye's side of it exactly. Needs a bus (CI runs it under `dbus-run-session`);
//! skipped without one unless `SNAPEYE_REQUIRE_SESSION` is set.
#![cfg(target_os = "linux")]

use snapeye_core::{CaptureTarget, Rect};
use snapeye_platform::{default_backend, listen_hotkeys, HotkeyWait};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use zbus::{
    blocking::connection::Builder,
    interface,
    message::Header,
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
};

type Opts = HashMap<String, OwnedValue>;

fn request_path(hdr: &Header<'_>, opts: &Opts) -> OwnedObjectPath {
    let sender = hdr
        .sender()
        .unwrap()
        .as_str()
        .trim_start_matches(':')
        .replace('.', "_");
    let token: String = opts["handle_token"].clone().try_into().unwrap();
    OwnedObjectPath::try_from(format!(
        "/org/freedesktop/portal/desktop/request/{sender}/{token}"
    ))
    .unwrap()
}

/// Answer a request shortly after returning its handle, as a real portal does.
fn respond(conn: &zbus::blocking::Connection, path: OwnedObjectPath, code: u32, results: Opts) {
    let conn = conn.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(60));
        conn.emit_signal(
            None::<&str>,
            path.as_ref(),
            "org.freedesktop.portal.Request",
            "Response",
            &(code, results),
        )
        .unwrap();
    });
}

struct Screenshot {
    png: String,
    deny: Arc<AtomicBool>,
    count: std::sync::atomic::AtomicUsize,
    conn: Mutex<Option<zbus::blocking::Connection>>,
}

#[interface(name = "org.freedesktop.portal.Screenshot")]
impl Screenshot {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        2
    }
    fn screenshot(
        &self,
        _parent: String,
        opts: Opts,
        #[zbus(header)] hdr: Header<'_>,
    ) -> OwnedObjectPath {
        let path = request_path(&hdr, &opts);
        let mut results = Opts::new();
        let code = if self.deny.load(Ordering::SeqCst) {
            1
        } else {
            // Real portals hand out a fresh file each call and the backend
            // deletes it after reading, so copy the master image each time.
            let n = self.count.fetch_add(1, Ordering::SeqCst);
            let fresh = format!("{}.{n}.png", self.png);
            std::fs::copy(&self.png, &fresh).unwrap();
            results.insert(
                "uri".into(),
                Value::from(format!("file://{fresh}"))
                    .try_into()
                    .unwrap(),
            );
            0
        };
        respond(
            self.conn.lock().unwrap().as_ref().unwrap(),
            path.clone(),
            code,
            results,
        );
        path
    }
}

struct Shortcuts {
    conn: Mutex<Option<zbus::blocking::Connection>>,
    bound: Mutex<Vec<(String, String)>>,
    session: Arc<Mutex<String>>,
}

#[interface(name = "org.freedesktop.portal.GlobalShortcuts")]
impl Shortcuts {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
    fn create_session(&self, opts: Opts, #[zbus(header)] hdr: Header<'_>) -> OwnedObjectPath {
        let path = request_path(&hdr, &opts);
        let tok: String = opts["session_handle_token"].clone().try_into().unwrap();
        let mut r = Opts::new();
        let handle = format!("/org/freedesktop/portal/desktop/session/test/{tok}");
        *self.session.lock().unwrap() = handle.clone();
        r.insert(
            "session_handle".into(),
            Value::from(handle).try_into().unwrap(),
        );
        respond(
            self.conn.lock().unwrap().as_ref().unwrap(),
            path.clone(),
            0,
            r,
        );
        path
    }
    fn bind_shortcuts(
        &self,
        _session: ObjectPath<'_>,
        shortcuts: Vec<(String, HashMap<String, OwnedValue>)>,
        _parent: String,
        opts: Opts,
        #[zbus(header)] hdr: Header<'_>,
    ) -> OwnedObjectPath {
        let path = request_path(&hdr, &opts);
        for (id, m) in shortcuts {
            let t: String = m["preferred_trigger"].clone().try_into().unwrap();
            self.bound.lock().unwrap().push((id, t));
        }
        respond(
            self.conn.lock().unwrap().as_ref().unwrap(),
            path.clone(),
            0,
            Opts::new(),
        );
        path
    }
}

fn write_png(path: &std::path::Path, w: u32, h: u32) {
    let mut data = Vec::new();
    for _y in 0..h {
        for x in 0..w {
            // Left half red, right half blue.
            data.extend_from_slice(if x < w / 2 {
                &[255, 0, 0]
            } else {
                &[0, 0, 255]
            });
        }
    }
    let file = std::fs::File::create(path).unwrap();
    let mut e = png::Encoder::new(file, w, h);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(&data).unwrap();
}

#[test]
fn wayland_portal_end_to_end() {
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        assert!(
            std::env::var_os("SNAPEYE_REQUIRE_SESSION").is_none(),
            "SNAPEYE_REQUIRE_SESSION is set but there is no D-Bus session bus"
        );
        eprintln!("no session bus: skipped");
        return;
    }
    std::env::set_var("SNAPEYE_SESSION", "wayland");
    std::env::remove_var("DISPLAY"); // no XWayland: the picture alone defines the desktop

    let dir = tempfile::tempdir().unwrap();
    let png_path = dir.path().join("shot.png");
    write_png(&png_path, 200, 100);

    // The portal, on its own connection with the well-known name.
    let portal = Builder::session().unwrap().build().unwrap();
    let deny = Arc::new(AtomicBool::new(false));
    let session = Arc::new(Mutex::new(String::new()));
    let shot = Screenshot {
        png: png_path.display().to_string(),
        deny: deny.clone(),
        count: std::sync::atomic::AtomicUsize::new(0),
        conn: Mutex::new(Some(portal.clone())),
    };
    let keys = Shortcuts {
        conn: Mutex::new(Some(portal.clone())),
        bound: Mutex::new(Vec::new()),
        session: session.clone(),
    };
    portal
        .object_server()
        .at("/org/freedesktop/portal/desktop", shot)
        .unwrap();
    portal
        .object_server()
        .at("/org/freedesktop/portal/desktop", keys)
        .unwrap();
    portal
        .request_name("org.freedesktop.portal.Desktop")
        .unwrap();

    let mut backend = default_backend();
    assert!(backend.name().contains("Wayland"));
    let caps = backend.capabilities();
    assert!(caps.screen && caps.region, "{:?}", caps.notes);
    assert!(caps.global_hotkeys, "the mock offers GlobalShortcuts");
    assert!(!caps.window, "single windows can't be captured on Wayland");

    // The whole desktop is the portal's picture, converted to BGRA.
    let f = backend
        .capture_still(&CaptureTarget::Screen { monitor: None })
        .unwrap();
    assert_eq!((f.width, f.height), (200, 100));
    assert_eq!(&f.data[0..4], &[0, 0, 255, 255], "left half is red (BGRA)");
    let right = (199 * 4) as usize;
    assert_eq!(
        &f.data[right..right + 4],
        &[255, 0, 0, 255],
        "right half is blue"
    );

    // A region cut from it.
    let r = backend
        .capture_still(&CaptureTarget::Region {
            rect: Rect::new(90, 10, 20, 5),
        })
        .unwrap();
    assert_eq!((r.width, r.height), (20, 5));
    assert_eq!(&r.data[0..4], &[0, 0, 255, 255]);
    assert_eq!(&r.data[19 * 4..19 * 4 + 4], &[255, 0, 0, 255]);

    // The user says no in the portal's dialog.
    deny.store(true, Ordering::SeqCst);
    assert!(matches!(
        backend.capture_still(&CaptureTarget::Screen { monitor: None }),
        Err(snapeye_core::Error::PermissionDenied)
    ));
    deny.store(false, Ordering::SeqCst);

    // Windows can't be captured individually here, and say so.
    assert!(backend
        .capture_still(&CaptureTarget::Window { id: 1 })
        .is_err());

    // Global shortcuts through the portal: bound with the right triggers, and presses arrive.
    let listener = listen_hotkeys(&[
        (3, "Ctrl+Shift+4".parse().unwrap()),
        (5, "Ctrl+Shift+5".parse().unwrap()),
    ])
    .unwrap();
    let svc = portal
        .object_server()
        .interface::<_, Shortcuts>("/org/freedesktop/portal/desktop")
        .unwrap();
    assert_eq!(
        *svc.get().bound.lock().unwrap(),
        vec![
            ("snapeye-3".to_string(), "CTRL+SHIFT+4".to_string()),
            ("snapeye-5".to_string(), "CTRL+SHIFT+5".to_string())
        ]
    );
    portal
        .emit_signal(
            None::<&str>,
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.GlobalShortcuts",
            "Activated",
            &(
                ObjectPath::try_from(session.lock().unwrap().clone()).unwrap(),
                "snapeye-5",
                1u64,
                Opts::new(),
            ),
        )
        .unwrap();
    assert_eq!(
        listener.wait(Duration::from_secs(3)),
        HotkeyWait::Pressed(5)
    );
    assert_eq!(
        listener.wait(Duration::from_millis(300)),
        HotkeyWait::Timeout
    );
}
