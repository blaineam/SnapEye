//! Webcams: finding them, reading their pictures (Media Foundation), a built-in test-pattern
//! camera, and the writer that keeps the camera's own full-resolution picture in its own MP4.

use super::audio::now_100ns;
use snapeye_core::{
    camera::{test_pattern, CameraChoice, CameraInfo, PATTERN_H, PATTERN_W},
    recording::auto_bitrate_kbps,
    Error, Result,
};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::{
    core::{PCWSTR, PWSTR},
    Win32::{
        Media::MediaFoundation::{
            IMFActivate, IMFMediaSource, IMFMediaType, IMFSinkWriter, IMFSourceReader,
            MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
            MFCreateSinkWriterFromURL, MFCreateSourceReaderFromMediaSource,
            MFCreateSourceReaderFromURL, MFEnumDeviceSources, MFMediaType_Video, MFShutdown,
            MFStartup, MFVideoFormat_ARGB32, MFVideoFormat_H264, MFVideoFormat_RGB32,
            MFVideoInterlace_Progressive, MFSTARTUP_FULL, MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
            MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MF_MT_AVG_BITRATE,
            MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
            MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
            MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SOURCE_READERF_ENDOFSTREAM,
            MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_VERSION,
        },
        System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED},
    },
};

const FIRST_VIDEO: u32 = 0xFFFF_FFFC;

fn be(e: windows::core::Error) -> Error {
    Error::Backend(format!("camera failed: {e}"))
}

fn pack(hi: u32, lo: u32) -> u64 {
    (u64::from(hi) << 32) | u64::from(lo)
}

/// One picture from a camera: top-down BGRA, tightly packed, opaque.
#[derive(Clone)]
pub struct CameraFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Arc<Vec<u8>>,
    pub at_100ns: i64,
}

/// The newest picture, for the overlay to draw from.
#[derive(Default)]
pub struct Latest {
    frame: Mutex<Option<CameraFrame>>,
    seq: AtomicU64,
}

impl Latest {
    fn put(&self, f: CameraFrame) {
        if let Ok(mut g) = self.frame.lock() {
            *g = Some(f);
        }
        self.seq.fetch_add(1, Ordering::SeqCst);
    }

    pub fn seq(&self) -> u64 {
        self.seq.load(Ordering::SeqCst)
    }

    pub fn get(&self) -> Option<CameraFrame> {
        self.frame.lock().ok().and_then(|g| g.clone())
    }
}

/// An open camera that is delivering pictures.
pub struct Camera {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub latest: Arc<Latest>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Camera {
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Activates(Vec<IMFActivate>);

fn enumerate() -> Result<Activates> {
    // SAFETY: standard device enumeration; the array MF allocates is freed after copying out.
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1).map_err(be)?;
        let attrs = attrs.ok_or_else(|| Error::Backend("no attributes".into()))?;
        attrs
            .SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )
            .map_err(be)?;
        let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        MFEnumDeviceSources(&attrs, &mut list, &mut count).map_err(be)?;
        let mut out = Vec::new();
        if !list.is_null() {
            for i in 0..count as usize {
                if let Some(a) = (*list.add(i)).clone() {
                    out.push(a);
                }
            }
            CoTaskMemFree(Some(list as *const _));
        }
        Ok(Activates(out))
    }
}

fn string_attr(a: &IMFActivate, key: &windows::core::GUID) -> String {
    let (mut p, mut len) = (PWSTR::null(), 0u32);
    // SAFETY: GetAllocatedString allocates a string we free below.
    unsafe {
        if a.GetAllocatedString(key, &mut p, &mut len).is_ok() && !p.is_null() {
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p.0, len as usize));
            CoTaskMemFree(Some(p.0 as *const _));
            return s;
        }
    }
    String::new()
}

/// The cameras this computer has.
pub fn list() -> Vec<CameraInfo> {
    // SAFETY: balanced with MFShutdown below.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if MFStartup(MF_VERSION, MFSTARTUP_FULL).is_err() {
            return Vec::new();
        }
    }
    let found = enumerate()
        .map(|a| {
            a.0.iter()
                .map(|act| CameraInfo {
                    id: string_attr(
                        act,
                        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                    ),
                    name: string_attr(act, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME),
                })
                .collect()
        })
        .unwrap_or_default();
    // SAFETY: pairs with MFStartup above.
    unsafe {
        let _ = MFShutdown();
    }
    found
}

