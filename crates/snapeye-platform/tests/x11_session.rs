//! Runs against a real X server (Xvfb in CI). Skipped when there is no `DISPLAY`, unless
//! `SNAPEYE_REQUIRE_SESSION` is set, as it is in CI, where a skip would hide a broken backend.
#![cfg(target_os = "linux")]

use snapeye_core::{CaptureTarget, Frame, HdrHandling, PickMode, Picked, Rect};
use snapeye_platform::{default_backend, listen_hotkeys, HotkeyWait};
use std::time::Duration;
use x11rb::{
    connection::Connection,
    protocol::{
        randr::{self, ConnectionExt as _},
        xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, PropMode, WindowClass},
        xtest::ConnectionExt as _,
    },
    wrapper::ConnectionExt as _,
    COPY_DEPTH_FROM_PARENT,
};

fn px(f: &Frame, x: usize, y: usize) -> [u8; 4] {
    let i = y * f.stride + x * 4;
    [f.data[i], f.data[i + 1], f.data[i + 2], f.data[i + 3]]
}

fn keycode(conn: &impl Connection, sym: u32) -> u8 {
    let setup = conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let map = conn
        .get_keyboard_mapping(min, max - min + 1)
        .unwrap()
        .reply()
        .unwrap();
    let per = usize::from(map.keysyms_per_keycode);
    (0..=(max - min))
        .find(|i| map.keysyms[usize::from(*i) * per..][..per][..2].contains(&sym))
        .map(|i| min + i)
        .unwrap_or_else(|| panic!("no key for keysym {sym:#x}"))
}

fn press(conn: &impl Connection, root: u32, codes: &[u8]) {
    for (down, list) in [
        (true, codes.to_vec()),
        (false, codes.iter().rev().copied().collect()),
    ] {
        for c in list {
            conn.xtest_fake_input(if down { 2 } else { 3 }, c, 0, root, 0, 0, 0)
                .unwrap();
        }
    }
    conn.flush().unwrap();
}

