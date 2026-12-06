//! NDI input and output by **run-time dynamic loading**.
//!
//! SnapEye never links or ships the NDI runtime. [`NdiRuntime::load`] looks for it on the
//! machine (the `NDI_RUNTIME_DIR_V6` folder the NDI installer sets, then the system library
//! path) and, if it is not there, returns [`NdiError::RuntimeMissing`] whose `Display` is a
//! friendly sentence the UI can show as is.
//!
//! The function table layout comes from NDI's public, MIT-licensed `Processing.NDI.DynamicLoad.h`
//! (v6.3). We address slots by index rather than copying the header's struct, so only the slots
//! used here are named; the indices are pinned by a test against the fake runtime.

use libloading::Library;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;

/// Whether NDI can exist on this platform at all. The NDI runtime is a desktop library the person
/// installs; iOS, iPadOS, tvOS, visionOS, watchOS and Android apps cannot load code that was not
/// shipped inside them, so there it is "not available on this platform", which is different from
/// "not installed" (a desktop where the person can still install it). UIs hide NDI when this is false.
pub const fn platform_supported() -> bool {
    !cfg!(any(
        target_os = "ios",
        target_os = "tvos",
        target_os = "visionos",
        target_os = "watchos",
        target_os = "android"
    ))
}

static NOT_ALLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The app says NDI may not be used in this build (the sandboxed Mac App Store build cannot load the
/// runtime). From then on NDI is "not available on this platform" everywhere, exactly like on a phone.
pub fn set_allowed(allowed: bool) {
    NOT_ALLOWED.store(!allowed, std::sync::atomic::Ordering::Relaxed);
}

/// Whether NDI may be offered right now: the platform can have it and the build allows it.
pub fn available() -> bool {
    platform_supported() && !NOT_ALLOWED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Where users get the runtime.
pub const NDI_RUNTIME_URL: &str = "https://ndi.video/tools/ndi-core-suite/";

#[cfg(windows)]
pub const LIBRARY_NAME: &str = "Processing.NDI.Lib.x64.dll";
#[cfg(target_os = "macos")]
pub const LIBRARY_NAME: &str = "libndi.dylib";
#[cfg(all(unix, not(target_os = "macos")))]
pub const LIBRARY_NAME: &str = "libndi.so.6";

/// Environment variable the NDI installer sets to the runtime's folder.
pub const RUNTIME_DIR_ENV: &str = "NDI_RUNTIME_DIR_V6";
/// Override for tests and portable installs: the full path of a runtime library.
pub const RUNTIME_PATH_ENV: &str = "SNAPEYE_NDI_RUNTIME";

#[derive(Debug, Error)]
pub enum NdiError {
    #[error("NDI is not available on this platform.")]
    NotOnThisPlatform,
    #[error("NDI is not installed on this computer. Install the free NDI runtime from {NDI_RUNTIME_URL} to use NDI sources and outputs; SnapEye does not include it.")]
    RuntimeMissing { tried: Vec<PathBuf> },
    #[error("The NDI runtime found at {path} could not be used: {reason}")]
    RuntimeUnusable { path: PathBuf, reason: String },
    #[error("NDI could not start (the processor may not be supported).")]
    InitFailed,
    #[error("NDI could not create the {0}.")]
    CreateFailed(&'static str),
    #[error("{0} contains a character NDI cannot take.")]
    BadName(String),
    #[error("The frame is invalid: {0}")]
    BadFrame(String),
}

impl NdiError {
    /// True for the "NDI is not installed" case, which the UI shows as a hint, not a failure.
    pub fn is_missing(&self) -> bool {
        matches!(self, NdiError::RuntimeMissing { .. })
    }

    /// True when this platform cannot have NDI at all; the UI hides NDI instead of hinting.
    pub fn is_not_on_this_platform(&self) -> bool {
        matches!(self, NdiError::NotOnThisPlatform)
    }
}

// Slot indices into NDIlib_v6_3 (see module docs).
const S_INITIALIZE: usize = 0;
const S_DESTROY: usize = 1;
const S_VERSION: usize = 2;
const S_FIND_CREATE_V2: usize = 5;
const S_FIND_DESTROY: usize = 6;
const S_SEND_CREATE: usize = 8;
const S_SEND_DESTROY: usize = 9;
const S_SEND_GET_NO_CONNECTIONS: usize = 17;
const S_RECV_DESTROY: usize = 23;
const S_FIND_WAIT: usize = 42;
const S_FIND_CURRENT: usize = 43;
const S_RECV_FREE_VIDEO_V2: usize = 47;
const S_PTZ_IS_SUPPORTED: usize = 58;
const S_PTZ_ZOOM: usize = 61;
const S_PTZ_ZOOM_SPEED: usize = 62;
const S_PTZ_PAN_TILT: usize = 63;
const S_PTZ_PAN_TILT_SPEED: usize = 64;
const S_PTZ_STORE_PRESET: usize = 65;
const S_PTZ_RECALL_PRESET: usize = 66;
const S_PTZ_AUTO_FOCUS: usize = 67;
const S_PTZ_FOCUS: usize = 68;
const S_PTZ_WB_AUTO: usize = 70;
const S_PTZ_WB_MANUAL: usize = 74;
const S_PTZ_EXPOSURE_AUTO: usize = 75;
const S_PTZ_EXPOSURE_MANUAL: usize = 76;
const S_PTZ_EXPOSURE_MANUAL_V2: usize = 106;
const S_SEND_VIDEO_V2: usize = 50;
const S_RECV_CREATE_V3: usize = 84;
const S_SEND_AUDIO_V3: usize = 96;
const S_RECV_CAPTURE_V3: usize = 101;
const S_RECV_FREE_AUDIO_V3: usize = 102;
/// Number of slots in the v6.3 table.
pub const TABLE_LEN: usize = 107;

const FRAME_NONE: c_int = 0;
const FRAME_VIDEO: c_int = 1;
const FRAME_AUDIO: c_int = 2;
const FOURCC_BGRA: u32 = fourcc(b"BGRA");
const FOURCC_BGRX: u32 = fourcc(b"BGRX");
const FOURCC_FLTP: u32 = fourcc(b"FLTp");
const COLOR_BGRX_BGRA: c_int = 0;
const BANDWIDTH_HIGHEST: c_int = 100;
const FORMAT_PROGRESSIVE: c_int = 1;
const TIMECODE_SYNTHESIZE: i64 = i64::MAX;

const fn fourcc(b: &[u8; 4]) -> u32 {
    (b[0] as u32) | ((b[1] as u32) << 8) | ((b[2] as u32) << 16) | ((b[3] as u32) << 24)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Source {
    name: *const c_char,
    url: *const c_char,
}
#[repr(C)]
struct FindCreate {
    show_local_sources: bool,
    groups: *const c_char,
    extra_ips: *const c_char,
}
#[repr(C)]
struct SendCreate {
    name: *const c_char,
    groups: *const c_char,
    clock_video: bool,
    clock_audio: bool,
}
#[repr(C)]
struct RecvCreateV3 {
    source: Source,
    color_format: c_int,
    bandwidth: c_int,
    allow_video_fields: bool,
    name: *const c_char,
}
#[repr(C)]
struct VideoV2 {
    xres: c_int,
    yres: c_int,
    fourcc: u32,
    frame_rate_n: c_int,
    frame_rate_d: c_int,
    aspect: f32,
    format: c_int,
    timecode: i64,
    data: *mut u8,
    line_stride: c_int,
    metadata: *const c_char,
    timestamp: i64,
}
#[repr(C)]
struct AudioV3 {
    sample_rate: c_int,
    channels: c_int,
    samples: c_int,
    timecode: i64,
    fourcc: u32,
    data: *mut u8,
    channel_stride: c_int,
    metadata: *const c_char,
    timestamp: i64,
}
#[repr(C)]
struct Metadata {
    length: c_int,
    timecode: i64,
    data: *mut c_char,
}

type Ptr = *mut c_void;

/// A loaded NDI runtime. Cheap to clone (shared); the library stays loaded while any clone,
/// receiver or sender lives.
#[derive(Clone)]
pub struct NdiRuntime(Arc<Inner>);

struct Inner {
    _lib: Library,
    table: *const *const c_void,
    path: PathBuf,
}
// The NDI runtime is documented as thread safe; the table is immutable.
unsafe impl Send for Inner {}
unsafe impl Sync for Inner {}

impl Drop for Inner {
    fn drop(&mut self) {
        // SAFETY: slot 1 is `destroy`, the table is valid while `_lib` is loaded.
        unsafe {
            let f: unsafe extern "C" fn() = std::mem::transmute(*self.table.add(S_DESTROY));
            f();
        }
    }
}

impl NdiRuntime {
    /// Candidate library paths, most specific first.
    pub fn candidates() -> Vec<PathBuf> {
        let mut v = Vec::new();
        if let Some(p) = std::env::var_os(RUNTIME_PATH_ENV) {
            v.push(PathBuf::from(p));
        }
        if let Some(d) = std::env::var_os(RUNTIME_DIR_ENV) {
            v.push(Path::new(&d).join(LIBRARY_NAME));
        }
        v.push(PathBuf::from(LIBRARY_NAME));
        v
    }

    /// Load from the usual places.
    pub fn load() -> Result<Self, NdiError> {
        if !available() {
            return Err(NdiError::NotOnThisPlatform);
        }
        let tried = Self::candidates();
        for p in &tried {
            match Self::load_from(p) {
                Ok(r) => return Ok(r),
                Err(NdiError::RuntimeMissing { .. }) => continue,
                Err(e) => return Err(e),
            }
        }
        Err(NdiError::RuntimeMissing { tried })
    }

    /// Load a specific library file. A path that does not load is "missing"; one that loads but
    /// lacks the entry point or fails to start is "unusable".
    pub fn load_from(path: &Path) -> Result<Self, NdiError> {
        if !available() {
            return Err(NdiError::NotOnThisPlatform);
        }
        // SAFETY: loading a library runs its initialisers; this is the NDI runtime the user installed.
        let lib = unsafe { Library::new(path) }.map_err(|_| NdiError::RuntimeMissing {
            tried: vec![path.to_owned()],
        })?;
        let unusable = |reason: String| NdiError::RuntimeUnusable {
            path: path.to_owned(),
            reason,
        };
        // SAFETY: the symbol has the documented signature `const NDIlib_v6* NDIlib_v6_load(void)`.
        let table = unsafe {
            let load: libloading::Symbol<unsafe extern "C" fn() -> *const *const c_void> = lib
                .get(b"NDIlib_v6_load\0")
                .or_else(|_| lib.get(b"NDIlib_v5_load\0"))
                .map_err(|e| unusable(format!("missing entry point ({e})")))?;
            load()
        };
        if table.is_null() {
            return Err(unusable("the runtime returned no function table".into()));
        }
        let inner = Inner {
            _lib: lib,
            table,
            path: path.to_owned(),
        };
        // SAFETY: slot 0 is `bool initialize(void)`.
        let ok = unsafe {
            let f: unsafe extern "C" fn() -> bool = std::mem::transmute(*table.add(S_INITIALIZE));
            f()
        };
        if !ok {
            std::mem::forget(inner); // not initialised, so do not call destroy
            return Err(NdiError::InitFailed);
        }
        Ok(Self(Arc::new(inner)))
    }

    pub fn path(&self) -> &Path {
        &self.0.path
    }

    pub fn version(&self) -> String {
        // SAFETY: slot 2 is `const char* version(void)`.
        unsafe {
            let f: unsafe extern "C" fn() -> *const c_char = self.slot(S_VERSION);
            cstr(f())
        }
    }

    unsafe fn slot<T: Copy>(&self, i: usize) -> T {
        assert!(i < TABLE_LEN);
        // SAFETY: the caller names the correct function type for slot `i`.
        unsafe {
            let p = *self.0.table.add(i);
            std::mem::transmute_copy::<*const c_void, T>(&p)
        }
    }

    /// Wait up to `timeout_ms` for the list of sources to settle, then return what is visible.
    pub fn find_sources(&self, timeout_ms: u32) -> Result<Vec<NdiSource>, NdiError> {
        let settings = FindCreate {
            show_local_sources: true,
            groups: std::ptr::null(),
            extra_ips: std::ptr::null(),
        };
        // SAFETY: signatures per the header; the finder is destroyed before returning.
        unsafe {
            let create: unsafe extern "C" fn(*const FindCreate) -> Ptr =
                self.slot(S_FIND_CREATE_V2);
            let finder = create(&settings);
            if finder.is_null() {
                return Err(NdiError::CreateFailed("source finder"));
            }
            let wait: unsafe extern "C" fn(Ptr, u32) -> bool = self.slot(S_FIND_WAIT);
            let current: unsafe extern "C" fn(Ptr, *mut u32) -> *const Source =
                self.slot(S_FIND_CURRENT);
            wait(finder, timeout_ms);
            let mut n = 0u32;
            let p = current(finder, &mut n);
            let out = (0..n as usize)
                .map(|i| {
                    let s = *p.add(i);
                    NdiSource {
                        name: cstr(s.name),
                        url: cstr(s.url),
                    }
                })
                .collect();
            let destroy: unsafe extern "C" fn(Ptr) = self.slot(S_FIND_DESTROY);
            destroy(finder);
            Ok(out)
        }
    }

    /// Connect a receiver to a source (by its NDI name, e.g. `MACHINE (Camera 1)`).
    pub fn receiver(&self, source: &NdiSource, recv_name: &str) -> Result<NdiReceiver, NdiError> {
        let name = cs(&source.name)?;
        let url = cs(&source.url)?;
        let rname = cs(recv_name)?;
        let settings = RecvCreateV3 {
            source: Source {
                name: name.as_ptr(),
                url: if source.url.is_empty() {
                    std::ptr::null()
                } else {
                    url.as_ptr()
                },
            },
            color_format: COLOR_BGRX_BGRA,
            bandwidth: BANDWIDTH_HIGHEST,
            allow_video_fields: false,
            name: rname.as_ptr(),
        };
        // SAFETY: strings outlive the call (the runtime copies them).
        let h = unsafe {
            let f: unsafe extern "C" fn(*const RecvCreateV3) -> Ptr = self.slot(S_RECV_CREATE_V3);
            f(&settings)
        };
        if h.is_null() {
            return Err(NdiError::CreateFailed("receiver"));
        }
        Ok(NdiReceiver {
            rt: self.clone(),
            h,
        })
    }

    /// Start sending a program output named `name` (what other NDI software sees).
    pub fn sender(&self, name: &str) -> Result<NdiSender, NdiError> {
        let n = cs(name)?;
        let settings = SendCreate {
            name: n.as_ptr(),
            groups: std::ptr::null(),
            clock_video: true,
            clock_audio: false,
        };
        // SAFETY: as above.
        let h = unsafe {
            let f: unsafe extern "C" fn(*const SendCreate) -> Ptr = self.slot(S_SEND_CREATE);
            f(&settings)
        };
        if h.is_null() {
            return Err(NdiError::CreateFailed("sender"));
        }
        Ok(NdiSender {
            rt: self.clone(),
            h,
        })
    }
}

fn cs(s: &str) -> Result<CString, NdiError> {
    CString::new(s).map_err(|_| NdiError::BadName(s.to_owned()))
}

unsafe fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        // SAFETY: the runtime returns NUL-terminated strings.
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

/// A source seen on the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NdiSource {
    pub name: String,
    pub url: String,
}

/// A received video frame, tightly packed BGRA (alpha is 255 for BGRX sources).
#[derive(Debug, Clone, PartialEq)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub frame_rate: (u32, u32),
    pub bgra: Vec<u8>,
    /// Sender's timecode in 100 ns units (`None` when the sender did not supply one).
    pub timecode: Option<i64>,
    /// Sender's clock timestamp in 100 ns units: the basis for audio/video sync of this source.
    pub timestamp: Option<i64>,
}

/// Received audio: one `Vec` of 32-bit float samples per channel.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioFrame {
    pub sample_rate: u32,
    pub channels: Vec<Vec<f32>>,
    pub timestamp: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Received {
    Video(VideoFrame),
    Audio(AudioFrame),
    /// Nothing arrived in the timeout.
    Nothing,
}

pub struct NdiReceiver {
    rt: NdiRuntime,
    h: Ptr,
}
unsafe impl Send for NdiReceiver {}

impl NdiReceiver {
    pub fn capture(&mut self, timeout_ms: u32) -> Received {
        let mut v: VideoV2 = unsafe { std::mem::zeroed() };
        let mut a: AudioV3 = unsafe { std::mem::zeroed() };
        let mut m: Metadata = unsafe { std::mem::zeroed() };
        // SAFETY: header signatures; frames are copied out and then freed to the runtime.
        unsafe {
            let cap: unsafe extern "C" fn(
                Ptr,
                *mut VideoV2,
                *mut AudioV3,
                *mut Metadata,
                u32,
            ) -> c_int = self.rt.slot(S_RECV_CAPTURE_V3);
            match cap(self.h, &mut v, &mut a, &mut m, timeout_ms) {
                FRAME_VIDEO => {
                    let out = copy_video(&v);
                    let free: unsafe extern "C" fn(Ptr, *const VideoV2) =
                        self.rt.slot(S_RECV_FREE_VIDEO_V2);
                    free(self.h, &v);
                    out.map(Received::Video).unwrap_or(Received::Nothing)
                }
                FRAME_AUDIO => {
                    let out = copy_audio(&a);
                    let free: unsafe extern "C" fn(Ptr, *const AudioV3) =
                        self.rt.slot(S_RECV_FREE_AUDIO_V3);
                    free(self.h, &a);
                    out.map(Received::Audio).unwrap_or(Received::Nothing)
                }
                FRAME_NONE => Received::Nothing,
                _ => Received::Nothing,
            }
        }
    }
}

fn ts(v: i64) -> Option<i64> {
    (v != i64::MAX && v != 0).then_some(v)
}

unsafe fn copy_video(v: &VideoV2) -> Option<VideoFrame> {
    if v.data.is_null()
        || v.xres <= 0
        || v.yres <= 0
        || (v.fourcc != FOURCC_BGRA && v.fourcc != FOURCC_BGRX)
    {
        return None;
    }
    let (w, h) = (v.xres as usize, v.yres as usize);
    let stride = v.line_stride as usize;
    if stride < w * 4 {
        return None;
    }
    let mut bgra = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        // SAFETY: the runtime guarantees `stride * yres` readable bytes.
        let row = unsafe { std::slice::from_raw_parts(v.data.add(y * stride), w * 4) };
        bgra.extend_from_slice(row);
    }
    if v.fourcc == FOURCC_BGRX {
        for p in bgra.as_chunks_mut::<4>().0 {
            p[3] = 255;
        }
    }
    Some(VideoFrame {
        width: w as u32,
        height: h as u32,
        frame_rate: (v.frame_rate_n.max(0) as u32, v.frame_rate_d.max(1) as u32),
        bgra,
        timecode: ts(v.timecode),
        timestamp: ts(v.timestamp),
    })
}

unsafe fn copy_audio(a: &AudioV3) -> Option<AudioFrame> {
    if a.data.is_null() || a.fourcc != FOURCC_FLTP || a.channels <= 0 || a.samples < 0 {
        return None;
    }
    let (ch, n) = (a.channels as usize, a.samples as usize);
    let stride = a.channel_stride as usize;
    if stride < n * 4 {
        return None;
    }
    let channels = (0..ch)
        .map(|c| {
            // SAFETY: planar float data, `channel_stride` bytes per channel.
            let p = unsafe { a.data.add(c * stride) } as *const f32;
            (0..n)
                .map(|i| unsafe { p.add(i).read_unaligned() })
                .collect()
        })
        .collect();
    Some(AudioFrame {
        sample_rate: a.sample_rate as u32,
        channels,
        timestamp: ts(a.timestamp),
    })
}

impl Drop for NdiReceiver {
    fn drop(&mut self) {
        // SAFETY: slot 23 is `recv_destroy`.
        unsafe {
            let f: unsafe extern "C" fn(Ptr) = self.rt.slot(S_RECV_DESTROY);
            f(self.h);
        }
    }
}

pub struct NdiSender {
    rt: NdiRuntime,
    h: Ptr,
}
unsafe impl Send for NdiSender {}

impl NdiSender {
    /// Send one tightly packed BGRA frame. `timecode` is in 100 ns units; `None` lets NDI synthesize it.
    pub fn send_video(
        &mut self,
        width: u32,
        height: u32,
        frame_rate: (u32, u32),
        bgra: &[u8],
        timecode: Option<i64>,
    ) -> Result<(), NdiError> {
        if width == 0 || height == 0 || bgra.len() != (width as usize) * (height as usize) * 4 {
            return Err(NdiError::BadFrame(format!(
                "{}x{} needs {} bytes, got {}",
                width,
                height,
                (width as usize) * (height as usize) * 4,
                bgra.len()
            )));
        }
        let v = VideoV2 {
            xres: width as c_int,
            yres: height as c_int,
            fourcc: FOURCC_BGRA,
            frame_rate_n: frame_rate.0 as c_int,
            frame_rate_d: frame_rate.1.max(1) as c_int,
            aspect: width as f32 / height as f32,
            format: FORMAT_PROGRESSIVE,
            timecode: timecode.unwrap_or(TIMECODE_SYNTHESIZE),
            data: bgra.as_ptr() as *mut u8,
            line_stride: (width * 4) as c_int,
            metadata: std::ptr::null(),
            timestamp: 0,
        };
        // SAFETY: the synchronous send copies/consumes the data before returning.
        unsafe {
            let f: unsafe extern "C" fn(Ptr, *const VideoV2) = self.rt.slot(S_SEND_VIDEO_V2);
            f(self.h, &v);
        }
        Ok(())
    }

    /// Send planar float audio (every channel the same length).
    pub fn send_audio(
        &mut self,
        sample_rate: u32,
        channels: &[Vec<f32>],
        timecode: Option<i64>,
    ) -> Result<(), NdiError> {
        let n = channels.first().map_or(0, Vec::len);
        if channels.is_empty() || n == 0 || channels.iter().any(|c| c.len() != n) {
            return Err(NdiError::BadFrame(
                "audio channels must be non-empty and equal length".into(),
            ));
        }
        let mut planar: Vec<f32> = Vec::with_capacity(n * channels.len());
        channels.iter().for_each(|c| planar.extend_from_slice(c));
        let a = AudioV3 {
            sample_rate: sample_rate as c_int,
            channels: channels.len() as c_int,
            samples: n as c_int,
            timecode: timecode.unwrap_or(TIMECODE_SYNTHESIZE),
            fourcc: FOURCC_FLTP,
            data: planar.as_mut_ptr() as *mut u8,
            channel_stride: (n * 4) as c_int,
            metadata: std::ptr::null(),
            timestamp: 0,
        };
        // SAFETY: as above.
        unsafe {
            let f: unsafe extern "C" fn(Ptr, *const AudioV3) = self.rt.slot(S_SEND_AUDIO_V3);
            f(self.h, &a);
        }
        Ok(())
    }

    /// How many receivers are connected right now.
    pub fn connections(&self) -> i32 {
        // SAFETY: slot 17.
        unsafe {
            let f: unsafe extern "C" fn(Ptr, u32) -> c_int =
                self.rt.slot(S_SEND_GET_NO_CONNECTIONS);
            f(self.h, 0)
        }
    }
}

impl Drop for NdiSender {
    fn drop(&mut self) {
        // SAFETY: slot 9.
        unsafe {
            let f: unsafe extern "C" fn(Ptr) = self.rt.slot(S_SEND_DESTROY);
            f(self.h);
        }
    }
}

/// What an [`NdiInput`] hands to the engine.
pub enum NdiEvent {
    Video(VideoFrame),
    Audio(AudioFrame),
    /// The source is not on the network (yet, or any more); the input keeps looking.
    Lost,
    /// Found again and connected.
    Connected,
}

/// A Studio source fed by an NDI sender: a thread that finds the named source, receives from it,
/// and reconnects when it disappears and comes back (a camera rebooting must not need a click).
pub struct NdiInput {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl NdiInput {
    /// `source_name` is matched exactly against the NDI names on the network.
    pub fn start(
        rt: NdiRuntime,
        source_name: &str,
        mut on_event: impl FnMut(NdiEvent) + Send + 'static,
    ) -> Self {
        use std::sync::atomic::Ordering;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (s2, name) = (stop.clone(), source_name.to_owned());
        let thread = std::thread::spawn(move || {
            while !s2.load(Ordering::Relaxed) {
                let found = rt
                    .find_sources(500)
                    .ok()
                    .and_then(|v| v.into_iter().find(|s| s.name == name));
                let Some(src) = found else {
                    on_event(NdiEvent::Lost);
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                };
                let Ok(mut rx) = rt.receiver(&src, "SnapEye Studio") else {
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                };
                on_event(NdiEvent::Connected);
                let mut quiet = 0;
                while !s2.load(Ordering::Relaxed) {
                    match rx.capture(100) {
                        Received::Video(v) => {
                            quiet = 0;
                            on_event(NdiEvent::Video(v));
                        }
                        Received::Audio(a) => {
                            quiet = 0;
                            on_event(NdiEvent::Audio(a));
                        }
                        Received::Nothing => {
                            quiet += 1;
                            // Two seconds of nothing: look again (the sender may have gone).
                            if quiet > 20 {
                                break;
                            }
                        }
                    }
                }
                on_event(NdiEvent::Lost);
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for NdiInput {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// PTZ and camera control through the NDI connection (the commands NDI senders such as PTZ
/// cameras accept). NDI offers commands only, no read-back; `studio-camera` keeps the last
/// commanded values.
impl studio_camera::ndi_ptz::NdiPtzApi for NdiReceiver {
    fn is_supported(&mut self) -> bool {
        // SAFETY: slot 58, `bool (*)(instance)`.
        unsafe {
            let f: unsafe extern "C" fn(Ptr) -> bool = self.rt.slot(S_PTZ_IS_SUPPORTED);
            f(self.h)
        }
    }
    fn zoom(&mut self, z: f32) -> bool {
        unsafe {
            self.rt
                .slot::<unsafe extern "C" fn(Ptr, f32) -> bool>(S_PTZ_ZOOM)(self.h, z)
        }
    }
    fn zoom_speed(&mut self, s: f32) -> bool {
        unsafe {
            self.rt
                .slot::<unsafe extern "C" fn(Ptr, f32) -> bool>(S_PTZ_ZOOM_SPEED)(
                self.h, s
            )
        }
    }
    fn pan_tilt(&mut self, pan: f32, tilt: f32) -> bool {
        unsafe {
            self.rt
                .slot::<unsafe extern "C" fn(Ptr, f32, f32) -> bool>(S_PTZ_PAN_TILT)(
                self.h, pan, tilt,
            )
        }
    }
    fn pan_tilt_speed(&mut self, pan: f32, tilt: f32) -> bool {
        unsafe {
            self.rt
                .slot::<unsafe extern "C" fn(Ptr, f32, f32) -> bool>(S_PTZ_PAN_TILT_SPEED)(
                self.h, pan, tilt,
            )
        }
    }
    fn store_preset(&mut self, index: i32) -> bool {
        unsafe {
            self.rt
                .slot::<unsafe extern "C" fn(Ptr, c_int) -> bool>(S_PTZ_STORE_PRESET)(
                self.h, index
            )
        }
    }
    fn recall_preset(&mut self, index: i32, speed: f32) -> bool {
        unsafe {
            self.rt
                .slot::<unsafe extern "C" fn(Ptr, c_int, f32) -> bool>(S_PTZ_RECALL_PRESET)(
                self.h, index, speed,
            )
        }
    }
    fn auto_focus(&mut self) -> bool {
        unsafe {
            self.rt
                .slot::<unsafe extern "C" fn(Ptr) -> bool>(S_PTZ_AUTO_FOCUS)(self.h)
        }
    }
    fn focus(&mut self, v: f32) -> bool {
        unsafe {
            self.rt
                .slot::<unsafe extern "C" fn(Ptr, f32) -> bool>(S_PTZ_FOCUS)(self.h, v)
        }
    }
    fn white_balance_auto(&mut self) -> bool {
        unsafe {
            self.rt
                .slot::<unsafe extern "C" fn(Ptr) -> bool>(S_PTZ_WB_AUTO)(self.h)
        }
    }
    fn white_balance_manual(&mut self, red: f32, blue: f32) -> bool {
        unsafe {
            self.rt
                .slot::<unsafe extern "C" fn(Ptr, f32, f32) -> bool>(S_PTZ_WB_MANUAL)(
                self.h, red, blue,
            )
        }
    }
    fn exposure_auto(&mut self) -> bool {
        unsafe {
            self.rt
                .slot::<unsafe extern "C" fn(Ptr) -> bool>(S_PTZ_EXPOSURE_AUTO)(self.h)
        }
    }
    fn exposure_manual(&mut self, level: f32) -> bool {
        unsafe {
            self.rt
                .slot::<unsafe extern "C" fn(Ptr, f32) -> bool>(S_PTZ_EXPOSURE_MANUAL)(
                self.h, level,
            )
        }
    }
    fn exposure_manual_v2(&mut self, iris: f32, gain: f32, shutter: f32) -> bool {
        unsafe {
            self.rt
                .slot::<unsafe extern "C" fn(Ptr, f32, f32, f32) -> bool>(S_PTZ_EXPOSURE_MANUAL_V2)(
                self.h, iris, gain, shutter,
            )
        }
    }
}
