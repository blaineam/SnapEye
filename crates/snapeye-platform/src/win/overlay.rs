//! The on-screen picker: a frozen, dimmed copy of every display with the
//! chosen area left bright. Drag for a region, press Space to switch to
//! pointing at a window, Esc to cancel.
//!
//! One topmost window per display, all on this thread. They paint from
//! bitmaps captured before they appeared, so the picker never shows (or
//! captures) itself. The process is per-monitor DPI aware, so every
//! coordinate here is a physical pixel of the virtual desktop.

use snapeye_core::{Frame, MonitorInfo, PickMode, Picked, Rect, WindowInfo};
use std::cell::RefCell;
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Gdi::{
            BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection,
            CreateFontW, CreateSolidBrush, DeleteDC, DeleteObject, EndPaint, FillRect, FrameRect,
            GetDC, GetTextExtentPoint32W, InvalidateRect, ReleaseDC, SelectObject, SetBkMode,
            SetTextColor, SetViewportOrgEx, TextOutW, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
            DIB_RGB_COLORS, HBITMAP, HBRUSH, HDC, HGDIOBJ, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, ReleaseCapture, SetCapture, VK_ESCAPE, VK_SPACE,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
                GetMessageW, KillTimer, LoadCursorW, PostQuitMessage, RegisterClassExW, SetCursor,
                SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, TranslateMessage,
                UnregisterClassW, HWND_TOPMOST, IDC_ARROW, IDC_CROSS, MSG, SWP_NOACTIVATE, SW_SHOW,
                WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR,
                WM_TIMER, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
};

const ACCENT: COLORREF = COLORREF(0x00F1_6663); // indigo, as 0x00BBGGRR
const LABEL_BG: COLORREF = COLORREF(0x0014_100B);
const LABEL_FG: COLORREF = COLORREF(0x00FF_FFFF);
const TIMER_ID: usize = 1;

struct Mon {
    hwnd: HWND,
    rect: Rect,
    orig_dc: HDC,
    dim_dc: HDC,
    orig: HBITMAP,
    dim: HBITMAP,
}

