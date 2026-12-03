//! Media glue for Studio's video engine (`studio-video`): an MP4 writer and reader over Media
//! Foundation for ISO and program recording and the re-render, the cameras (capture cards are
//! cameras to Windows), and output windows for the program, preview and sanctuary screens.
//!
//! Plain types only: this crate knows nothing about Studio, `studio-video` wraps these in its own
//! traits.

pub use super::audio::now_100ns;
pub use super::camera::{list as list_cameras, open as open_camera, Camera, CameraFrame, Latest};

use snapeye_core::{recording::auto_bitrate_kbps, Error, Result};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    thread::JoinHandle,
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{
            BeginPaint, EndPaint, InvalidateRect, StretchDIBits, BITMAPINFO, BITMAPINFOHEADER,
            BI_RGB, DIB_RGB_COLORS, PAINTSTRUCT, SRCCOPY,
        },
        Media::MediaFoundation::{
            IMFMediaType, IMFSinkWriter, IMFSourceReader, MFCreateAttributes, MFCreateMediaType,
            MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
            MFCreateSourceReaderFromURL, MFMediaType_Video, MFShutdown, MFStartup,
            MFVideoFormat_ARGB32, MFVideoFormat_H264, MFVideoFormat_RGB32,
            MFVideoInterlace_Progressive, MFSTARTUP_FULL, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE,
            MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
            MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
            MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SOURCE_READERF_ENDOFSTREAM,
            MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_VERSION,
        },
        System::{
            Com::{CoInitializeEx, COINIT_MULTITHREADED},
            LibraryLoader::GetModuleHandleW,
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
            PostMessageW, RegisterClassExW, ShowWindow, TranslateMessage, UnregisterClassW, MSG,
            SW_SHOWNOACTIVATE, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_PAINT, WNDCLASSEXW,
            WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
        },
    },
};

const FIRST_VIDEO: u32 = 0xFFFF_FFFC;

fn be(e: windows::core::Error) -> Error {
    Error::Backend(format!("media failed: {e}"))
}

fn pack(hi: u32, lo: u32) -> u64 {
    (u64::from(hi) << 32) | u64::from(lo)
}

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect()
}

/// Writes pictures to an H.264 MP4, each at its own time. Uses a hardware encoder when the
/// machine has one unless `hardware` is false.
pub struct Mp4Writer {
    writer: IMFSinkWriter,
    stream: u32,
    width: u32,
    height: u32,
    frame_100ns: i64,
    last: i64,
    frames: u64,
}

// SAFETY: the sink writer is created and used from one thread at a time (the owner moves it
// whole); Media Foundation objects created in the multithreaded apartment are free-threaded.
unsafe impl Send for Mp4Writer {}

