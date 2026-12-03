//! A stand-in for the NDI runtime, built from the public (MIT) header's function table, used by
//! the tests. It serves a known pattern as a source and records everything sent to a file named by
//! `FAKE_NDI_RECORD`. It contains no NDI code. Build: `rustc --crate-type cdylib lib.rs`.
#![allow(clippy::missing_safety_doc)]
use std::ffi::{c_char, c_int, c_void, CStr};
use std::io::Write;

const LEN: usize = 107;
static mut TABLE: [*const c_void; LEN] = [std::ptr::null(); LEN];

#[repr(C)]
#[derive(Clone, Copy)]
struct Source {
    name: *const c_char,
    url: *const c_char,
}
unsafe impl Sync for Source {}
static SOURCES: [Source; 2] = [
    Source { name: c"FAKE-PC (Pattern A)".as_ptr(), url: c"127.0.0.1:5961".as_ptr() },
    Source { name: c"FAKE-PC (Pattern B)".as_ptr(), url: c"127.0.0.1:5962".as_ptr() },
];

#[repr(C)]
struct RecvCreateV3 {
    source: Source,
    color_format: c_int,
    bandwidth: c_int,
    allow_video_fields: bool,
    name: *const c_char,
}
#[repr(C)]
struct SendCreate {
    name: *const c_char,
    groups: *const c_char,
    clock_video: bool,
    clock_audio: bool,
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

struct Recv {
    n: u64,
    video: Vec<u8>,
    audio: Vec<u8>,
}

const W: usize = 64;
const H: usize = 36;
const VSTRIDE: usize = W * 4 + 16;
const ASAMPLES: usize = 480;
const ASTRIDE: usize = ASAMPLES * 4 + 8;

fn record(line: String) {
    if let Ok(p) = std::env::var("FAKE_NDI_RECORD") {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let _ = writeln!(f, "{line}");
        }
    }
}

unsafe extern "C" fn initialize() -> bool {
    std::env::var("FAKE_NDI_FAIL_INIT").is_err()
}
unsafe extern "C" fn destroy() {}
unsafe extern "C" fn version() -> *const c_char {
    c"fake-ndi 6.3".as_ptr()
}
unsafe extern "C" fn find_create_v2(_s: *const c_void) -> *mut c_void {
    1 as *mut c_void
}
unsafe extern "C" fn find_destroy(_f: *mut c_void) {}
unsafe extern "C" fn find_wait(_f: *mut c_void, _t: u32) -> bool {
    true
}
unsafe extern "C" fn find_current(_f: *mut c_void, n: *mut u32) -> *const Source {
    if std::env::var("FAKE_NDI_NO_SOURCES").is_ok() {
        *n = 0;
        return std::ptr::null();
    }
    *n = 2;
    SOURCES.as_ptr()
}
unsafe extern "C" fn recv_create_v3(s: *const RecvCreateV3) -> *mut c_void {
    let name = CStr::from_ptr((*s).source.name).to_string_lossy().into_owned();
    record(format!("recv-connect {name}"));
    Box::into_raw(Box::new(Recv { n: 0, video: vec![], audio: vec![] })) as *mut c_void
}
unsafe extern "C" fn recv_destroy(h: *mut c_void) {
    drop(Box::from_raw(h as *mut Recv));
}
unsafe extern "C" fn recv_capture_v3(
    h: *mut c_void,
    v: *mut VideoV2,
    a: *mut AudioV3,
    _m: *mut c_void,
    _t: u32,
) -> c_int {
    let r = &mut *(h as *mut Recv);
    let n = r.n;
    r.n += 1;
    if n % 2 == 0 {
        r.video = vec![0u8; VSTRIDE * H];
        for y in 0..H {
            for x in 0..W {
                let o = y * VSTRIDE + x * 4;
                r.video[o] = x as u8;
                r.video[o + 1] = y as u8;
                r.video[o + 2] = (n / 2) as u8;
                r.video[o + 3] = 0; // BGRX: alpha undefined
            }
        }
        *v = VideoV2 {
            xres: W as c_int,
            yres: H as c_int,
            fourcc: u32::from_le_bytes(*b"BGRX"),
            frame_rate_n: 30000,
            frame_rate_d: 1001,
            aspect: W as f32 / H as f32,
            format: 1,
            timecode: (n as i64 / 2) * 333_667,
            data: r.video.as_mut_ptr(),
            line_stride: VSTRIDE as c_int,
            metadata: std::ptr::null(),
            timestamp: (n as i64 / 2) * 333_667 + 7,
        };
        1
    } else {
        r.audio = vec![0u8; ASTRIDE * 2];
        for i in 0..ASAMPLES {
            let s0 = (i as f32) / 1000.0;
            r.audio[i * 4..i * 4 + 4].copy_from_slice(&s0.to_le_bytes());
            r.audio[ASTRIDE + i * 4..ASTRIDE + i * 4 + 4].copy_from_slice(&0.5f32.to_le_bytes());
        }
        *a = AudioV3 {
            sample_rate: 48000,
            channels: 2,
            samples: ASAMPLES as c_int,
            timecode: i64::MAX,
            fourcc: u32::from_le_bytes(*b"FLTp"),
            data: r.audio.as_mut_ptr(),
            channel_stride: ASTRIDE as c_int,
            metadata: std::ptr::null(),
            timestamp: (n as i64 / 2) * 333_667 + 7,
        };
        2
    }
}
unsafe extern "C" fn free_video(_h: *mut c_void, _v: *const VideoV2) {}
unsafe extern "C" fn free_audio(_h: *mut c_void, _a: *const AudioV3) {}

