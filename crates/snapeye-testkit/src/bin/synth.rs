//! Synthetic mouse and keyboard input for CI, in physical pixels (this process
//! is per-monitor DPI aware, like SnapEye itself, so coordinates line up).
//!
//!   synth move X Y
//!   synth drag X1 Y1 X2 Y2 [hold]    press at 1, move in steps to 2, release unless `hold`
//!   synth click X Y
//!   synth down | synth up            left button at the current position
//!   synth key esc|space|ctrl+shift+4

#[cfg(not(windows))]
fn main() {
    eprintln!("synth only works on Windows");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    win::run();
}

#[cfg(windows)]
mod win {
    use snapeye_platform::keys;
    use std::{thread::sleep, time::Duration};
    use windows::Win32::UI::{
        HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
        Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
            MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT, VIRTUAL_KEY,
        },
        WindowsAndMessaging::SetCursorPos,
    };

    fn button(flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS) {
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        };
        // SAFETY: one well-formed INPUT.
        unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    }

    fn key(vk: u32, up: bool) {
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk as u16),
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        Default::default()
                    },
                    ..Default::default()
                },
            },
        };
        // SAFETY: one well-formed INPUT.
        unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    }

    fn mv(x: i32, y: i32) {
        // SAFETY: plain call.
        unsafe {
            let _ = SetCursorPos(x, y);
        }
    }

    fn num(args: &[String], i: usize) -> i32 {
        args.get(i).and_then(|s| s.parse().ok()).unwrap_or_else(|| {
            eprintln!("synth: expected a number at argument {i}");
            std::process::exit(2)
        })
    }

    pub fn run() {
        // SAFETY: no pointers.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let args: Vec<String> = std::env::args().skip(1).collect();
        match args.first().map(String::as_str) {
            Some("move") => mv(num(&args, 1), num(&args, 2)),
            Some("down") => button(MOUSEEVENTF_LEFTDOWN),
            Some("up") => button(MOUSEEVENTF_LEFTUP),
            Some("click") => {
                mv(num(&args, 1), num(&args, 2));
                sleep(Duration::from_millis(120));
                button(MOUSEEVENTF_LEFTDOWN);
                sleep(Duration::from_millis(60));
                button(MOUSEEVENTF_LEFTUP);
            }
            Some("drag") => {
                let (x1, y1, x2, y2) = (num(&args, 1), num(&args, 2), num(&args, 3), num(&args, 4));
                mv(x1, y1);
                sleep(Duration::from_millis(150));
                button(MOUSEEVENTF_LEFTDOWN);
                sleep(Duration::from_millis(100));
                let steps = 24;
                for i in 1..=steps {
                    mv(x1 + (x2 - x1) * i / steps, y1 + (y2 - y1) * i / steps);
                    sleep(Duration::from_millis(15));
                }
                sleep(Duration::from_millis(150));
                if args.get(5).map(String::as_str) != Some("hold") {
                    button(MOUSEEVENTF_LEFTUP);
                }
            }
            Some("key") => {
                let spec = args.get(1).cloned().unwrap_or_default().to_uppercase();
                let mut codes = Vec::new();
                for part in spec.split('+') {
                    let vk = match part {
                        "CTRL" => Some(0x11),
                        "SHIFT" => Some(0x10),
                        "ALT" => Some(0x12),
                        other => keys::virtual_key(other),
                    };
                    match vk {
                        Some(v) => codes.push(v),
                        None => {
                            eprintln!("synth: unknown key {part}");
                            std::process::exit(2);
                        }
                    }
                }
                for &c in &codes {
                    key(c, false);
                    sleep(Duration::from_millis(40));
                }
                sleep(Duration::from_millis(120)); // long enough for a 16 ms poll to see it
                for &c in codes.iter().rev() {
                    key(c, true);
                    sleep(Duration::from_millis(40));
                }
            }
            _ => {
                eprintln!("usage: synth move X Y | down | up | click X Y | drag X1 Y1 X2 Y2 [hold] | key esc|space|ctrl+shift+4");
                std::process::exit(2);
            }
        }
    }
}