struct State {
    mons: Vec<Mon>,
    mode: PickMode,
    anchor: Option<(i32, i32)>,
    cursor: (i32, i32),
    windows: Vec<WindowInfo>,
    hover: Option<usize>,
    result: Option<Picked>,
    space_down: bool,
    painted: Option<Rect>,
    /// Where the label was last asked to repaint from, so it is wiped when the pointer moves on.
    label_at: (i32, i32),
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: valid out-parameter.
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

fn contains(r: &Rect, p: (i32, i32)) -> bool {
    p.0 >= r.x && p.1 >= r.y && p.0 < r.x + r.width as i32 && p.1 < r.y + r.height as i32
}

fn selection(st: &State) -> Option<Rect> {
    match st.mode {
        PickMode::Region => st
            .anchor
            .map(|a| Rect::from_corners(a, st.cursor))
            .filter(|r| !r.is_empty()),
        PickMode::Window => st.hover.map(|i| st.windows[i].rect),
    }
}

fn inflate(r: Rect, by: i32) -> Rect {
    Rect::new(
        r.x - by,
        r.y - by,
        (r.width as i32 + 2 * by) as u32,
        (r.height as i32 + 2 * by) as u32,
    )
}

/// Ask every display's window to repaint the part of `area` it covers.
fn invalidate(st: &State, area: Rect) {
    for m in &st.mons {
        if let Some(hit) = area.intersect(&m.rect) {
            let r = RECT {
                left: hit.x - m.rect.x,
                top: hit.y - m.rect.y,
                right: hit.x - m.rect.x + hit.width as i32,
                bottom: hit.y - m.rect.y + hit.height as i32,
            };
            // SAFETY: `r` outlives the call; the window is ours.
            unsafe {
                let _ = InvalidateRect(Some(m.hwnd), Some(&r), false);
            }
        }
    }
}

/// Repaint where the selection and its label were and now are.
fn refresh(st: &mut State) {
    let now = selection(st).map(|r| inflate(r, 200));
    let was = st.painted;
    st.painted = now;
    for area in [was, now].into_iter().flatten() {
        invalidate(st, area);
    }
    // The label follows the pointer even with no selection yet.
    // The hint is about 500 px wide at 100% (more when scaled), so the strip is wider than the pill; the old
    // place is wiped too, or a fast move leaves the end of the hint behind.
    let (x, y) = st.cursor;
    let (ox, oy) = st.label_at;
    st.label_at = (x, y);
    invalidate(st, Rect::new(x - 30, y - 30, 1500, 120));
    invalidate(st, Rect::new(ox - 30, oy - 30, 1500, 120));
}

fn update_hover(st: &mut State) {
    st.hover = st.windows.iter().position(|w| contains(&w.rect, st.cursor));
}

fn finish(st: &mut State, picked: Picked) {
    if st.result.is_none() {
        st.result = Some(picked);
        // SAFETY: ends this thread's message loop.
        unsafe { PostQuitMessage(0) };
    }
}

fn poll_keys(st: &mut State) {
    // Polled rather than delivered, so Esc works even if Windows refuses to
    // give the overlay keyboard focus.
    // SAFETY: plain key-state queries.
    let (esc, space) = unsafe {
        (
            GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000 != 0,
            GetAsyncKeyState(VK_SPACE.0 as i32) as u16 & 0x8000 != 0,
        )
    };
    if esc {
        finish(st, Picked::Cancelled);
    }
    if space && !st.space_down {
        st.mode = match st.mode {
            PickMode::Region => PickMode::Window,
            PickMode::Window => PickMode::Region,
        };
        st.anchor = None;
        st.cursor = cursor_pos();
        update_hover(st);
        for i in 0..st.mons.len() {
            let r = st.mons[i].rect;
            invalidate(st, r);
        }
    }
    st.space_down = space;
}

fn paint(hwnd: HWND) {
    STATE.with(|s| {
        let s = s.borrow();
        let Some(st) = s.as_ref() else { return };
        let Some(mon) = st.mons.iter().find(|m| m.hwnd == hwnd) else {
            return;
        };
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: standard paint cycle on our own window; every GDI object
        // created below is released before returning.
        unsafe {
            let hdc = BeginPaint(hwnd, &mut ps);
            let (px, py) = (ps.rcPaint.left, ps.rcPaint.top);
            let (pw, ph) = (ps.rcPaint.right - px, ps.rcPaint.bottom - py);
            if pw > 0 && ph > 0 {
                let buf = CreateCompatibleDC(Some(hdc));
                let bmp = CreateCompatibleBitmap(hdc, pw, ph);
                let old = SelectObject(buf, HGDIOBJ(bmp.0));
                let _ = SetViewportOrgEx(buf, -px, -py, None);

                let _ = BitBlt(buf, px, py, pw, ph, Some(mon.dim_dc), px, py, SRCCOPY);

                if let Some(sel) = selection(st) {
                    let local = Rect::new(
                        sel.x - mon.rect.x,
                        sel.y - mon.rect.y,
                        sel.width,
                        sel.height,
                    );
                    let paint_rect = Rect::new(px, py, pw as u32, ph as u32);
                    if let Some(bright) = local.intersect(&paint_rect) {
                        let _ = BitBlt(
                            buf,
                            bright.x,
                            bright.y,
                            bright.width as i32,
                            bright.height as i32,
                            Some(mon.orig_dc),
                            bright.x,
                            bright.y,
                            SRCCOPY,
                        );
                    }
                    let brush: HBRUSH = CreateSolidBrush(ACCENT);
                    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
                    let thick = (2 * dpi / 96).max(2);
                    for i in 0..thick {
                        let r = RECT {
                            left: local.x - i,
                            top: local.y - i,
                            right: local.x + local.width as i32 + i,
                            bottom: local.y + local.height as i32 + i,
                        };
                        FrameRect(buf, &r, brush);
                    }
                    let _ = DeleteObject(HGDIOBJ(brush.0));
                }

                if contains(&mon.rect, st.cursor) {
                    draw_label(buf, hwnd, st, mon);
                }

                let _ = BitBlt(hdc, px, py, pw, ph, Some(buf), px, py, SRCCOPY);
                SelectObject(buf, old);
                let _ = DeleteObject(HGDIOBJ(bmp.0));
                let _ = DeleteDC(buf);
            }
            let _ = EndPaint(hwnd, &ps);
        }
    });
}

/// A small dark pill by the pointer: the size while dragging, or the window's
/// title when pointing at one.
unsafe fn draw_label(dc: HDC, hwnd: HWND, st: &State, mon: &Mon) {
    let text = match st.mode {
        PickMode::Region => match selection(st) {
            Some(r) => format!("{} \u{d7} {}", r.width, r.height),
            None => "Drag to capture an area. Space for windows, Esc to cancel".to_string(),
        },
        PickMode::Window => match st.hover {
            Some(i) => format!(
                "{}  ({} \u{d7} {})",
                st.windows[i].title, st.windows[i].rect.width, st.windows[i].rect.height
            ),
            None => "Point at a window and click. Space for an area, Esc to cancel".to_string(),
        },
    };
    let wide: Vec<u16> = text.encode_utf16().collect();
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
    let font = unsafe {
        CreateFontW(
            -(15 * dpi / 96),
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
            0,
            w!("Segoe UI"),
        )
    };
    let old = unsafe { SelectObject(dc, HGDIOBJ(font.0)) };
    let mut size = SIZE::default();
    let _ = unsafe { GetTextExtentPoint32W(dc, &wide, &mut size) };
    let pad = 8 * dpi / 96;
    let (lw, lh) = (size.cx + 2 * pad, size.cy + pad);
    let mut x = st.cursor.0 - mon.rect.x + 18 * dpi / 96;
    let mut y = st.cursor.1 - mon.rect.y + 22 * dpi / 96;
    if x + lw > mon.rect.width as i32 {
        x = mon.rect.width as i32 - lw - 4;
    }
    if y + lh > mon.rect.height as i32 {
        y = st.cursor.1 - mon.rect.y - lh - 10;
    }
    let bg = unsafe { CreateSolidBrush(LABEL_BG) };
    let r = RECT {
        left: x.max(0),
        top: y.max(0),
        right: x.max(0) + lw,
        bottom: y.max(0) + lh,
    };
    unsafe {
        FillRect(dc, &r, bg);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, LABEL_FG);
        let _ = TextOutW(dc, r.left + pad, r.top + pad / 2, &wide);
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteObject(HGDIOBJ(bg.0));
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let crosshair = STATE.with(|s| {
                s.borrow()
                    .as_ref()
                    .is_some_and(|st| st.mode == PickMode::Region)
            });
            // SAFETY: loading a stock system cursor.
            unsafe {
                if let Ok(c) = LoadCursorW(None, if crosshair { IDC_CROSS } else { IDC_ARROW }) {
                    SetCursor(Some(c));
                }
            }
            return LRESULT(1);
        }
        WM_LBUTTONDOWN => {
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    if st.mode == PickMode::Region {
                        st.cursor = cursor_pos();
                        st.anchor = Some(st.cursor);
                        // Keep getting mouse messages if the drag crosses onto another display.
                        // SAFETY: capturing the mouse for our own window.
                        unsafe {
                            let _ = SetCapture(hwnd);
                        }
                        refresh(st);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.cursor = cursor_pos();
                    if st.mode == PickMode::Window {
                        update_hover(st);
                    }
                    refresh(st);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.cursor = cursor_pos();
                    // SAFETY: releasing our own capture.
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    match st.mode {
                        PickMode::Region => {
                            if let Some(a) = st.anchor.take() {
                                let r = Rect::from_corners(a, st.cursor);
                                // A click without a drag isn't a selection.
                                if r.width >= 2 && r.height >= 2 {
                                    finish(st, Picked::Region(r));
                                } else {
                                    refresh(st);
                                }
                            }
                        }
                        PickMode::Window => {
                            update_hover(st);
                            if let Some(i) = st.hover {
                                let id = st.windows[i].id;
                                finish(st, Picked::Window(id));
                            }
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_TIMER => {
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    poll_keys(st);
                }
            });
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: default handling for everything we don't care about.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn make_bitmap(screen: HDC, frame: &Frame, dim: bool) -> (HDC, HBITMAP) {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: frame.width as i32,
            biHeight: -(frame.height as i32), // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: `info` describes a 32-bit top-down DIB; `bits` receives its pixels.
    unsafe {
        let bmp = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            .expect("CreateDIBSection");
        let len = frame.stride * frame.height as usize;
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, len);
        if dim {
            for (d, s) in dst.iter_mut().zip(&frame.data) {
                *d = (u32::from(*s) * 42 / 100) as u8;
            }
        } else {
            dst.copy_from_slice(&frame.data[..len]);
        }
        let dc = CreateCompatibleDC(Some(screen));
        SelectObject(dc, HGDIOBJ(bmp.0));
        (dc, bmp)
    }
}

/// Show the picker over `frozen` (one captured frame per display) and wait
/// for an answer.
pub fn run(frozen: &[(MonitorInfo, Frame)], windows: Vec<WindowInfo>, mode: PickMode) -> Picked {
    // SAFETY: Win32 window management on this thread; everything created here
    // is destroyed before returning.
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        let class = w!("SnapEyePicker");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: module.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);

