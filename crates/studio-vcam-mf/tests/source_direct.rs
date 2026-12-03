//! Drives the media source the way the Windows Frame Server does, in this process and with no
//! Frame Server: class factory, presentation descriptor, Start, the new-stream event, sample
//! requests and the samples that come back, then checks the picture and the rate. This works on any
//! Windows (including a hosted runner that cannot create a virtual camera), so it is the part of the
//! camera that is always tested.
#![cfg(windows)]

use std::ffi::c_void;
use std::time::{Duration, Instant};

use studio_vcam::card;
use studio_vcam::config::VcamFormat;
use studio_vcam::platform::windows_layout::{ring_path, SOURCE_CLSID_U128};
use studio_vcam::ring::{Producer, Ring, DEFAULT_SLOTS};
use studio_vcam::transform::nv12_to_bgra;
use windows::core::{Interface, GUID};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoInitializeEx, IClassFactory, COINIT_MULTITHREADED};
use windows_core::IUnknown;

fn make_source() -> IMFMediaSourceEx {
    // SAFETY: calling the DLL's own exported entry point with valid pointers.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        let clsid = GUID::from_u128(SOURCE_CLSID_U128);
        let mut p: *mut c_void = std::ptr::null_mut();
        studio_vcam_mf::DllGetClassObject(&clsid, &IClassFactory::IID, &mut p)
            .ok()
            .unwrap();
        let f = IClassFactory::from_raw(p);
        // The class is an activation object, which is what the Frame Server asks for.
        let act = f
            .CreateInstance::<Option<&IUnknown>, IMFActivate>(None)
            .unwrap();
        act.ActivateObject::<IMFMediaSourceEx>().unwrap()
    }
}

/// Start the source and collect `n` samples (BGRA after conversion) plus the time they took.
fn run(src: &IMFMediaSourceEx, n: usize) -> (Vec<Vec<u8>>, (u32, u32), f64) {
    // SAFETY: Media Foundation calls on objects created above.
    unsafe {
        let pd = src.CreatePresentationDescriptor().unwrap();
        let mut sel = windows_core::BOOL(0);
        let mut sd = None;
        pd.GetStreamDescriptorByIndex(0, &mut sel, &mut sd).unwrap();
        let t = sd
            .unwrap()
            .GetMediaTypeHandler()
            .unwrap()
            .GetCurrentMediaType()
            .unwrap();
        let size = t.GetUINT64(&MF_MT_FRAME_SIZE).unwrap();
        let (w, h) = ((size >> 32) as u32, size as u32);
        src.Start(&pd, &GUID::zeroed(), &PROPVARIANT::default())
            .unwrap();

        let mut stream: Option<IMFMediaStream> = None;
        let mut frames = Vec::new();
        let mut t0 = None;
        let deadline = Instant::now() + Duration::from_secs(20);
        while frames.len() < n && Instant::now() < deadline {
            // Events come from the source (new stream) and the stream (samples).
            let ev = match &stream {
                None => src.GetEvent(MF_EVENT_FLAG_NONE).unwrap(),
                Some(s) => {
                    s.RequestSample(None::<&IUnknown>).unwrap();
                    s.GetEvent(MF_EVENT_FLAG_NONE).unwrap()
                }
            };
            let ty = ev.GetType().unwrap();
            if ty == MENewStream.0 as u32 {
                let v = ev.GetValue().unwrap();
                let unk = IUnknown::try_from(&v).unwrap();
                stream = Some(unk.cast().unwrap());
            } else if ty == MEMediaSample.0 as u32 {
                let v = ev.GetValue().unwrap();
                let unk = IUnknown::try_from(&v).unwrap();
                let s: IMFSample = unk.cast().unwrap();
                let buf = s.ConvertToContiguousBuffer().unwrap();
                let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
                buf.Lock(&mut p, None, Some(&mut len)).unwrap();
                let nv = std::slice::from_raw_parts(p, len as usize).to_vec();
                buf.Unlock().unwrap();
                t0.get_or_insert_with(Instant::now);
                frames.push(nv12_to_bgra(&nv, w as usize, h as usize));
            }
        }
        let secs = t0.map_or(1.0, |t| t.elapsed().as_secs_f64().max(0.001));
        src.Stop().unwrap();
        src.Shutdown().unwrap();
        (frames, (w, h), (frames_per_second(n, secs)))
    }
}

fn frames_per_second(n: usize, secs: f64) -> f64 {
    (n.saturating_sub(1)) as f64 / secs
}

#[test]
fn source_delivers_the_ring_picture_then_the_no_signal_card() {
    let pd = std::env::temp_dir().join(format!("snapeye-vcam-direct-{}", std::process::id()));
    std::fs::create_dir_all(&pd).unwrap();
    std::env::set_var("ProgramData", &pd);
    let ring_file = ring_path(&pd, "camera");
    std::fs::create_dir_all(ring_file.parent().unwrap()).unwrap();

    // No ring yet: the card.
    {
        let src = make_source();
        let (frames, (w, h), _) = run(&src, 5);
        let fmt = VcamFormat {
            width: w,
            height: h,
            fps: 30,
        };
        assert_eq!((w, h), (1280, 720));
        assert!(
            frames.iter().all(|f| card::looks_like_no_signal(f, fmt)),
            "expected the card with no ring"
        );
    }

    // With a producer feeding the test pattern.
    let fmt = VcamFormat::DEFAULT;
    let ring = Ring::create_file(&ring_file, DEFAULT_SLOTS, VcamFormat::MAX, fmt).unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let s2 = stop.clone();
    let feeder = std::thread::spawn(move || {
        let p = Producer::new(ring);
        let mut n = 0u64;
        while !s2.load(std::sync::atomic::Ordering::Relaxed) {
            p.push(&card::test_pattern(fmt, n), n, n).unwrap();
            n += 1;
            std::thread::sleep(Duration::from_millis(15));
        }
    });
    std::thread::sleep(Duration::from_millis(700)); // the reader opens the ring on its next try
    let src = make_source();
    let (frames, (w, h), fps) = run(&src, 45);
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    feeder.join().unwrap();
    assert_eq!((w, h), (1280, 720));
    assert!(frames.len() >= 45, "only {} samples", frames.len());
    assert!(
        (20.0..=40.0).contains(&fps),
        "rate {fps:.1} fps is not about 30"
    );
    // judge the later frames: the reader needs a moment to open the ring
    for (i, f) in frames.iter().enumerate().skip(frames.len() - 10) {
        for (q, want) in card::QUADRANTS.iter().enumerate() {
            let (x, y) = card::quadrant_centre(fmt, q);
            let k = (y * w as usize + x) * 4;
            for c in 0..3 {
                assert!(
                    f[k + c].abs_diff(want[c]) <= 40,
                    "frame {i} quadrant {q} channel {c}: {} vs {}",
                    f[k + c],
                    want[c]
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(&pd);
}