/// Open a camera and start delivering pictures to `latest`, and to `tx` if given (every
/// picture, for the separate file). Waits for the first picture.
pub fn open(choice: &CameraChoice, tx: Option<SyncSender<CameraFrame>>) -> Result<Camera> {
    let latest = Arc::new(Latest::default());
    let stop = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(String, u32, u32, u32)>>();
    let (l2, s2, choice2) = (latest.clone(), stop.clone(), choice.clone());
    let thread = std::thread::spawn(move || match choice2 {
        CameraChoice::TestPattern => run_test_pattern(&l2, &s2, tx, &ready_tx),
        other => run_device(&other, &l2, &s2, tx, &ready_tx),
    });
    match ready_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok((name, width, height, fps))) => Ok(Camera {
            name,
            width,
            height,
            fps,
            latest,
            stop,
            thread: Some(thread),
        }),
        Ok(Err(e)) => {
            stop.store(true, Ordering::SeqCst);
            let _ = thread.join();
            Err(e)
        }
        Err(_) => {
            stop.store(true, Ordering::SeqCst);
            Err(Error::Backend("the camera did not start in time".into()))
        }
    }
}

fn run_test_pattern(
    latest: &Latest,
    stop: &AtomicBool,
    tx: Option<SyncSender<CameraFrame>>,
    ready: &mpsc::Sender<Result<(String, u32, u32, u32)>>,
) {
    const FPS: u32 = 30;
    let _ = ready.send(Ok(("test pattern".into(), PATTERN_W, PATTERN_H, FPS)));
    let start = Instant::now();
    let mut n = 0u64;
    while !stop.load(Ordering::SeqCst) {
        let due = start + Duration::from_nanos(1_000_000_000 * n / u64::from(FPS));
        let now = Instant::now();
        if due > now {
            std::thread::sleep(due - now);
        }
        let frame = CameraFrame {
            width: PATTERN_W,
            height: PATTERN_H,
            bgra: Arc::new(test_pattern(n)),
            at_100ns: now_100ns(),
        };
        if let Some(tx) = &tx {
            let _ = tx.try_send(frame.clone());
        }
        latest.put(frame);
        n += 1;
    }
}

fn run_device(
    choice: &CameraChoice,
    latest: &Latest,
    stop: &AtomicBool,
    tx: Option<SyncSender<CameraFrame>>,
    ready: &mpsc::Sender<Result<(String, u32, u32, u32)>>,
) {
    // SAFETY: COM apartment and Media Foundation for this thread; every pointer is checked.
    let result = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
            let _ = ready.send(Err(be(e)));
            return;
        }
        let r = device_loop(choice, latest, stop, tx.as_ref(), ready);
        let _ = MFShutdown();
        r
    };
    if let Err(e) = result {
        let _ = ready.send(Err(e));
    }
}

/// The reader for the chosen camera: a real device, or (for tests on a machine without one) a
/// video file read through the very same Media Foundation code. The flag says the source runs
/// faster than real time and so must be paced by its own timestamps.
unsafe fn open_reader(choice: &CameraChoice) -> Result<(IMFSourceReader, String, bool)> {
    let mut attrs = None;
    unsafe { MFCreateAttributes(&mut attrs, 1) }.map_err(be)?;
    let attrs = attrs.ok_or_else(|| Error::Backend("no attributes".into()))?;
    unsafe { attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1) }.map_err(be)?;
    if let CameraChoice::File(path) = choice {
        let wide: Vec<u16> = path
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let reader =
            unsafe { MFCreateSourceReaderFromURL(windows::core::PCWSTR(wide.as_ptr()), &attrs) }
                .map_err(|e| Error::Backend(format!("could not open {}: {e}", path.display())))?;
        let name = format!(
            "file {}",
            path.file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
        );
        return Ok((reader, name, true));
    }
    let devices = enumerate()?;
    let wanted = match choice {
        CameraChoice::Named(n) => Some(n.to_lowercase()),
        _ => None,
    };
    let activate = devices
        .0
        .iter()
        .find(|a| {
            wanted.as_ref().is_none_or(|w| {
                string_attr(a, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                    .to_lowercase()
                    .contains(w)
            })
        })
        .ok_or_else(|| {
            Error::Backend(match wanted {
                Some(w) => format!("no camera matching \"{w}\" (see `snapeye cameras`)"),
                None => "no camera found".into(),
            })
        })?;
    let name = string_attr(activate, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME);
    let source: IMFMediaSource = unsafe { activate.ActivateObject() }.map_err(|e| {
        if e.code().0 as u32 == 0x8007_0005 {
            Error::Backend("Windows is blocking camera access. Turn on \"Let desktop apps access your camera\" in Settings > Privacy & security > Camera, then try again".into())
        } else {
            be(e)
        }
    })?;
    let reader = unsafe { MFCreateSourceReaderFromMediaSource(&source, &attrs) }.map_err(be)?;
    Ok((reader, name, false))
}

