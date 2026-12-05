//! A stand-in for a game: a full-screen Direct3D 11 window with known colour
//! patches, so capture of fullscreen games can be tested.
//!
//!   testgame --mode borderless|exclusive|exclusive-legacy [--hdr] [--animate] [--seconds N]
//!
//! --flash-trigger FILE (with --animate): when FILE appears, 1.5 s later the whole screen turns
//! white for half a second and, at the same moment, a 440 Hz tone plays for a second, so a
//! recording's audio and video can be checked for staying in sync. Delete FILE to re-arm.
//!
//! --animate draws a dark screen with a white bar sweeping left to right at 300 px/s instead
//! of the patches, so video recordings can be checked for motion and timing.
//!
//! --work does a fixed amount of processor work every frame, the way a game runs its logic, and
//! times just that part. If something else on the machine competes for the processor, the same
//! work takes longer: that is the cost to the game, and it does not depend on how the screen is
//! paced. (How fast frames are presented is not a fair measure: the system changes how it
//! presents while a screen recording is running.) --uncapped draws without waiting for the
//! screen. --frame-log FILE writes the frame and work times (after --warmup SECONDS) when the
//! game ends, as one line of `key=value`.
//!
//! borderless        a screen-sized window, flip-model swap chain (what most modern games use)
//! exclusive         flip-model swap chain, then SetFullscreenState(true)
//! exclusive-legacy  bit-blit swap chain, then SetFullscreenState(true): classic exclusive
//!                   fullscreen (run with fullscreen optimisations disabled to keep it that way)
//!
//! Patches along the middle (left to right): 25%, 50% and 100% grey in SDR; in
//! --hdr (scRGB) they are linear 0.5, 1.0 and 4.0. The rest is magenta.

