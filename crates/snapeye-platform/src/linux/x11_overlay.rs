//! The on-screen picker on X11: the desktop as it looked, dimmed, with a rectangle to drag or a
//! window to point at. One override-redirect window covers the screen; the dimmed and the bright
//! picture sit in server-side pixmaps, so following the mouse is two cheap copies.

use super::x11::X11;
use snapeye_core::{
    backend::{PickMode, PickOutcome, Picked},
    frame_ops::Placed,
    Error, Frame, Rect, Result, WindowInfo,
};
use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::{
        xproto::{
            AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CoordMode, CreateGCAux,
            CreateWindowAux, EventMask, GrabMode, ImageFormat, Rectangle, WindowClass,
        },
        Event,
    },
    wrapper::ConnectionExt as _,
    COPY_DEPTH_FROM_PARENT, CURRENT_TIME,
};

/// A selection smaller than this is a click, which cancels (as on every other platform).
const MIN_DRAG: u32 = 4;

fn dim(frame: &Frame) -> Vec<u8> {
    frame
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0] / 2, p[1] / 2, p[2] / 2, 255])
        .collect()
}

/// Upload `data` (BGRA, `w` x `h`) into `drawable` in slices small enough for one request.
fn put_image(
    x: &X11,
    drawable: u32,
    gc: u32,
    data: &[u8],
    w: u32,
    h: u32,
    depth: u8,
) -> Result<()> {
    let max = x.conn.maximum_request_bytes().saturating_sub(64);
    let rows = (max / (w as usize * 4)).clamp(1, h as usize);
    let err = |e: &dyn std::fmt::Display| Error::Backend(format!("picker: {e}"));
    let mut y = 0usize;
    while y < h as usize {
        let n = rows.min(h as usize - y);
        let slice = &data[y * w as usize * 4..(y + n) * w as usize * 4];
        x.conn
            .put_image(
                ImageFormat::Z_PIXMAP,
                drawable,
                gc,
                w as u16,
                n as u16,
                0,
                y as i16,
                0,
                depth,
                slice,
            )
            .map_err(|e| err(&e))?;
        y += n;
    }
    Ok(())
}