unsafe fn device_loop(
    choice: &CameraChoice,
    latest: &Latest,
    stop: &AtomicBool,
    tx: Option<&SyncSender<CameraFrame>>,
    ready: &mpsc::Sender<Result<(String, u32, u32, u32)>>,
) -> Result<()> {
    let (reader, name, paced) = unsafe { open_reader(choice) }?;
    // Pick a mode: the closest to 1280x720 that is no bigger than 1080p, preferring 30 fps or more.
    let mut best: Option<(i64, u32, u32, u32)> = None;
    for i in 0..64u32 {
        let Ok(mt) = (unsafe { reader.GetNativeMediaType(FIRST_VIDEO, i) }) else {
            break;
        };
        let size = unsafe { mt.GetUINT64(&MF_MT_FRAME_SIZE) }.unwrap_or(0);
        let rate = unsafe { mt.GetUINT64(&MF_MT_FRAME_RATE) }.unwrap_or(0);
        let (w, h) = ((size >> 32) as u32, size as u32);
        let fps = ((rate >> 32) as u32).checked_div(rate as u32).unwrap_or(0);
        if w == 0 || h == 0 || w > 1920 || h > 1080 {
            continue;
        }
        let score = -((i64::from(w) * i64::from(h) - 1280 * 720).abs())
            + if fps >= 30 { 1_000_000_000 } else { 0 };
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, w, h, fps.max(1)));
        }
    }
    let (_, bw, bh, bfps) =
        best.ok_or_else(|| Error::Backend("the camera offers no usable picture size".into()))?;
    let want: IMFMediaType = unsafe { MFCreateMediaType() }.map_err(be)?;
    unsafe {
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(be)?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(be)?;
        want.SetUINT64(&MF_MT_FRAME_SIZE, pack(bw, bh))
            .map_err(be)?;
        want.SetUINT64(&MF_MT_FRAME_RATE, pack(bfps, 1))
            .map_err(be)?;
        reader
            .SetCurrentMediaType(FIRST_VIDEO, None, &want)
            .map_err(be)?;
    }
    let cur = unsafe { reader.GetCurrentMediaType(FIRST_VIDEO) }.map_err(be)?;
    let size = unsafe { cur.GetUINT64(&MF_MT_FRAME_SIZE) }.unwrap_or(0);
    let (w, h) = ((size >> 32) as u32, size as u32);
    let stride = unsafe { cur.GetUINT32(&MF_MT_DEFAULT_STRIDE) }.unwrap_or(w * 4) as i32;
    let _ = ready.send(Ok((name, w, h, bfps)));

    let row = w as usize * 4;
    let began = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        let (mut flags, mut ts) = (0u32, 0i64);
        let mut sample = None;
        if unsafe {
            reader.ReadSample(
                FIRST_VIDEO,
                0,
                None,
                Some(&mut flags),
                Some(&mut ts),
                Some(&mut sample),
            )
        }
        .is_err()
        {
            break;
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
        let Some(sample) = sample else { continue };
        if paced && ts > 0 {
            let due = began + Duration::from_nanos(ts as u64 * 100);
            let now = Instant::now();
            if due > now {
                std::thread::sleep(due - now);
            }
        }
        let Ok(buf) = (unsafe { sample.ConvertToContiguousBuffer() }) else {
            continue;
        };
        let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
        if unsafe { buf.Lock(&mut ptr, None, Some(&mut len)) }.is_err() {
            continue;
        }
        if ptr.is_null() || (len as usize) < row * h as usize {
            let _ = unsafe { buf.Unlock() };
            continue;
        }
        let data = unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) };
        let mut bgra = Vec::with_capacity(row * h as usize);
        for y in 0..h as usize {
            // A negative stride means the picture is stored bottom-up.
            let src_row = if stride < 0 { h as usize - 1 - y } else { y };
            bgra.extend_from_slice(&data[src_row * row..src_row * row + row]);
        }
        let _ = unsafe { buf.Unlock() };
        for px in bgra.as_chunks_mut::<4>().0 {
            px[3] = 255; // RGB32 leaves alpha undefined
        }
        let frame = CameraFrame {
            width: w,
            height: h,
            bgra: Arc::new(bgra),
            at_100ns: now_100ns(),
        };
        if let Some(tx) = tx {
            let _ = tx.try_send(frame.clone());
        }
        latest.put(frame);
    }
    Ok(())
}