unsafe extern "C" fn send_create(s: *const SendCreate) -> *mut c_void {
    let name = CStr::from_ptr((*s).name).to_string_lossy().into_owned();
    record(format!("sender {name}"));
    1 as *mut c_void
}
unsafe extern "C" fn send_destroy(_h: *mut c_void) {
    record("sender-closed".into());
}
unsafe extern "C" fn send_video_v2(_h: *mut c_void, v: *const VideoV2) {
    let v = &*v;
    let mut sum: u64 = 0;
    for y in 0..v.yres as usize {
        let row = std::slice::from_raw_parts(v.data.add(y * v.line_stride as usize), v.xres as usize * 4);
        sum += row.iter().map(|b| *b as u64).sum::<u64>();
    }
    record(format!(
        "video {} {} {} {}/{} tc={} sum={sum}",
        v.xres,
        v.yres,
        std::str::from_utf8(&v.fourcc.to_le_bytes()).unwrap_or("?"),
        v.frame_rate_n,
        v.frame_rate_d,
        v.timecode
    ));
}
unsafe extern "C" fn send_audio_v3(_h: *mut c_void, a: *const AudioV3) {
    let a = &*a;
    let mut sum = 0f64;
    for c in 0..a.channels as usize {
        let p = a.data.add(c * a.channel_stride as usize) as *const f32;
        for i in 0..a.samples as usize {
            sum += p.add(i).read_unaligned() as f64;
        }
    }
    record(format!("audio {} {} {} sum={sum:.3}", a.sample_rate, a.channels, a.samples));
}
unsafe extern "C" fn send_connections(_h: *mut c_void, _t: u32) -> c_int {
    1
}

macro_rules! ptz1 {
    ($name:ident, $label:expr) => {
        unsafe extern "C" fn $name(_h: *mut c_void) -> bool {
            record(format!("ptz {}", $label));
            true
        }
    };
}
macro_rules! ptzf {
    ($name:ident, $label:expr, $($a:ident),+) => {
        unsafe extern "C" fn $name(_h: *mut c_void, $($a: f32),+) -> bool {
            record(format!("ptz {} {}", $label, [$($a.to_string()),+].join(" ")));
            true
        }
    };
}
ptz1!(ptz_supported, "supported?");
ptz1!(ptz_auto_focus, "auto_focus");
ptz1!(ptz_wb_auto, "wb_auto");
ptz1!(ptz_exposure_auto, "exposure_auto");
ptzf!(ptz_zoom, "zoom", z);
ptzf!(ptz_zoom_speed, "zoom_speed", z);
ptzf!(ptz_pan_tilt, "pan_tilt", p, t);
ptzf!(ptz_pan_tilt_speed, "pan_tilt_speed", p, t);
ptzf!(ptz_focus, "focus", f);
ptzf!(ptz_wb_manual, "wb_manual", r, b);
ptzf!(ptz_exposure_manual, "exposure_manual", l);
ptzf!(ptz_exposure_manual_v2, "exposure_manual_v2", i, g, s);
unsafe extern "C" fn ptz_store(_h: *mut c_void, i: c_int) -> bool {
    record(format!("ptz store_preset {i}"));
    true
}
unsafe extern "C" fn ptz_recall(_h: *mut c_void, i: c_int, s: f32) -> bool {
    record(format!("ptz recall_preset {i} {s}"));
    i != 99 // preset 99 is "not stored": the sender refuses
}

#[no_mangle]
pub unsafe extern "C" fn NDIlib_v6_load() -> *const *const c_void {
    let t = &mut *std::ptr::addr_of_mut!(TABLE);
    t[0] = initialize as *const c_void;
    t[1] = destroy as *const c_void;
    t[2] = version as *const c_void;
    t[5] = find_create_v2 as *const c_void;
    t[6] = find_destroy as *const c_void;
    t[8] = send_create as *const c_void;
    t[9] = send_destroy as *const c_void;
    t[17] = send_connections as *const c_void;
    t[23] = recv_destroy as *const c_void;
    t[42] = find_wait as *const c_void;
    t[43] = find_current as *const c_void;
    t[47] = free_video as *const c_void;
    t[50] = send_video_v2 as *const c_void;
    t[58] = ptz_supported as *const c_void;
    t[61] = ptz_zoom as *const c_void;
    t[62] = ptz_zoom_speed as *const c_void;
    t[63] = ptz_pan_tilt as *const c_void;
    t[64] = ptz_pan_tilt_speed as *const c_void;
    t[65] = ptz_store as *const c_void;
    t[66] = ptz_recall as *const c_void;
    t[67] = ptz_auto_focus as *const c_void;
    t[68] = ptz_focus as *const c_void;
    t[70] = ptz_wb_auto as *const c_void;
    t[74] = ptz_wb_manual as *const c_void;
    t[75] = ptz_exposure_auto as *const c_void;
    t[76] = ptz_exposure_manual as *const c_void;
    t[106] = ptz_exposure_manual_v2 as *const c_void;
    t[84] = recv_create_v3 as *const c_void;
    t[96] = send_audio_v3 as *const c_void;
    t[101] = recv_capture_v3 as *const c_void;
    t[102] = free_audio as *const c_void;
    t.as_ptr()
}
