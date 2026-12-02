//! A plain window with a known title and rectangle, for testing window picking.
//!
//!   testwindow --title T --x X --y Y --w W --h H [--seconds N]

#[cfg(not(windows))]
fn main() {
    eprintln!("testwindow only works on Windows");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    win::run();
}

#[cfg(windows)]
mod win {
    use std::time::{Duration, Instant};
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM},
            Graphics::Gdi::CreateSolidBrush,
            System::LibraryLoader::GetModuleHandleW,
            UI::{
                HiDpi::{
                    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                },
                WindowsAndMessaging::{
                    CreateWindowExW, DefWindowProcW, DispatchMessageW, PeekMessageW,
                    PostQuitMessage, RegisterClassExW, TranslateMessage, MSG, PM_REMOVE,
                    WM_DESTROY, WM_QUIT, WNDCLASSEXW, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW,
                    WS_VISIBLE,
                },
            },
        },
    };

    unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if m == WM_DESTROY {
            // SAFETY: ends the loop.
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        // SAFETY: default handling.
        unsafe { DefWindowProcW(h, m, w, l) }
    }

    fn arg(name: &str) -> Option<String> {
        let a: Vec<String> = std::env::args().collect();
        a.iter()
            .position(|x| x == name)
            .and_then(|i| a.get(i + 1).cloned())
    }

    fn num(name: &str, default: i32) -> i32 {
        arg(name).and_then(|s| s.parse().ok()).unwrap_or(default)
    }

    pub fn run() {
        let title: Vec<u16> = arg("--title")
            .unwrap_or_else(|| "SnapEye Test Window".into())
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let seconds = num("--seconds", 120) as u64;
        // SAFETY: Win32 window creation and a message loop on this thread.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let module = GetModuleHandleW(None).unwrap_or_default();
            let class: Vec<u16> = "SnapEyeTestWindow\0".encode_utf16().collect();
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: module.into(),
                lpszClassName: PCWSTR(class.as_ptr()),
                hbrBackground: CreateSolidBrush(COLORREF(0x0088_4A5B)),
                ..Default::default()
            });
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST,
                PCWSTR(class.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                num("--x", 200),
                num("--y", 200),
                num("--w", 500),
                num("--h", 350),
                None,
                None,
                Some(module.into()),
                None,
            );
            if let Err(e) = hwnd {
                eprintln!("testwindow: CreateWindow failed: {e}");
                std::process::exit(1);
            }
            println!("ready");
            let start = Instant::now();
            let mut msg = MSG::default();
            'run: loop {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        break 'run;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if start.elapsed() > Duration::from_secs(seconds) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}