impl Mp4Writer {
    pub fn create(path: &Path, width: u32, height: u32, fps: u32, hardware: bool) -> Result<Self> {
        let (ew, eh) = (width & !1, height & !1);
        // SAFETY: Media Foundation setup; every out-parameter is valid and results are checked.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(be)?;
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 2).map_err(be)?;
            let attrs = attrs.ok_or_else(|| Error::Backend("no attributes".into()))?;
            attrs
                .SetUINT32(
                    &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                    u32::from(hardware),
                )
                .map_err(be)?;
            let w = wide(path);
            let writer = MFCreateSinkWriterFromURL(PCWSTR(w.as_ptr()), None, &attrs)
                .map_err(|e| Error::Backend(format!("could not create {}: {e}", path.display())))?;
            let out: IMFMediaType = MFCreateMediaType().map_err(be)?;
            out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(be)?;
            out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .map_err(be)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, auto_bitrate_kbps(ew, eh, fps) * 1000)
                .map_err(be)?;
            out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(be)?;
            out.SetUINT64(&MF_MT_FRAME_SIZE, pack(ew, eh)).map_err(be)?;
            out.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1)).map_err(be)?;
            out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))
                .map_err(be)?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, 100).map_err(be)?;
            let stream = writer.AddStream(&out).map_err(be)?;
            let inp: IMFMediaType = MFCreateMediaType().map_err(be)?;
            inp.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(be)?;
            inp.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_ARGB32)
                .map_err(be)?;
            inp.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(be)?;
            inp.SetUINT64(&MF_MT_FRAME_SIZE, pack(ew, eh)).map_err(be)?;
            inp.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1)).map_err(be)?;
            inp.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))
                .map_err(be)?;
            inp.SetUINT32(&MF_MT_DEFAULT_STRIDE, ew * 4).map_err(be)?;
            writer.SetInputMediaType(stream, &inp, None).map_err(be)?;
            writer.BeginWriting().map_err(be)?;
            Ok(Mp4Writer {
                writer,
                stream,
                width: ew,
                height: eh,
                frame_100ns: 10_000_000 / i64::from(fps.max(1)),
                last: -1,
                frames: 0,
            })
        }
    }

    /// Write a top-down BGRA picture of `src_w` x `src_h` (it must match the size the file was
    /// created with, rounded down to even) stamped `pts_100ns` after the start.
    pub fn write_bgra(&mut self, bgra: &[u8], src_w: u32, pts_100ns: i64) -> Result<()> {
        let (ew, eh) = (self.width as usize, self.height as usize);
        if bgra.len() < src_w as usize * eh * 4 || (src_w as usize) < ew {
            return Err(Error::Backend("picture is smaller than the file".into()));
        }
        let mut pts = pts_100ns.max(0);
        if pts <= self.last {
            pts = self.last + 1; // timestamps must increase
        }
        self.last = pts;
        let len = ew * eh * 4;
        // SAFETY: the buffer is locked for the copy and unlocked before it is used; the source
        // rows are checked above to hold `ew` pixels each.
        unsafe {
            let buf = MFCreateMemoryBuffer(len as u32).map_err(be)?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None).map_err(be)?;
            for y in 0..eh {
                let s = &bgra[y * src_w as usize * 4..y * src_w as usize * 4 + ew * 4];
                std::ptr::copy_nonoverlapping(s.as_ptr(), p.add(y * ew * 4), s.len());
            }
            buf.Unlock().map_err(be)?;
            buf.SetCurrentLength(len as u32).map_err(be)?;
            let sample = MFCreateSample().map_err(be)?;
            sample.AddBuffer(&buf).map_err(be)?;
            sample.SetSampleTime(pts).map_err(be)?;
            sample.SetSampleDuration(self.frame_100ns).map_err(be)?;
            self.writer.WriteSample(self.stream, &sample).map_err(be)?;
        }
        self.frames += 1;
        Ok(())
    }

    /// Finish the file; returns the number of pictures written.
    pub fn finish(self) -> Result<u64> {
        // SAFETY: finalising the writer we own; MFShutdown pairs with MFStartup in `create`.
        let r = unsafe {
            self.writer
                .Finalize()
                .map_err(|e| Error::Backend(format!("could not finish the file: {e}")))
        };
        unsafe {
            let _ = MFShutdown();
        }
        r.map(|()| self.frames)
    }
}

/// One decoded picture from an MP4.
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    /// Top-down BGRA, tightly packed, alpha 255.
    pub bgra: Vec<u8>,
    pub pts_100ns: i64,
}

/// Reads an MP4's video in order.
pub struct Mp4Reader {
    reader: IMFSourceReader,
    pub width: u32,
    pub height: u32,
    stride: usize,
    bottom_up: bool,
    path: std::path::PathBuf,
}

// SAFETY: as for the writer: one thread at a time, free-threaded MF objects.
unsafe impl Send for Mp4Reader {}

