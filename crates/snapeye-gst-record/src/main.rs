//! `snapeye-gst-record <gst-launch description…>`: like `gst-launch-1.0 -e`, but a stop always
//! finishes the file.
//!
//! `gst-launch -e` asks the pipeline for end of stream and waits. A live PipeWire source on a desktop
//! that is not changing sends nothing, so it never answers, and the recording never finishes. This
//! helper sends the same request on SIGINT, and if the pipeline has not finished a moment later
//! it pushes end of stream out of the element named `pw` (the PipeWire source) itself, so the
//! encoder and the muxer see it and write the index. It exits 0 once the end of stream arrived, and 1
//! (saying why) when it did not within the cap.
//!
//! It also repeats frames: a portal screen source sends one frame and then nothing while the desktop is
//! still. When the description has an appsink named `cap` and an appsrc named `feed`, the last frame is
//! passed on again every 33 ms until a new one comes (`start_repeater`).
//!
//! GStreamer is loaded at run time (`dlopen`), the same libraries `gst-launch-1.0` uses, so building
//! this needs no GStreamer development files. Standard input is not read: the cleaned microphone
//! arrives there.

#[cfg(unix)]
mod app {
    use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    static STOP: AtomicBool = AtomicBool::new(false);
    static DEBUG: AtomicBool = AtomicBool::new(false);

    extern "C" fn on_signal(_: c_int) {
        STOP.store(true, Ordering::SeqCst);
    }

    const STATE_NULL: c_uint = 1;
    const STATE_PLAYING: c_uint = 4;
    const MSG_EOS: c_uint = 1;
    const MSG_ERROR: c_uint = 2;
    const SECOND: u64 = 1_000_000_000;
    /// How long after the request the pipeline gets to finish before the source is told directly.
    const NUDGE_AFTER: Duration = Duration::from_millis(500);
    /// How long after the request the whole thing may take.
    const CAP: Duration = Duration::from_millis(2500);

    #[repr(C)]
    struct GError {
        domain: u32,
        code: c_int,
        message: *const c_char,
    }

    struct Gst {
        handle: *mut c_void,
    }

    macro_rules! sym {
        ($g:expr, $name:literal, $ty:ty) => {{
            let n = CString::new($name).unwrap();
            // SAFETY: looking up a symbol in a library we loaded.
            let p = unsafe { libc::dlsym($g.handle, n.as_ptr()) };
            if p.is_null() {
                return Err(format!("GStreamer has no {}", $name));
            }
            // SAFETY: the symbol has the signature given at the call site.
            unsafe { std::mem::transmute::<*mut c_void, $ty>(p) }
        }};
    }

    impl Gst {
        fn load() -> Result<Gst, String> {
            Gst::open(&[
                "libgstreamer-1.0.so.0",
                "libgstreamer-1.0.0.dylib",
                "/opt/homebrew/lib/libgstreamer-1.0.0.dylib",
                "/usr/local/lib/libgstreamer-1.0.0.dylib",
            ])
            .ok_or_else(|| "cannot load libgstreamer-1.0 (is GStreamer installed?)".to_string())
        }

        fn load_app() -> Result<Gst, String> {
            Gst::open(&[
                "libgstapp-1.0.so.0",
                "libgstapp-1.0.0.dylib",
                "/opt/homebrew/lib/libgstapp-1.0.0.dylib",
                "/usr/local/lib/libgstapp-1.0.0.dylib",
            ])
            .ok_or_else(|| "cannot load libgstapp-1.0".to_string())
        }

