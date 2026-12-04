//! The app-registered encoder (C ABI, as Swift would provide with VideoToolbox) streaming through
//! the broadcaster: a stand-in app encoder that returns made-up H.264 access units and AAC frames
//! is registered, `start_best` picks it, and the in-repo RTMP ingest receives the picture size from
//! the parameter sets, keyframes, the AAC configuration and sound. A packet larger than the first
//! buffer exercises the "capacity too small" return. Runs in its own process because the
//! registration is global.
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::Arc;
use std::time::{Duration, Instant};
use studio_io::broadcast::*;
use studio_io::rtmp_server::RtmpTestServer;
use studio_io::secrets::MemoryStore;
use studio_video::callbacks::{set_live_encode_callbacks, EncodedPacketC, LiveEncodeCallbacks};

const SPS: [u8; 25] = [
    0x67, 0x42, 0xc0, 0x1f, 0xd9, 0x00, 0x50, 0x05, 0xbb, 0x01, 0x10, 0x00, 0x00, 0x03, 0x00, 0x10,
    0x00, 0x00, 0x03, 0x03, 0xc0, 0xf1, 0x83, 0x24, 0x80,
];
const PPS: [u8; 5] = [0x68, 0xcb, 0x83, 0xcb, 0x20];

struct Fake {
    queue: VecDeque<(EncodedPacketC, Vec<u8>)>,
    pictures: u64,
    sent_asc: bool,
    created_with: (u32, u32, u32, u32, u32),
}

extern "C" fn create(user: *mut c_void, w: u32, h: u32, fps: u32, vk: u32, ak: u32) -> *mut c_void {
    // `user` points at a slot where the test keeps the Fake
    let slot = user as *mut Option<Box<Fake>>;
    let f = Box::new(Fake {
        queue: VecDeque::new(),
        pictures: 0,
        sent_asc: false,
        created_with: (w, h, fps, vk, ak),
    });
    unsafe { *slot = Some(f) };
    unsafe { (*slot).as_mut().unwrap().as_mut() as *mut Fake as *mut c_void }
}

extern "C" fn push_video(
    _u: *mut c_void,
    h: *mut c_void,
    bgra: *const u8,
    stride: usize,
    w: u32,
    ht: u32,
    pts_us: u64,
) -> i32 {
    let f = unsafe { &mut *(h as *mut Fake) };
    if stride != w as usize * 4 || bgra.is_null() || ht == 0 {
        return -1;
    }
    let key = f.pictures % 10 == 0;
    let mut au = vec![];
    if key {
        for ps in [&SPS[..], &PPS[..]] {
            au.extend_from_slice(&[0, 0, 0, 1]);
            au.extend_from_slice(ps);
        }
    }
    au.extend_from_slice(&[0, 0, 0, 1, if key { 0x65 } else { 0x41 }]);
    // every 25th picture is bigger than the engine's first buffer (1 MiB)
    let n = if f.pictures % 25 == 24 {
        1_300_000
    } else {
        400
    };
    au.extend((0..n).map(|k| (k % 250) as u8 + 1));
    f.pictures += 1;
    f.queue.push_back((
        EncodedPacketC {
            kind: 1,
            key: u32::from(key),
            pts_us,
            len: au.len(),
        },
        au,
    ));
    0
}

extern "C" fn push_audio(
    _u: *mut c_void,
    h: *mut c_void,
    _s: *const f32,
    frames: usize,
    at_us: u64,
) -> i32 {
    let f = unsafe { &mut *(h as *mut Fake) };
    if !f.sent_asc {
        f.sent_asc = true;
        f.queue.push_back((
            EncodedPacketC {
                kind: 3,
                key: 0,
                pts_us: 0,
                len: 2,
            },
            vec![0x11, 0x90],
        ));
    }
    for k in 0..(frames / 1024).max(1) {
        f.queue.push_back((
            EncodedPacketC {
                kind: 2,
                key: 0,
                pts_us: at_us + k as u64 * 21_333,
                len: 30,
            },
            vec![0x21; 30],
        ));
    }
    0
}

extern "C" fn next_packet(
    _u: *mut c_void,
    h: *mut c_void,
    out: *mut EncodedPacketC,
    buf: *mut u8,
    cap: usize,
) -> i32 {
    let f = unsafe { &mut *(h as *mut Fake) };
    let Some((meta, data)) = f.queue.front() else {
        return 0;
    };
    if data.len() > cap {
        unsafe { (*out).len = data.len() };
        return -2;
    }
    unsafe {
        *out = *meta;
        std::ptr::copy_nonoverlapping(data.as_ptr(), buf, data.len());
    }
    f.queue.pop_front();
    1
}

extern "C" fn finish(_u: *mut c_void, _h: *mut c_void) -> i32 {
    0
}
extern "C" fn destroy(_u: *mut c_void, _h: *mut c_void) {}

#[test]
fn a_registered_app_encoder_streams_through_the_broadcaster() {
    let mut slot: Option<Box<Fake>> = None;
    set_live_encode_callbacks(Some(LiveEncodeCallbacks {
        user: &mut slot as *mut _ as *mut c_void,
        create,
        push_video,
        push_audio,
        next_packet,
        finish,
        destroy,
    }));
    let server = RtmpTestServer::start().unwrap();
    let dir = std::env::temp_dir().join(format!("studio-io-cbenc-{}", std::process::id()));
    let mut b = Broadcaster::new(Arc::new(MemoryStore::default()), Some(dir.clone())).with_backoff(
        studio_io::stream::Backoff {
            base: Duration::from_millis(100),
            max: Duration::from_millis(300),
        },
    );
    let mut spec = DestSpec::new("d", "D", DestKind::Rtmp, &server.url("live"));
    spec.width = 1280;
    spec.height = 720;
    spec.video_kbps = 3000;
    b.upsert(spec).unwrap();
    b.set_key("d", "kk").unwrap();
    b.start("d").unwrap();
    assert_eq!(
        slot.as_ref().unwrap().created_with,
        (1280, 720, 30, 3000, 128)
    );
    let frame = Arc::new(
        studio_video::frame::Frame::from_bgra(
            1280,
            720,
            &snapeye_core::camera::test_pattern(0),
            1280 * 4,
            true,
            0,
        )
        .unwrap(),
    );
    let tone = vec![0.1f32; 1600];
    let t = Instant::now();
    let mut i = 0u32;
    while server
        .sessions()
        .first()
        .is_none_or(|s| s.video.len() < 60 || s.audio.len() < 60)
    {
        assert!(t.elapsed() < Duration::from_secs(30), "nothing arrived");
        b.push_frame(&frame, i * 33);
        b.push_audio(&tone, &tone);
        i += 1;
        std::thread::sleep(Duration::from_millis(33));
    }
    let got = server.sessions()[0].clone();
    assert_eq!(
        got.resolution(),
        Some((1280, 720)),
        "read from the parameter sets"
    );
    assert_eq!(
        got.audio_format(),
        Some((48000, 2)),
        "from the AudioSpecificConfig"
    );
    assert!(got.video[0].1, "starts on a keyframe");
    assert!(got.video.iter().filter(|v| v.1).count() >= 3);
    assert!(
        got.video.iter().any(|v| v.2 >= 1_300_000),
        "a packet bigger than the first buffer came through"
    );
    b.stop("d");
    let _ = std::fs::remove_dir_all(&dir);
    set_live_encode_callbacks(None);
}