impl Mp4Reader {
    pub fn open(path: &Path) -> Result<Self> {
        // SAFETY: Media Foundation setup with checked results; mirrors the checker tool's reader.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(be)?;
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1).map_err(be)?;
            if let Some(a) = &attrs {
                let _ = a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
            }
            let w = wide(path);
            let reader = MFCreateSourceReaderFromURL(PCWSTR(w.as_ptr()), attrs.as_ref())
                .map_err(|e| Error::Backend(format!("could not open {}: {e}", path.display())))?;
            let mt: IMFMediaType = MFCreateMediaType().map_err(be)?;
            mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(be)?;
            mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(be)?;
            reader
                .SetCurrentMediaType(FIRST_VIDEO, None, &mt)
                .map_err(|e| Error::Backend(format!("no decodable video: {e}")))?;
            let cur = reader.GetCurrentMediaType(FIRST_VIDEO).map_err(be)?;
            let packed = cur.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
            let (width, height) = ((packed >> 32) as u32, packed as u32);
            let raw = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(width * 4) as i32;
            Ok(Mp4Reader {
                reader,
                width,
                height,
                stride: raw.unsigned_abs() as usize,
                bottom_up: raw < 0,
                path: path.to_path_buf(),
            })
        }
    }

    /// Start again from the first picture.
    pub fn rewind(&mut self) -> Result<()> {
        *self = Mp4Reader::open(&self.path.clone())?;
        Ok(())
    }

    /// The next picture, or `None` at the end.
    pub fn next_frame(&mut self) -> Result<Option<DecodedFrame>> {
        loop {
            let (mut flags, mut ts) = (0u32, 0i64);
            let mut sample = None;
            // SAFETY: valid out-parameters; the sample's buffer is locked only while copying.
            unsafe {
                self.reader
                    .ReadSample(
                        FIRST_VIDEO,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut ts),
                        Some(&mut sample),
                    )
                    .map_err(be)?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Ok(None);
                }
                let Some(sample) = sample else { continue };
                let buf = sample.ConvertToContiguousBuffer().map_err(be)?;
                let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
                buf.Lock(&mut ptr, None, Some(&mut len)).map_err(be)?;
                let data = std::slice::from_raw_parts(ptr, len as usize);
                let (w, h) = (self.width as usize, self.height as usize);
                let mut out = vec![0u8; w * h * 4];
                for y in 0..h {
                    let src_row = if self.bottom_up { h - 1 - y } else { y };
                    let s = src_row * self.stride;
                    if s + w * 4 <= data.len() {
                        out[y * w * 4..(y + 1) * w * 4].copy_from_slice(&data[s..s + w * 4]);
                    }
                }
                let _ = buf.Unlock();
                for px in out.as_chunks_mut::<4>().0 {
                    px[3] = 255; // RGB32 leaves alpha undefined
                }
                return Ok(Some(DecodedFrame {
                    width: self.width,
                    height: self.height,
                    bgra: out,
                    pts_100ns: ts,
                }));
            }
        }
    }
}

// ---- output windows ---------------------------------------------------------------------------

struct Shared {
    bgra: Vec<u8>,
    width: u32,
    height: u32,
    presented: u64,
}

thread_local! {
    static WINDOW_SHARED: std::cell::RefCell<Option<Arc<Mutex<Shared>>>> =
        const { std::cell::RefCell::new(None) };
}

/// Where an output window goes.
#[derive(Clone, Copy, Debug)]
pub struct OutputPlacement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// No title bar or border (for a screen the audience sees).
    pub borderless: bool,
}