        fn open(names: &[&str]) -> Option<Gst> {
            for n in names {
                let c = CString::new(*n).unwrap();
                // SAFETY: loading a shared library by name.
                let h = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) };
                if !h.is_null() {
                    return Some(Gst { handle: h });
                }
            }
            None
        }
    }

    /// The tick of the repeat: 30 frames a second (the recording's own rate is applied after it).
    const REPEAT_EVERY: Duration = Duration::from_millis(33);

    /// A portal screen source only sends a frame when the desktop changes, and its frame rate is
    /// variable, so nothing downstream can fill the quiet. When the description has an appsink
    /// named `cap` and an appsrc named `feed`, this passes every frame on at once and, when no new
    /// one came within a tick, passes the last one again. Each is a new buffer sharing the frame's
    /// memory and without a time, so the appsrc stamps it with the pipeline's clock.
    fn start_repeater(g: &Gst, pipeline: *mut c_void) -> Result<(), String> {
        type ByName = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;
        let by_name = sym!(g, "gst_bin_get_by_name", ByName);
        let cap_name = CString::new("cap").unwrap();
        let feed_name = CString::new("feed").unwrap();
        // SAFETY: looking elements up in a pipeline that lives until the process exits.
        let (cap, feed) = unsafe {
            (
                by_name(pipeline, cap_name.as_ptr()),
                by_name(pipeline, feed_name.as_ptr()),
            )
        };
        if cap.is_null() || feed.is_null() {
            return Ok(());
        }
        let app = Gst::load_app()?;
        type Pull = unsafe extern "C" fn(*mut c_void, u64) -> *mut c_void;
        type SampleGet = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
        type Unref = unsafe extern "C" fn(*mut c_void);
        type MemRange = unsafe extern "C" fn(*mut c_void, c_uint, c_int) -> *mut c_void;
        type NewBuf = unsafe extern "C" fn() -> *mut c_void;
        type Append = unsafe extern "C" fn(*mut c_void, *mut c_void);
        type SetCaps = unsafe extern "C" fn(*mut c_void, *mut c_void);
        type Push = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
        type Eos = unsafe extern "C" fn(*mut c_void) -> c_int;
        type NewEos = unsafe extern "C" fn() -> *mut c_void;
        type SendEvent = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
        let new_eos = sym!(g, "gst_event_new_eos", NewEos);
        let send_event = sym!(g, "gst_element_send_event", SendEvent);
        let pull = sym!(app, "gst_app_sink_try_pull_sample", Pull);
        let set_caps = sym!(app, "gst_app_src_set_caps", SetCaps);
        let push = sym!(app, "gst_app_src_push_buffer", Push);
        let end = sym!(app, "gst_app_src_end_of_stream", Eos);
        let sample_buffer = sym!(g, "gst_sample_get_buffer", SampleGet);
        let sample_caps = sym!(g, "gst_sample_get_caps", SampleGet);
        let sample_unref = sym!(g, "gst_mini_object_unref", Unref);
        let mem_range = sym!(g, "gst_buffer_get_memory_range", MemRange);
        let new_buf = sym!(g, "gst_buffer_new", NewBuf);
        let append = sym!(g, "gst_buffer_append_memory", Append);
        let (cap, feed) = (cap as usize, feed as usize);
        std::thread::spawn(move || {
            let (cap, feed) = (cap as *mut c_void, feed as *mut c_void);
            let mut last: *mut c_void = std::ptr::null_mut();
            let mut have_caps = false;
            let mut next = Instant::now() + REPEAT_EVERY;
            // SAFETY: the elements live until the process exits; samples are released as soon as
            // they are replaced, and a pushed buffer belongs to the appsrc.
            unsafe {
                loop {
                    if STOP.load(Ordering::SeqCst) {
                        // The encoder side ends here, and the capture side is ended at its sink,
                        // so a screen source that never answers cannot hold the recording open.
                        end(feed);
                        send_event(cap, new_eos());
                        return;
                    }
                    let wait = next.saturating_duration_since(Instant::now());
                    let got = pull(cap, wait.as_nanos() as u64);
                    if !got.is_null() {
                        if !last.is_null() {
                            sample_unref(last);
                        }
                        last = got;
                        if DEBUG.load(Ordering::Relaxed) {
                            eprintln!("repeater: a frame from the screen source");
                        }
                        if !have_caps {
                            let c = sample_caps(last);
                            if !c.is_null() {
                                set_caps(feed, c);
                                have_caps = true;
                            }
                        }
                    } else if last.is_null() || Instant::now() < next {
                        continue;
                    }
                    if last.is_null() || !have_caps {
                        continue;
                    }
                    let src = sample_buffer(last);
                    let mem = mem_range(src, 0, -1);
                    if mem.is_null() {
                        continue;
                    }
                    let b = new_buf();
                    append(b, mem);
                    let flow = push(feed, b);
                    if flow != 0 {
                        // Flushing or end of stream: the pipeline is finishing.
                        end(feed);
                        return;
                    }
                    next = Instant::now() + REPEAT_EVERY;
                }
            }
        });
        Ok(())
    }

    pub fn main() -> i32 {
        match run() {
            Ok(code) => code,
            Err(e) => {
                eprintln!("snapeye-gst-record: {e}");
                1
            }
        }
    }

    fn run() -> Result<i32, String> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.is_empty() {
            return Err("usage: snapeye-gst-record <gst-launch pipeline description>".into());
        }
        let g = Gst::load()?;
        type Init = unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char);
        type ParseV = unsafe extern "C" fn(*mut *mut c_char, *mut *mut GError) -> *mut c_void;
        type SetState = unsafe extern "C" fn(*mut c_void, c_uint) -> c_uint;
        type GetBus = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
        type NewEos = unsafe extern "C" fn() -> *mut c_void;
        type SendEvent = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
        type Pop = unsafe extern "C" fn(*mut c_void, u64, c_uint) -> *mut c_void;
        type ParseError = unsafe extern "C" fn(*mut c_void, *mut *mut GError, *mut *mut c_char);
        type Unref = unsafe extern "C" fn(*mut c_void);
        type ByName = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;
        type StaticPad = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;
        type PushEvent = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;

        let gst_init = sym!(g, "gst_init", Init);
        let parse_v = sym!(g, "gst_parse_launchv", ParseV);
        let set_state = sym!(g, "gst_element_set_state", SetState);
        let get_bus = sym!(g, "gst_element_get_bus", GetBus);
        let new_eos = sym!(g, "gst_event_new_eos", NewEos);
        let send_event = sym!(g, "gst_element_send_event", SendEvent);
        let pop = sym!(g, "gst_bus_timed_pop_filtered", Pop);
        let parse_error = sym!(g, "gst_message_parse_error", ParseError);
        let unref = sym!(g, "gst_mini_object_unref", Unref);
        let by_name = sym!(g, "gst_bin_get_by_name", ByName);
        let static_pad = sym!(g, "gst_element_get_static_pad", StaticPad);
        let push_event = sym!(g, "gst_pad_push_event", PushEvent);
        type ObtainClock = unsafe extern "C" fn() -> *mut c_void;
        type UseClock = unsafe extern "C" fn(*mut c_void, *mut c_void);
        let system_clock = sym!(g, "gst_system_clock_obtain", ObtainClock);
        let use_clock = sym!(g, "gst_pipeline_use_clock", UseClock);

        // SAFETY: plain GStreamer C calls on objects this function owns for its whole run.
        unsafe {
            gst_init(std::ptr::null_mut(), std::ptr::null_mut());
            let cargs: Vec<CString> = args
                .iter()
                .map(|a| {
                    CString::new(a.as_str()).map_err(|_| "a NUL in the description".to_string())
                })
                .collect::<Result<_, _>>()?;
            let mut argv: Vec<*mut c_char> =
                cargs.iter().map(|c| c.as_ptr() as *mut c_char).collect();
            argv.push(std::ptr::null_mut());
            let mut err: *mut GError = std::ptr::null_mut();
            let pipeline = parse_v(argv.as_mut_ptr(), &mut err);
            if pipeline.is_null() {
                let msg = if err.is_null() {
                    "unknown error".to_string()
                } else {
                    CStr::from_ptr((*err).message)
                        .to_string_lossy()
                        .into_owned()
                };
                return Err(format!("could not build the pipeline: {msg}"));
            }
            // Always time the recording by the system clock. A source that provides a clock (the
            // PipeWire stream's, a sound card's) can be far ahead of it on its first reading, and
            // the first frame would then be stamped many seconds in: the file would start late and
            // `videorate` would fill the gap with copies of the first frame.
            use_clock(pipeline, system_clock());
            let bus = get_bus(pipeline);

            libc::signal(libc::SIGINT, on_signal as *const () as usize);
            libc::signal(libc::SIGTERM, on_signal as *const () as usize);
            set_state(pipeline, STATE_PLAYING);
            DEBUG.store(
                std::env::var_os("SNAPEYE_DEBUG_PIPELINE").is_some(),
                Ordering::Relaxed,
            );
            start_repeater(&g, pipeline)?;

            let tick = SECOND / 10;
            let mut stop_at: Option<Instant> = None;
            let mut nudged = false;
            let code = loop {
                let emsg = pop(bus, 0, MSG_ERROR);
                if !emsg.is_null() {
                    let mut e: *mut GError = std::ptr::null_mut();
                    let mut dbg: *mut c_char = std::ptr::null_mut();
                    parse_error(emsg, &mut e, &mut dbg);
                    let text = if e.is_null() {
                        "unknown".to_string()
                    } else {
                        CStr::from_ptr((*e).message).to_string_lossy().into_owned()
                    };
                    eprintln!("ERROR: {text}");
                    unref(emsg);
                    break 1;
                }
                let msg = pop(bus, tick, MSG_EOS);
                if !msg.is_null() {
                    unref(msg);
                    break 0;
                }
                if STOP.load(Ordering::SeqCst) && stop_at.is_none() {
                    stop_at = Some(Instant::now());
                    // Asking the pipeline can block on a source that is stuck, so it is asked
                    // from a side thread and this loop keeps its own clock.
                    let p = pipeline as usize;
                    std::thread::spawn(move || {
                        // The pipeline lives until the process exits.
                        send_event(p as *mut c_void, new_eos());
                    });
                    eprintln!("stop requested; asked the pipeline to finish");
                }
                if let Some(t) = stop_at {
                    let waited = t.elapsed();
                    if waited >= NUDGE_AFTER && !nudged {
                        nudged = true;
                        eprintln!(
                            "the pipeline had not finished after {} ms; ending the screen source's stream",
                            waited.as_millis()
                        );
                        let p = pipeline as usize;
                        std::thread::spawn(move || {
                            // The element and its pad are only read.
                            {
                                let name = CString::new("pw").unwrap();
                                let src = by_name(p as *mut c_void, name.as_ptr());
                                if src.is_null() {
                                    eprintln!("there is no element named pw");
                                    return;
                                }
                                let pad_name = CString::new("src").unwrap();
                                let pad = static_pad(src, pad_name.as_ptr());
                                if pad.is_null() {
                                    eprintln!("the element pw has no src pad");
                                    return;
                                }
                                let sent = push_event(pad, new_eos());
                                eprintln!("end of stream pushed out of pw (accepted: {sent})");
                            }
                        });
                    }
                    if waited >= CAP {
                        eprintln!(
                            "no end of stream within {} ms of the stop{}",
                            waited.as_millis(),
                            if nudged {
                                " (even after the screen source was told to end)"
                            } else {
                                ""
                            }
                        );
                        break 1;
                    }
                }
            };
            // Closing a source that is stuck can block as well: do it on the side, give it half a
            // second, and leave either way (the file is complete once end of stream arrived).
            let p = pipeline as usize;
            let set = set_state as usize;
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let f: SetState = std::mem::transmute::<usize, SetState>(set);
                f(p as *mut c_void, STATE_NULL);
                let _ = tx.send(());
            });
            let _ = rx.recv_timeout(Duration::from_millis(500));
            // Leave at once, with no exit handlers: tearing GStreamer or PipeWire down at exit
            // can block, and the file is already complete.
            use std::io::Write;
            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().flush();
            libc::_exit(code)
        }
    }
}

#[cfg(unix)]
fn main() {
    std::process::exit(app::main());
}

#[cfg(not(unix))]
fn main() {
    eprintln!("snapeye-gst-record is for Linux and macOS test machines only");
    std::process::exit(1);
}