#[test]
fn x11_session_end_to_end() {
    if std::env::var_os("DISPLAY").is_none() {
        assert!(
            std::env::var_os("SNAPEYE_REQUIRE_SESSION").is_none(),
            "SNAPEYE_REQUIRE_SESSION is set but there is no DISPLAY"
        );
        eprintln!("no X server: skipped");
        return;
    }
    // Xvfb is an X11 session; make sure a stray WAYLAND_DISPLAY can't redirect the backend.
    std::env::set_var("SNAPEYE_SESSION", "x11");

    let (conn, n) = x11rb::connect(None).unwrap();
    let root = conn.setup().roots[n].root;
    let (w, h) = (
        u32::from(conn.setup().roots[n].width_in_pixels),
        u32::from(conn.setup().roots[n].height_in_pixels),
    );

    // Two displays side by side, the way a real desk looks to RandR 1.5 clients.
    let half = (w / 2) as u16;
    for (i, name) in ["snapeye-left", "snapeye-right"].iter().enumerate() {
        let atom = conn
            .intern_atom(false, name.as_bytes())
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        conn.randr_set_monitor(
            root,
            randr::MonitorInfo {
                name: atom,
                primary: i == 0,
                automatic: false,
                x: half as i16 * i as i16,
                y: 0,
                width: half,
                height: h as u16,
                width_in_millimeters: 500,
                height_in_millimeters: 280,
                outputs: vec![],
            },
        )
        .unwrap()
        .check()
        .unwrap();
    }

    // A red window with a title.
    let win = conn.generate_id().unwrap();
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        win,
        root,
        100,
        100,
        200,
        120,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new().background_pixel(0x00ff_0000),
    )
    .unwrap();
    conn.change_property8(
        PropMode::REPLACE,
        win,
        AtomEnum::WM_NAME,
        AtomEnum::STRING,
        b"snapeye test window",
    )
    .unwrap();
    conn.map_window(win).unwrap();
    conn.get_input_focus().unwrap().reply().unwrap();
    std::thread::sleep(Duration::from_millis(150));

    let mut backend = default_backend();
    backend.set_hdr_handling(HdrHandling::ToneMap);
    assert_eq!(backend.name(), "linux (X11)");
    let caps = backend.capabilities();
    assert!(caps.screen && caps.window && caps.region && caps.global_hotkeys);

    // Displays.
    let monitors = backend.monitors();
    assert_eq!(monitors.len(), 2, "{monitors:?}");
    assert_eq!(monitors[0].rect, Rect::new(0, 0, u32::from(half), h));
    assert_eq!(
        monitors[1].rect,
        Rect::new(i32::from(half), 0, u32::from(half), h)
    );

    // Windows.
    let win_info = backend
        .windows()
        .into_iter()
        .find(|x| x.title == "snapeye test window")
        .expect("the test window is listed");
    assert_eq!(win_info.rect, Rect::new(100, 100, 200, 120));

    // The window alone.
    let f = backend
        .capture_still(&CaptureTarget::Window { id: win_info.id })
        .unwrap();
    assert_eq!((f.width, f.height), (200, 120));
    assert_eq!(px(&f, 0, 0), [0, 0, 255, 255], "BGRA red");
    assert_eq!(px(&f, 199, 119), [0, 0, 255, 255]);

    // A region across the window's corner: black outside, red inside.
    let r = backend
        .capture_still(&CaptureTarget::Region {
            rect: Rect::new(90, 90, 40, 40),
        })
        .unwrap();
    assert_eq!((r.width, r.height), (40, 40));
    assert_eq!(px(&r, 0, 0)[..3], [0, 0, 0]);
    assert_eq!(px(&r, 20, 20), [0, 0, 255, 255]);

    // A region hanging off the right edge is black beyond the screen.
    let edge = backend
        .capture_still(&CaptureTarget::Region {
            rect: Rect::new(w as i32 - 10, 0, 50, 10),
        })
        .unwrap();
    assert_eq!((edge.width, edge.height), (50, 10));
    assert_eq!(px(&edge, 20, 5), [0, 0, 0, 255]);

    // Whole desktop equals each display captured alone.
    let all = backend
        .capture_still(&CaptureTarget::Screen { monitor: None })
        .unwrap();
    assert_eq!((all.width, all.height), (w, h));
    for (i, m) in monitors.iter().enumerate() {
        let one = backend
            .capture_still(&CaptureTarget::Screen {
                monitor: Some(i as u32),
            })
            .unwrap();
        assert_eq!((one.width, one.height), (m.rect.width, m.rect.height));
        let cut = all.crop(m.rect).unwrap();
        assert!(
            one.similarity(&cut, 0) > 0.999,
            "display {i} differs from the desktop"
        );
    }
    assert_eq!(px(&all, 150, 150), [0, 0, 255, 255]);

    // Global hotkeys with real (synthetic) key events.
    let ctrl = keycode(&conn, 0xffe3);
    let shift = keycode(&conn, 0xffe1);
    let four = keycode(&conn, 0x34);
    let hk = "Ctrl+Shift+4".parse().unwrap();
    let listener = listen_hotkeys(&[(7, hk)]).unwrap();
    assert!(
        listen_hotkeys(&[(8, "Ctrl+Shift+4".parse().unwrap())]).is_err(),
        "a second grab of the same keys must be refused"
    );
    press(&conn, root, &[ctrl, shift, four]);
    assert_eq!(
        listener.wait(Duration::from_secs(3)),
        HotkeyWait::Pressed(7)
    );
    // One press, one event.
    assert_eq!(
        listener.wait(Duration::from_millis(400)),
        HotkeyWait::Timeout
    );
    // Other keys do nothing.
    press(&conn, root, &[ctrl, four]);
    assert_eq!(
        listener.wait(Duration::from_millis(400)),
        HotkeyWait::Timeout
    );
    drop(listener);
    // Released: the keys can be grabbed again.
    assert!(listen_hotkeys(&[(9, "Ctrl+Shift+4".parse().unwrap())]).is_ok());

    // The on-screen picker, driven with a real pointer and keyboard.
    let pointer = |kind: u8, detail: u8, x: i16, y: i16| {
        conn.xtest_fake_input(kind, detail, 0, root, x, y, 0)
            .unwrap();
        conn.flush().unwrap();
        std::thread::sleep(Duration::from_millis(60));
    };
    let start_pick = |mode| {
        let t = std::thread::spawn(move || default_backend().pick(mode));
        std::thread::sleep(Duration::from_millis(900)); // the overlay appears
        t
    };

    // Drag a rectangle (right and down, then the other way round).
    let t = start_pick(PickMode::Region);
    pointer(6, 0, 200, 200);
    pointer(4, 1, 200, 200);
    pointer(6, 0, 300, 260);
    pointer(6, 0, 420, 330);
    pointer(5, 1, 420, 330);
    let out = t.join().unwrap().unwrap();
    assert_eq!(out.picked, Picked::Region(Rect::new(200, 200, 220, 130)));
    // What it froze is the desktop as it was, undimmed: the red window is red.
    assert_eq!(
        (out.frozen[0].frame.width, out.frozen[0].frame.height),
        (w, h)
    );
    assert_eq!(px(&out.frozen[0].frame, 150, 150), [0, 0, 255, 255]);
    let t = start_pick(PickMode::Region);
    pointer(6, 0, 500, 400);
    pointer(4, 1, 500, 400);
    pointer(6, 0, 450, 350);
    pointer(5, 1, 450, 350);
    assert_eq!(
        t.join().unwrap().unwrap().picked,
        Picked::Region(Rect::new(450, 350, 50, 50))
    );

    // A click without a drag, and Escape, both cancel.
    let t = start_pick(PickMode::Region);
    pointer(6, 0, 600, 100);
    pointer(4, 1, 600, 100);
    pointer(5, 1, 600, 100);
    assert_eq!(t.join().unwrap().unwrap().picked, Picked::Cancelled);
    let esc = keycode(&conn, 0xff1b);
    let t = start_pick(PickMode::Region);
    press(&conn, root, &[esc]);
    assert_eq!(t.join().unwrap().unwrap().picked, Picked::Cancelled);

    // Point at a window.
    let t = start_pick(PickMode::Window);
    pointer(6, 0, 150, 150);
    pointer(4, 1, 150, 150);
    pointer(5, 1, 150, 150);
    assert_eq!(
        t.join().unwrap().unwrap().picked,
        Picked::Window(win_info.id)
    );
}