#[cfg(not(windows))]
fn main() {
    eprintln!("testgame only works on Windows");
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
        core::{w, Interface},
        Win32::{
            Foundation::{HMODULE, HWND, LPARAM, LRESULT, RECT, WPARAM},
            Graphics::{
                Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
                Direct3D11::{
                    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11DeviceContext1,
                    ID3D11RenderTargetView, ID3D11Texture2D, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    D3D11_SDK_VERSION,
                },
                Dxgi::{
                    Common::{
                        DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709, DXGI_FORMAT,
                        DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT,
                        DXGI_SAMPLE_DESC,
                    },
                    CreateDXGIFactory1, IDXGIFactory2, IDXGISwapChain1, IDXGISwapChain3,
                    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG_ALLOW_MODE_SWITCH,
                    DXGI_SWAP_CHAIN_FULLSCREEN_DESC, DXGI_SWAP_EFFECT_DISCARD,
                    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
                },
            },
            System::LibraryLoader::GetModuleHandleW,
            UI::{
                HiDpi::{
                    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                },
                WindowsAndMessaging::{
                    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetSystemMetrics,
                    PeekMessageW, PostQuitMessage, RegisterClassExW, TranslateMessage, MSG,
                    PM_REMOVE, SM_CXSCREEN, SM_CYSCREEN, WM_DESTROY, WM_QUIT, WNDCLASSEXW,
                    WS_POPUP, WS_VISIBLE,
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

    fn fail(what: &str, e: impl std::fmt::Display) -> ! {
        eprintln!("testgame: {what}: {e}");
        std::process::exit(1)
    }

    pub fn run() {
        let mode = arg("--mode").unwrap_or_else(|| "borderless".into());
        let hdr = std::env::args().any(|a| a == "--hdr");
        let animate = std::env::args().any(|a| a == "--animate");
        let trigger = arg("--flash-trigger").map(std::path::PathBuf::from);
        let mut armed_at: Option<Instant> = None;
        let mut tone_started = false;
        let seconds: u64 = arg("--seconds").and_then(|s| s.parse().ok()).unwrap_or(60);
        let uncapped = std::env::args().any(|a| a == "--uncapped");
        let frame_log = arg("--frame-log").map(std::path::PathBuf::from);
        let warmup: f64 = arg("--warmup").and_then(|s| s.parse().ok()).unwrap_or(2.0);
        let work = std::env::args().any(|a| a == "--work");
        let mut frame_times_ms: Vec<f64> = Vec::new();
        let mut work_times_ms: Vec<f64> = Vec::new();
        let mut last_frame = Instant::now();

        // SAFETY: the whole body is Win32/D3D calls on this thread with objects we own.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let module = GetModuleHandleW(None).unwrap_or_default();
            let class = w!("SnapEyeTestGame");
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: module.into(),
                lpszClassName: class,
                ..Default::default()
            });
            let hwnd = CreateWindowExW(
                Default::default(),
                class,
                w!("SnapEye Test Game"),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                sw,
                sh,
                None,
                None,
                Some(module.into()),
                None,
            )
            .unwrap_or_else(|e| fail("CreateWindow", e));

            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
                if D3D11CreateDevice(
                    None,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
                .is_ok()
                {
                    break;
                }
            }
            let device = device.unwrap_or_else(|| fail("D3D11CreateDevice", "no device"));
            let context = context.unwrap_or_else(|| fail("D3D11CreateDevice", "no context"));

            let format: DXGI_FORMAT = if hdr {
                DXGI_FORMAT_R16G16B16A16_FLOAT
            } else {
                DXGI_FORMAT_B8G8R8A8_UNORM
            };
            let legacy = mode == "exclusive-legacy";
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: sw as u32,
                Height: sh as u32,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: if legacy { 1 } else { 2 },
                SwapEffect: if legacy {
                    DXGI_SWAP_EFFECT_DISCARD
                } else {
                    DXGI_SWAP_EFFECT_FLIP_DISCARD
                },
                Flags: DXGI_SWAP_CHAIN_FLAG_ALLOW_MODE_SWITCH.0 as u32,
                ..Default::default()
            };
            let fs = DXGI_SWAP_CHAIN_FULLSCREEN_DESC {
                Windowed: true.into(),
                ..Default::default()
            };
            let factory: IDXGIFactory2 =
                CreateDXGIFactory1().unwrap_or_else(|e| fail("CreateDXGIFactory1", e));
            let swap: IDXGISwapChain1 = factory
                .CreateSwapChainForHwnd(&device, hwnd, &desc, Some(&fs), None)
                .unwrap_or_else(|e| fail("CreateSwapChainForHwnd", e));

            if hdr {
                match swap.cast::<IDXGISwapChain3>() {
                    Ok(s3) => {
                        if let Err(e) = s3.SetColorSpace1(DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709) {
                            eprintln!("testgame: SetColorSpace1 failed: {e}");
                        }
                    }
                    Err(e) => eprintln!("testgame: no IDXGISwapChain3: {e}"),
                }
            }
            if mode == "exclusive" || legacy {
                match swap.SetFullscreenState(true, None) {
                    Ok(()) => println!("exclusive fullscreen: entered"),
                    Err(e) => println!("exclusive fullscreen: refused ({e})"),
                }
            }
            let mut state = false.into();
            let _ = swap.GetFullscreenState(Some(&mut state), None);

            let back: ID3D11Texture2D = swap.GetBuffer(0).unwrap_or_else(|e| fail("GetBuffer", e));
            let mut rtv: Option<ID3D11RenderTargetView> = None;
            device
                .CreateRenderTargetView(&back, None, Some(&mut rtv))
                .unwrap_or_else(|e| fail("CreateRenderTargetView", e));
            let rtv = rtv.unwrap_or_else(|| fail("CreateRenderTargetView", "none"));
            let ctx1: ID3D11DeviceContext1 =
                context.cast().unwrap_or_else(|e| fail("DeviceContext1", e));

            let patches: [f32; 3] = if hdr {
                [0.5, 1.0, 4.0]
            } else {
                [0.25, 0.5, 1.0]
            };
            let (w, h) = (sw, sh);
            let patch_rect = |i: i32| RECT {
                left: w * (1 + 3 * i) / 10,
                top: h * 4 / 10,
                right: w * (3 + 3 * i) / 10,
                bottom: h * 6 / 10,
            };

            let start = Instant::now();
            let mut announced = false;
            let mut msg = MSG::default();
            'frames: loop {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        break 'frames;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if start.elapsed() > Duration::from_secs(seconds) {
                    break;
                }
                if let Some(path) = &trigger {
                    if path.exists() {
                        armed_at.get_or_insert_with(Instant::now);
                    } else {
                        armed_at = None;
                        tone_started = false;
                    }
                }
                let work_started = Instant::now();
                if work {
                    // A fixed chain of arithmetic, about a millisecond on a free core.
                    let mut x = 1.0f64;
                    for i in 0..600_000u32 {
                        x = x * 1.000_000_1 + f64::from(i & 7).sqrt();
                    }
                    std::hint::black_box(x);
                }
                if start.elapsed().as_secs_f64() > warmup && work {
                    work_times_ms.push(work_started.elapsed().as_secs_f64() * 1000.0);
                }
                let flashing = armed_at.is_some_and(|t| {
                    let e = t.elapsed().as_secs_f32();
                    (1.5..2.0).contains(&e)
                });
                if flashing {
                    context.ClearRenderTargetView(&rtv, &[1.0, 1.0, 1.0, 1.0]);
                } else if animate {
                    context.ClearRenderTargetView(&rtv, &[0.08, 0.08, 0.08, 1.0]);
                    let span = (w - 120).max(1) as u128;
                    let x = ((start.elapsed().as_millis() * 300 / 1000) % span) as i32;
                    let bar = RECT {
                        left: x,
                        top: 0,
                        right: x + 120,
                        bottom: h,
                    };
                    ctx1.ClearView(&rtv, &[1.0, 1.0, 1.0, 1.0], Some(&[bar]));
                } else {
                    context.ClearRenderTargetView(&rtv, &[1.0, 0.0, 1.0, 1.0]);
                    for (i, v) in patches.iter().enumerate() {
                        ctx1.ClearView(&rtv, &[*v, *v, *v, 1.0], Some(&[patch_rect(i as i32)]));
                    }
                }
                let _ = swap.Present(u32::from(!uncapped), Default::default());
                // The beep starts only once the white frame has been handed to the screen, so a slow
                // machine delays the picture and the sound together instead of the sound running ahead.
                if flashing && !tone_started {
                    tone_started = true;
                    std::thread::spawn(|| {
                        let _ = snapeye_testkit::tone::play(440.0, 1.0);
                    });
                }
                let frame_took = last_frame.elapsed();
                last_frame = Instant::now();
                if start.elapsed().as_secs_f64() > warmup {
                    frame_times_ms.push(frame_took.as_secs_f64() * 1000.0);
                }
                if !announced {
                    announced = true;
                    println!(
                        "ready mode={mode} hdr={hdr} fullscreen={} size={sw}x{sh}",
                        state.as_bool()
                    );
                }
            }
            if mode == "exclusive" || legacy {
                let _ = swap.SetFullscreenState(false, None);
            }
            if let Some(path) = &frame_log {
                let line = match snapeye_core::game::Pacing::from_frame_times_ms(&frame_times_ms) {
                    Some(p) => format!(
                        "frames={} fps={:.2} mean_ms={:.3} p95_ms={:.3} p99_ms={:.3} max_ms={:.3}",
                        p.frames,
                        1000.0 / p.mean_ms,
                        p.mean_ms,
                        p.p95_ms,
                        p.p99_ms,
                        p.max_ms
                    ),
                    None => "frames=0".to_owned(),
                };
                let line = match snapeye_core::game::Pacing::from_frame_times_ms(&work_times_ms) {
                    Some(w) => format!(
                        "{line} work_frames={} work_mean_ms={:.4} work_p95_ms={:.4} work_p99_ms={:.4}",
                        w.frames, w.mean_ms, w.p95_ms, w.p99_ms
                    ),
                    None => line,
                };
                println!("pacing {line}");
                let _ = std::fs::write(path, line);
            }
        }
    }
}
