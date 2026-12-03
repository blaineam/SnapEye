use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{RedrawWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRect, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetWindow, PeekMessageW, RegisterClassExW, SetWindowPos, ShowWindow,
    TranslateMessage, GW_CHILD, MSG, PM_REMOVE, SWP_NOMOVE, SWP_NOZORDER, SW_SHOWNOACTIVATE,
    WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the default handler for every message we do not care about.
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A top-level window whose client area is the editor's space.
pub struct EditorWindow {
    hwnd: HWND,
}

impl EditorWindow {
    /// Create (and show without taking focus) a window with a client area of `width` by `height`.
    pub fn create(title: &str, width: u32, height: u32) -> Result<EditorWindow, String> {
        let class = wide("StudioPluginEditorWindow");
        let title = wide(title);
        // SAFETY: plain Win32 calls with buffers that outlive them.
        unsafe {
            let module = GetModuleHandleW(None).map_err(|e| e.to_string())?;
            // registering twice just fails with "class exists", which is fine
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(proc),
                hInstance: module.into(),
                lpszClassName: PCWSTR(class.as_ptr()),
                ..Default::default()
            });
            let (w, h) = outer_size(width, height);
            let hwnd = CreateWindowExW(
                Default::default(),
                PCWSTR(class.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                100,
                100,
                w,
                h,
                None,
                None,
                Some(module.into()),
                None,
            )
            .map_err(|e| e.to_string())?;
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Ok(EditorWindow { hwnd })
        }
    }

    /// The handle to give a plug-in editor as its parent.
    pub fn handle(&self) -> u64 {
        self.hwnd.0 as usize as u64
    }

    pub fn client_size(&self) -> (u32, u32) {
        let mut r = RECT::default();
        // SAFETY: the window is ours and alive.
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        ((r.right - r.left) as u32, (r.bottom - r.top) as u32)
    }

    /// Size of the first child window (the plug-in's editor view), if it made one.
    pub fn child_size(&self) -> Option<(u32, u32)> {
        // SAFETY: as above.
        unsafe {
            let c = GetWindow(self.hwnd, GW_CHILD).ok()?;
            let mut r = RECT::default();
            GetClientRect(c, &mut r).ok()?;
            Some(((r.right - r.left) as u32, (r.bottom - r.top) as u32))
        }
    }

    /// Change the client area (the plug-in asked for a different size, or the user resized).
    pub fn resize_client(&self, width: u32, height: u32) {
        let (w, h) = outer_size(width, height);
        // SAFETY: as above.
        unsafe {
            let _ = SetWindowPos(self.hwnd, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER);
        }
    }

    /// Ask the window and everything in it to repaint.
    pub fn invalidate(&self) {
        // SAFETY: as above.
        unsafe {
            let _ = RedrawWindow(
                Some(self.hwnd),
                None,
                None,
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
            );
        }
    }

    /// Handle this thread's window messages for `how_long`.
    pub fn pump(&self, how_long: Duration) {
        let end = Instant::now() + how_long;
        while Instant::now() < end {
            // SAFETY: the standard message loop step.
            unsafe {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn outer_size(width: u32, height: u32) -> (i32, i32) {
    let mut r = RECT {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };
    // SAFETY: the rectangle is ours.
    unsafe {
        let _ = AdjustWindowRect(&mut r, WS_OVERLAPPEDWINDOW, false);
    }
    (r.right - r.left, r.bottom - r.top)
}

impl Drop for EditorWindow {
    fn drop(&mut self) {
        // SAFETY: the window is ours.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
