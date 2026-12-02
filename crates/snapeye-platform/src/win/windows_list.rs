use snapeye_core::{Rect, WindowInfo};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowTextW, IsIconic,
    IsWindowVisible, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
};

unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the `&mut Vec<WindowInfo>` from `list` below.
    let out = unsafe { &mut *(data.0 as *mut Vec<WindowInfo>) };
    if let Some(info) = describe(hwnd) {
        out.push(info);
    }
    true.into()
}

fn describe(hwnd: HWND) -> Option<WindowInfo> {
    // SAFETY: plain Win32 queries on a handle EnumWindows just gave us.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
            return None;
        }
        // Windows on other virtual desktops and hidden UWP shells are
        // "visible" but cloaked.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return None;
        }
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(hwnd, &mut buf) as usize;
        if n == 0 {
            return None;
        }
        let mut r = RECT::default();
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut _ as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
        .ok()?;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return None;
        }
        Some(WindowInfo {
            id: hwnd.0 as usize as u64,
            title: String::from_utf16_lossy(&buf[..n]),
            rect: Rect::new(r.left, r.top, w as u32, h as u32),
            active: GetForegroundWindow() == hwnd,
        })
    }
}

pub fn list() -> Vec<WindowInfo> {
    let mut out: Vec<WindowInfo> = Vec::new();
    // SAFETY: the callback only touches `out` while this call runs.
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// The window with keyboard focus and where it is, whether or not it is a
/// normal listed window (an exclusive-fullscreen game may not be).
pub fn foreground() -> Option<(u64, Rect)> {
    // SAFETY: plain queries.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        (w > 0 && h > 0).then(|| {
            (
                hwnd.0 as usize as u64,
                Rect::new(r.left, r.top, w as u32, h as u32),
            )
        })
    }
}