/// Writes every camera picture, at the camera's own size, to an MP4 of its own.
pub struct FileWriter {
    thread: Option<JoinHandle<Result<(u64, u64)>>>,
}

impl FileWriter {
    /// The channel to hand to [`open`]: frames sent into it are written. Bounded, so a slow
    /// encoder drops frames instead of using all the memory.
    pub fn channel() -> (SyncSender<CameraFrame>, Receiver<CameraFrame>) {
        mpsc::sync_channel::<CameraFrame>(16)
    }

    /// Start writing frames from `rx`. `start` holds when the recording began (100 ns ticks);
    /// frames from before it is set are ignored, so the file's clock matches the recording's.
    pub fn start(
        path: &Path,
        w: u32,
        h: u32,
        fps: u32,
        start: Arc<AtomicI64>,
        rx: Receiver<CameraFrame>,
    ) -> FileWriter {
        let path = path.to_path_buf();
        let thread = std::thread::spawn(move || write_loop(&path, w, h, fps, &start, &rx));
        FileWriter {
            thread: Some(thread),
        }
    }

    /// Finish the file. Returns frames written and frames that arrived too fast to write.
    /// The writer ends when the camera (the only sender) has stopped and dropped its end.
    pub fn finish(mut self) -> Result<(u64, u64)> {
        match self.thread.take() {
            Some(t) => t
                .join()
                .unwrap_or_else(|_| Err(Error::Backend("the webcam file thread crashed".into()))),
            None => Ok((0, 0)),
        }
    }
}

fn write_loop(
    path: &Path,
    w: u32,
    h: u32,
    fps: u32,
    start: &AtomicI64,
    rx: &Receiver<CameraFrame>,
) -> Result<(u64, u64)> {
    let (ew, eh) = (w & !1, h & !1);
    // SAFETY: Media Foundation writer over memory samples; every out-parameter is valid.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(be)?;
        let result = (|| -> Result<(u64, u64)> {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 2).map_err(be)?;
            let attrs = attrs.ok_or_else(|| Error::Backend("no attributes".into()))?;
            attrs
                .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 0)
                .map_err(be)?;
            let wide: Vec<u16> = path
                .as_os_str()
                .to_string_lossy()
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let writer: IMFSinkWriter =
                MFCreateSinkWriterFromURL(PCWSTR(wide.as_ptr()), None, &attrs).map_err(|e| {
                    Error::Backend(format!("could not create {}: {e}", path.display()))
                })?;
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
            // Top-down rows. Without this, uncompressed RGB in memory is assumed to be bottom-up.
            inp.SetUINT32(&MF_MT_DEFAULT_STRIDE, ew * 4).map_err(be)?;
            writer.SetInputMediaType(stream, &inp, None).map_err(be)?;
            writer.BeginWriting().map_err(be)?;

            let dur = 10_000_000i64 / i64::from(fps.max(1));
            let (mut frames, mut last) = (0u64, -1i64);
            while let Ok(f) = rx.recv() {
                let start_100ns = start.load(Ordering::SeqCst);
                if f.width != w || f.height != h || f.at_100ns < start_100ns {
                    continue; // wrong size, or from before the recording began
                }
                let mut pts = (f.at_100ns - start_100ns).max(0);
                if pts <= last {
                    pts = last + 1; // timestamps must increase
                }
                last = pts;
                let len = (ew * eh * 4) as usize;
                let buf = MFCreateMemoryBuffer(len as u32).map_err(be)?;
                let mut p = std::ptr::null_mut();
                buf.Lock(&mut p, None, None).map_err(be)?;
                for y in 0..eh as usize {
                    let src = &f.bgra[y * w as usize * 4..y * w as usize * 4 + ew as usize * 4];
                    std::ptr::copy_nonoverlapping(
                        src.as_ptr(),
                        p.add(y * ew as usize * 4),
                        src.len(),
                    );
                }
                buf.Unlock().map_err(be)?;
                buf.SetCurrentLength(len as u32).map_err(be)?;
                let sample = MFCreateSample().map_err(be)?;
                sample.AddBuffer(&buf).map_err(be)?;
                sample.SetSampleTime(pts).map_err(be)?;
                sample.SetSampleDuration(dur).map_err(be)?;
                writer.WriteSample(stream, &sample).map_err(be)?;
                frames += 1;
            }
            writer
                .Finalize()
                .map_err(|e| Error::Backend(format!("could not finish the webcam file: {e}")))?;
            Ok((frames, 0))
        })();
        let _ = MFShutdown();
        result
    }
}