        let screen = GetDC(None);
        let mut mons = Vec::new();
        for (info, frame) in frozen {
            let (orig_dc, orig) = make_bitmap(screen, frame, false);
            let (dim_dc, dim) = make_bitmap(screen, frame, true);
            let r = info.rect;
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class,
                PCWSTR::null(),
                WS_POPUP,
                r.x,
                r.y,
                r.width as i32,
                r.height as i32,
                None,
                None,
                Some(module.into()),
                None,
            )
            .expect("CreateWindowExW");
            // Pin the exact physical rectangle: windows created on a display with a
            // different scale from where they started can come out resized.
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                r.x,
                r.y,
                r.width as i32,
                r.height as i32,
                SWP_NOACTIVATE,
            );
            mons.push(Mon {
                hwnd,
                rect: r,
                orig_dc,
                dim_dc,
                orig,
                dim,
            });
        }
        ReleaseDC(None, screen);

        let cursor = cursor_pos();
        let mut st = State {
            mons,
            mode,
            anchor: None,
            cursor,
            windows,
            hover: None,
            result: None,
            space_down: GetAsyncKeyState(VK_SPACE.0 as i32) as u16 & 0x8000 != 0,
            painted: None,
            label_at: (0, 0),
        };
        update_hover(&mut st);
        let first = st
            .mons
            .iter()
            .find(|m| contains(&m.rect, cursor))
            .or(st.mons.first())
            .map(|m| m.hwnd);
        let hwnds: Vec<HWND> = st.mons.iter().map(|m| m.hwnd).collect();
        STATE.with(|s| *s.borrow_mut() = Some(st));

        for h in &hwnds {
            let _ = ShowWindow(*h, SW_SHOW);
        }
        if let Some(h) = first {
            let _ = SetForegroundWindow(h);
            SetTimer(Some(h), TIMER_ID, 16, None);
        }
        // For automated tests: say when the overlay is up, so they don't have to guess how long
        // freezing the desktop takes on a slow machine.
        if let Ok(path) = std::env::var("SNAPEYE_PICK_READY_FILE") {
            let _ = std::fs::write(path, "ready");
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let st = STATE.with(|s| s.borrow_mut().take()).expect("picker state");
        if let Some(h) = first {
            let _ = KillTimer(Some(h), TIMER_ID);
        }
        for m in &st.mons {
            let _ = DestroyWindow(m.hwnd);
            let _ = DeleteDC(m.orig_dc);
            let _ = DeleteDC(m.dim_dc);
            let _ = DeleteObject(HGDIOBJ(m.orig.0));
            let _ = DeleteObject(HGDIOBJ(m.dim.0));
        }
        let _ = UnregisterClassW(class, Some(module.into()));
        st.result.unwrap_or(Picked::Cancelled)
    }
}