pub fn pick(
    x: &X11,
    mode: PickMode,
    frozen: Frame,
    windows: Vec<WindowInfo>,
) -> Result<PickOutcome> {
    let err = |e: &dyn std::fmt::Display| Error::Backend(format!("picker: {e}"));
    let root = x.root;
    let screen = &x.conn.setup().roots[0];
    let (w, h) = (frozen.width, frozen.height);
    let depth = screen.root_depth;

    let win = x.conn.generate_id().map_err(|e| err(&e))?;
    x.conn
        .create_window(
            COPY_DEPTH_FROM_PARENT,
            win,
            root,
            0,
            0,
            w as u16,
            h as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new().override_redirect(1).event_mask(
                EventMask::EXPOSURE
                    | EventMask::BUTTON_PRESS
                    | EventMask::BUTTON_RELEASE
                    | EventMask::POINTER_MOTION
                    | EventMask::KEY_PRESS,
            ),
        )
        .map_err(|e| err(&e))?;
    let name = b"SnapEye picker";
    let _ = x.conn.change_property8(
        x11rb::protocol::xproto::PropMode::REPLACE,
        win,
        AtomEnum::WM_NAME,
        AtomEnum::STRING,
        name,
    );
    let gc = x.conn.generate_id().map_err(|e| err(&e))?;
    x.conn
        .create_gc(
            gc,
            win,
            &CreateGCAux::new().foreground(0x00ff_ffff).line_width(2),
        )
        .map_err(|e| err(&e))?;
    let (bright, dark) = (
        x.conn.generate_id().map_err(|e| err(&e))?,
        x.conn.generate_id().map_err(|e| err(&e))?,
    );
    for p in [bright, dark] {
        x.conn
            .create_pixmap(depth, p, win, w as u16, h as u16)
            .map_err(|e| err(&e))?;
    }
    put_image(x, bright, gc, &frozen.data, w, h, depth)?;
    put_image(x, dark, gc, &dim(&frozen), w, h, depth)?;

    // Crosshair pointer.
    let font = x.conn.generate_id().map_err(|e| err(&e))?;
    let cursor = x.conn.generate_id().map_err(|e| err(&e))?;
    let _ = x.conn.open_font(font, b"cursor");
    let _ = x
        .conn
        .create_glyph_cursor(cursor, font, font, 34, 35, 0, 0, 0, 0xffff, 0xffff, 0xffff);

    x.conn.map_window(win).map_err(|e| err(&e))?;
    x.conn
        .change_window_attributes(win, &ChangeWindowAttributesAux::new().cursor(cursor))
        .map_err(|e| err(&e))?;
    let _ = x.conn.configure_window(
        win,
        &x11rb::protocol::xproto::ConfigureWindowAux::new()
            .stack_mode(x11rb::protocol::xproto::StackMode::ABOVE),
    );
    x.conn
        .grab_pointer(
            false,
            win,
            EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION,
            GrabMode::ASYNC,
            GrabMode::ASYNC,
            0u32,
            cursor,
            CURRENT_TIME,
        )
        .map_err(|e| err(&e))?;
    x.conn
        .grab_keyboard(false, win, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)
        .map_err(|e| err(&e))?;
    x.conn.flush().map_err(|e| err(&e))?;

    // Escape's keycode.
    let setup = x.conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let map = x
        .conn
        .get_keyboard_mapping(min, max - min + 1)
        .map_err(|e| err(&e))?
        .reply()
        .map_err(|e| err(&e))?;
    let per = usize::from(map.keysyms_per_keycode);
    let esc = (0..=(max - min)).find(|i| map.keysyms[usize::from(*i) * per] == 0xff1b);
    let esc = esc.map(|i| min + i);

    let draw = |sel: Option<Rect>| {
        let _ = x
            .conn
            .copy_area(dark, win, gc, 0, 0, 0, 0, w as u16, h as u16);
        if let Some(r) = sel {
            let _ = x.conn.copy_area(
                bright,
                win,
                gc,
                r.x as i16,
                r.y as i16,
                r.x as i16,
                r.y as i16,
                r.width as u16,
                r.height as u16,
            );
            let _ = x.conn.poly_rectangle(
                win,
                gc,
                &[Rectangle {
                    x: r.x as i16,
                    y: r.y as i16,
                    width: r.width as u16,
                    height: r.height as u16,
                }],
            );
        }
        let _ = x.conn.flush();
    };
    let window_at = |px: i32, py: i32| -> Option<&WindowInfo> {
        windows
            .iter()
            .find(|wi| Rect::new(px, py, 1, 1).intersect(&wi.rect).is_some())
    };

    let mut start: Option<(i32, i32)> = None;
    let mut picked = Picked::Cancelled;
    loop {
        let ev = x.conn.wait_for_event().map_err(|e| err(&e))?;
        match ev {
            Event::Expose(_) => draw(None),
            Event::MotionNotify(m) => {
                let (px, py) = (i32::from(m.event_x), i32::from(m.event_y));
                match (mode, start) {
                    (PickMode::Region, Some(s)) => {
                        draw(Rect::from_corners(s, (px, py)).intersect(&Rect::new(0, 0, w, h)))
                    }
                    (PickMode::Window, _) => draw(
                        window_at(px, py).and_then(|wi| wi.rect.intersect(&Rect::new(0, 0, w, h))),
                    ),
                    _ => {}
                }
            }
            Event::ButtonPress(b) if b.detail == 1 => {
                start = Some((i32::from(b.event_x), i32::from(b.event_y)));
            }
            Event::ButtonPress(_) => break, // another button cancels
            Event::ButtonRelease(b) if b.detail == 1 => {
                let end = (i32::from(b.event_x), i32::from(b.event_y));
                match mode {
                    PickMode::Region => {
                        if let Some(s) = start {
                            let r = Rect::from_corners(s, end);
                            if r.width >= MIN_DRAG && r.height >= MIN_DRAG {
                                picked = Picked::Region(r);
                            }
                        }
                    }
                    PickMode::Window => {
                        if let Some(wi) = window_at(end.0, end.1) {
                            picked = Picked::Window(wi.id);
                        }
                    }
                }
                break;
            }
            Event::KeyPress(k) if Some(k.detail) == esc => break,
            _ => {}
        }
    }

    let _ = x.conn.ungrab_pointer(CURRENT_TIME);
    let _ = x.conn.ungrab_keyboard(CURRENT_TIME);
    let _ = x.conn.destroy_window(win);
    for p in [bright, dark] {
        let _ = x.conn.free_pixmap(p);
    }
    let _ = x.conn.free_gc(gc);
    let _ = x.conn.close_font(font);
    let _ = x.conn.free_cursor(cursor);
    let _ = x.conn.flush();
    let _ = (CoordMode::ORIGIN, name);
    Ok(PickOutcome {
        picked,
        frozen: vec![Placed {
            origin: (0, 0),
            frame: frozen,
        }],
    })
}