/// A window that shows pictures handed to it (program, preview, a sanctuary screen).
pub struct OutputWindow {
    shared: Arc<Mutex<Shared>>,
    hwnd: isize,
    thread: Option<JoinHandle<()>>,
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: standard paint sequence on our own window.
            unsafe {
                let hdc = BeginPaint(hwnd, &mut ps);
                WINDOW_SHARED.with(|s| {
                    if let Some(sh) = s.borrow().as_ref() {
                        if let Ok(g) = sh.lock() {
                            if g.width > 0 && g.height > 0 {
                                let mut rc = RECT::default();
                                let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(
                                    hwnd, &mut rc,
                                );
                                let bi = BITMAPINFO {
                                    bmiHeader: BITMAPINFOHEADER {
                                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                                        biWidth: g.width as i32,
                                        biHeight: -(g.height as i32), // top-down
                                        biPlanes: 1,
                                        biBitCount: 32,
                                        biCompression: BI_RGB.0,
                                        ..Default::default()
                                    },
                                    ..Default::default()
                                };
                                StretchDIBits(
                                    hdc,
                                    0,
                                    0,
                                    rc.right - rc.left,
                                    rc.bottom - rc.top,
                                    0,
                                    0,
                                    g.width as i32,
                                    g.height as i32,
                                    Some(g.bgra.as_ptr().cast()),
                                    &bi,
                                    DIB_RGB_COLORS,
                                    SRCCOPY,
                                );
                            }
                        }
                    }
                });
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: destroying our own window.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: ends this window thread's message loop.
            unsafe { windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

impl OutputWindow {
    pub fn open(title: &str, place: OutputPlacement) -> Result<Self> {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let shared = Arc::new(Mutex::new(Shared {
            bgra: Vec::new(),
            width: 0,
            height: 0,
            presented: 0,
        }));
        let (tx, rx) = std::sync::mpsc::channel::<std::result::Result<isize, String>>();
        let (sh2, title) = (shared.clone(), title.to_string());
        let thread = std::thread::spawn(move || {
            WINDOW_SHARED.with(|s| *s.borrow_mut() = Some(sh2));
            let class: Vec<u16> = format!("SnapEyeStudioOutput{n}\0").encode_utf16().collect();
            let wtitle: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
            // SAFETY: window class and window created and pumped on this thread only.
            unsafe {
                let hinst = GetModuleHandleW(None).unwrap_or_default();
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(wndproc),
                    hInstance: hinst.into(),
                    lpszClassName: PCWSTR(class.as_ptr()),
                    ..Default::default()
                };
                if RegisterClassExW(&wc) == 0 {
                    let _ = tx.send(Err("could not register the window class".into()));
                    return;
                }
                let (style, ex) = if place.borderless {
                    (WS_POPUP | WS_VISIBLE, WS_EX_TOOLWINDOW)
                } else {
                    (WS_OVERLAPPEDWINDOW | WS_VISIBLE, Default::default())
                };
                let hwnd = match CreateWindowExW(
                    ex,
                    PCWSTR(class.as_ptr()),
                    PCWSTR(wtitle.as_ptr()),
                    style,
                    place.x,
                    place.y,
                    place.width as i32,
                    place.height as i32,
                    None,
                    None,
                    Some(hinst.into()),
                    None,
                ) {
                    Ok(h) => h,
                    Err(e) => {
                        let _ = tx.send(Err(format!("could not create the window: {e}")));
                        return;
                    }
                };
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                let _ = tx.send(Ok(hwnd.0 as isize));
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let _ = UnregisterClassW(PCWSTR(class.as_ptr()), Some(hinst.into()));
            }
        });
        match rx.recv_timeout(std::time::Duration::from_secs(10)) {
            Ok(Ok(hwnd)) => Ok(OutputWindow {
                shared,
                hwnd,
                thread: Some(thread),
            }),
            Ok(Err(e)) => Err(Error::Backend(e)),
            Err(_) => Err(Error::Backend("the output window did not start".into())),
        }
    }

    /// Show a top-down BGRA picture (scaled to the window).
    pub fn present(&self, bgra: &[u8], width: u32, height: u32) {
        if let Ok(mut g) = self.shared.lock() {
            g.bgra.clear();
            g.bgra.extend_from_slice(bgra);
            g.width = width;
            g.height = height;
            g.presented += 1;
        }
        // SAFETY: invalidating a window handle; harmless if it has already gone.
        unsafe {
            let _ = InvalidateRect(Some(HWND(self.hwnd as *mut _)), None, false);
        }
    }

    pub fn presented(&self) -> u64 {
        self.shared.lock().map_or(0, |g| g.presented)
    }

    pub fn hwnd(&self) -> isize {
        self.hwnd
    }
}

impl Drop for OutputWindow {
    fn drop(&mut self) {
        // SAFETY: asks our window to close; its thread then ends.
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.hwnd as *mut _)),
                WM_CLOSE,
                WPARAM(0),
                LPARAM(0),
            );
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
