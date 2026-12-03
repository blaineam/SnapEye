//! Screen recording: Windows.Graphics.Capture into GPU textures, paced at a
//! steady frame rate, encoded to H.264 in an MP4 by Media Foundation.
//!
//! Frames stay on the GPU from capture to encoder. Media Foundation's sink
//! writer converts BGRA to the encoder's input format and uses a hardware
//! encoder when the machine has one, Microsoft's software encoder otherwise.

use super::{
    audio::{self, Kind, Source, Track},
    camera::{self, FileWriter},
    monitors, windows_list,
};
use snapeye_core::{
    camera::{overlay_rect, scale_bgra},
    recording::{auto_bitrate_kbps, even, RecordOptions, Recording, RecordingSummary},
    CaptureTarget, Error, HdrHandling, Rect, Result,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::{
    core::{factory, Interface, GUID, PCWSTR},
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{HMODULE, HWND},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::{
                D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
                ID3D11Texture2D, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
            },
            Dxgi::{Common::DXGI_SAMPLE_DESC, IDXGIDevice},
            Gdi::HMONITOR,
        },
        Media::MediaFoundation::{
            IMF2DBuffer, IMFDXGIDeviceManager, IMFMediaType, IMFSinkWriter, MFAudioFormat_AAC,
            MFAudioFormat_PCM, MFCreateAttributes, MFCreateDXGIDeviceManager,
            MFCreateDXGISurfaceBuffer, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
            MFCreateSinkWriterFromURL, MFCreateVideoSampleFromSurface, MFMediaType_Audio,
            MFMediaType_Video, MFShutdown, MFStartup, MFVideoFormat_ARGB32, MFVideoFormat_H264,
            MFVideoInterlace_Progressive, MFSTARTUP_FULL, MF_LOW_LATENCY,
            MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, MF_MT_AAC_PAYLOAD_TYPE,
            MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
            MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
            MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
            MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
            MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SINK_WRITER_D3D_MANAGER,
            MF_SINK_WRITER_DISABLE_THROTTLING, MF_VERSION,
        },
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
            RoInitialize, RO_INIT_MULTITHREADED,
        },
    },
};

const RING: usize = 8; // textures in flight between us and the encoder
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(5);

fn be(e: windows::core::Error) -> Error {
    Error::Backend(format!("video recording failed: {e}"))
}

fn pack(hi: u32, lo: u32) -> u64 {
    (u64::from(hi) << 32) | u64::from(lo)
}

/// A COM object we have checked is safe to use from several threads (D3D11
/// objects are free-threaded, and the device has multithread protection on).
struct Shared<T>(T);
// SAFETY: only used for D3D11 interfaces created on a multithread-protected device.
unsafe impl<T> Send for Shared<T> {}
// SAFETY: as above.
unsafe impl<T> Sync for Shared<T> {}

struct Setup {
    /// The Windows.Graphics.Capture item; `None` for a VR eye, which has its own feed.
    item: Option<GraphicsCaptureItem>,
    /// Record this eye of a VR headset instead.
    vr_eye: Option<snapeye_core::vr::Eye>,
    /// Size of what the capture item delivers.
    source: (u32, u32),
    /// Part of it to record.
    crop: Rect,
    hdr_display: bool,
}

fn resolve(target: &CaptureTarget) -> Result<Setup> {
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(be)?;
    let monitor_item = |index: u32| -> Result<(GraphicsCaptureItem, Rect, bool)> {
        let handle = monitors::handle_for(index)
            .ok_or_else(|| Error::Backend(format!("no display number {index}")))?;
        let info = monitors::list()
            .into_iter()
            .find(|m| m.index == index)
            .ok_or_else(|| Error::Backend(format!("no display number {index}")))?;
        // SAFETY: the handle came from EnumDisplayMonitors in this process.
        let item = unsafe { interop.CreateForMonitor(HMONITOR(handle as *mut _)) }.map_err(be)?;
        Ok((item, info.rect, info.hdr))
    };
    match target {
        CaptureTarget::Screen { monitor } => {
            let index = match monitor {
                Some(i) => *i,
                // Recording every display at once isn't supported yet; use the main one.
                None => monitors::list()
                    .into_iter()
                    .find(|m| m.primary)
                    .map(|m| m.index)
                    .unwrap_or(0),
            };
            let (item, rect, hdr_display) = monitor_item(index)?;
            Ok(Setup {
                item: Some(item),
                vr_eye: None,
                source: (rect.width, rect.height),
                crop: Rect::new(0, 0, rect.width, rect.height),
                hdr_display,
            })
        }
        CaptureTarget::Region { rect } => {
            let hit = monitors::list()
                .into_iter()
                .find(|m| rect.intersect(&m.rect) == Some(*rect));
            let Some(m) = hit else {
                return Err(Error::Backend(
                    "a recorded region must sit inside one display (recording across displays isn't supported yet)".into(),
                ));
            };
            let (item, mrect, hdr_display) = monitor_item(m.index)?;
            Ok(Setup {
                item: Some(item),
                vr_eye: None,
                source: (mrect.width, mrect.height),
                crop: Rect::new(rect.x - mrect.x, rect.y - mrect.y, rect.width, rect.height),
                hdr_display,
            })
        }
        CaptureTarget::VrEye { eye } => {
            let probe = super::vr::probe(*eye)?;
            Ok(Setup {
                item: None,
                vr_eye: Some(*eye),
                source: probe.source,
                crop: probe.crop,
                hdr_display: false,
            })
        }
        CaptureTarget::Window { id } => {
            // SAFETY: an invalid handle makes this return an error.
            let item: GraphicsCaptureItem =
                unsafe { interop.CreateForWindow(HWND(*id as usize as *mut _)) }.map_err(|_| {
                    Error::Backend("that window can't be recorded (closed or minimised?)".into())
                })?;
            let size = item.Size().map_err(be)?;
            let (w, h) = (size.Width.max(0) as u32, size.Height.max(0) as u32);
            let hdr = windows_list::list()
                .into_iter()
                .find(|w| w.id == *id)
                .and_then(|w| {
                    let c = (
                        w.rect.x + w.rect.width as i32 / 2,
                        w.rect.y + w.rect.height as i32 / 2,
                    );
                    monitors::list()
                        .into_iter()
                        .find(|m| Rect::new(c.0, c.1, 1, 1).intersect(&m.rect).is_some())
                })
                .is_some_and(|m| m.hdr);
            Ok(Setup {
                item: Some(item),
                vr_eye: None,
                source: (w, h),
                crop: Rect::new(0, 0, w, h),
                hdr_display: hdr,
            })
        }
    }
}

fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let (mut device, mut context) = (None, None);
        // SAFETY: out-parameters are valid for the call.
        let made = unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        };
        if made.is_ok() {
            if let (Some(d), Some(c)) = (device, context) {
                return Ok((d, c));
            }
        }
    }
    Err(Error::Backend("no Direct3D 11 device is available".into()))
}

fn texture(device: &ID3D11Device, w: u32, h: u32) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
        ..Default::default()
    };
    let mut t = None;
    // SAFETY: `desc` describes a plain GPU texture.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut t)) }.map_err(be)?;
    t.ok_or_else(|| Error::Backend("could not create a video texture".into()))
}

struct Writer {
    writer: IMFSinkWriter,
    stream: u32,
    /// One stream per audio track, in track order.
    audio_streams: Vec<u32>,
    _manager: IMFDXGIDeviceManager,
}

type SharedWriter = Arc<Mutex<Shared<Writer>>>;

#[allow(clippy::too_many_arguments)]
fn create_writer(
    device: &ID3D11Device,
    path: &Path,
    w: u32,
    h: u32,
    fps: u32,
    kbps: u32,
    hardware: bool,
    audio_tracks: usize,
) -> Result<Writer> {
    // SAFETY: Media Foundation setup with objects we own; every out-parameter is valid.
    unsafe {
        let mut token = 0u32;
        let mut manager: Option<IMFDXGIDeviceManager> = None;
        MFCreateDXGIDeviceManager(&mut token, &mut manager).map_err(be)?;
        let manager = manager.ok_or_else(|| Error::Backend("no DXGI device manager".into()))?;
        manager.ResetDevice(device, token).map_err(be)?;

        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 4).map_err(be)?;
        let attrs = attrs.ok_or_else(|| Error::Backend("no attributes".into()))?;
        attrs
            .SetUINT32(
                &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                u32::from(hardware),
            )
            .map_err(be)?;
        attrs
            .SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)
            .map_err(be)?;
        attrs.SetUINT32(&MF_LOW_LATENCY, 1).map_err(be)?;
        attrs
            .SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &manager)
            .map_err(be)?;

        let wide: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let writer = MFCreateSinkWriterFromURL(PCWSTR(wide.as_ptr()), None, &attrs)
            .map_err(|e| Error::Backend(format!("could not create {}: {e}", path.display())))?;

        let out: IMFMediaType = MFCreateMediaType().map_err(be)?;
        out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(be)?;
        out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
            .map_err(be)?;
        out.SetUINT32(&MF_MT_AVG_BITRATE, kbps * 1000).map_err(be)?;
        out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            .map_err(be)?;
        out.SetUINT64(&MF_MT_FRAME_SIZE, pack(w, h)).map_err(be)?;
        out.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1)).map_err(be)?;
        out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))
            .map_err(be)?;
        out.SetUINT32(&MF_MT_MPEG2_PROFILE, 100).map_err(be)?; // High profile
        let stream = writer.AddStream(&out).map_err(be)?;

        let inp: IMFMediaType = MFCreateMediaType().map_err(be)?;
        inp.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(be)?;
        inp.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_ARGB32)
            .map_err(be)?;
        inp.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            .map_err(be)?;
        inp.SetUINT64(&MF_MT_FRAME_SIZE, pack(w, h)).map_err(be)?;
        inp.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1)).map_err(be)?;
        inp.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))
            .map_err(be)?;
        writer.SetInputMediaType(stream, &inp, None).map_err(be)?;

        // Audio: AAC in the file, 16-bit PCM fed in. Every stream has to be added before BeginWriting.
        let mut audio_streams = Vec::new();
        for _ in 0..audio_tracks {
            let aout: IMFMediaType = MFCreateMediaType().map_err(be)?;
            aout.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                .map_err(be)?;
            aout.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)
                .map_err(be)?;
            aout.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
                .map_err(be)?;
            aout.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, snapeye_core::audio::RATE)
                .map_err(be)?;
            aout.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).map_err(be)?;
            aout.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)
                .map_err(be)?; // 192 kbit/s
            aout.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 1)
                .map_err(be)?;
            aout.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0).map_err(be)?; // raw AAC, as MP4 wants
            aout.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)
                .map_err(be)?;
            let s = writer.AddStream(&aout).map_err(be)?;
            let ain: IMFMediaType = MFCreateMediaType().map_err(be)?;
            ain.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                .map_err(be)?;
            ain.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)
                .map_err(be)?;
            ain.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
                .map_err(be)?;
            ain.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, snapeye_core::audio::RATE)
                .map_err(be)?;
            ain.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).map_err(be)?;
            ain.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4).map_err(be)?;
            ain.SetUINT32(
                &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                snapeye_core::audio::RATE * 4,
            )
            .map_err(be)?;
            writer.SetInputMediaType(s, &ain, None).map_err(be)?;
            audio_streams.push(s);
        }
        writer.BeginWriting().map_err(be)?;
        // Measured on Windows: the MP4 writer lists audio tracks in the reverse of the order the
        // streams were added, so a player's first audio track would be the second source. Hand
        // the streams out in reverse so track 0 in the file is the first source (system sound).
        audio_streams.reverse();
        Ok(Writer {
            writer,
            stream,
            audio_streams,
            _manager: manager,
        })
    }
}

/// The camera picture, shrunk and drawn into each recorded frame. A worker thread does the
/// shrinking whenever a new camera picture arrives, so the recording loop only has to upload.
struct Overlay {
    rect: Rect,
    scaled: Arc<Mutex<Option<Arc<Vec<u8>>>>>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Overlay {
    fn start(latest: Arc<camera::Latest>, rect: Rect, mirror: bool) -> Overlay {
        let scaled: Arc<Mutex<Option<Arc<Vec<u8>>>>> = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let (out, flag) = (scaled.clone(), stop.clone());
        let worker = std::thread::spawn(move || {
            let mut last = 0u64;
            while !flag.load(Ordering::SeqCst) {
                let seq = latest.seq();
                if seq == last {
                    std::thread::sleep(Duration::from_millis(4));
                    continue;
                }
                last = seq;
                if let Some(f) = latest.get() {
                    let px =
                        scale_bgra(&f.bgra, f.width, f.height, rect.width, rect.height, mirror);
                    if let Ok(mut g) = out.lock() {
                        *g = Some(Arc::new(px));
                    }
                }
            }
        });
        Overlay {
            rect,
            scaled,
            stop,
            worker: Some(worker),
        }
    }

    /// Draw the newest shrunk camera picture into `target` (a recording texture).
    fn draw(&self, ctx: &ID3D11DeviceContext, target: &ID3D11Texture2D) {
        let Some(px) = self.scaled.lock().ok().and_then(|g| g.clone()) else {
            return;
        };
        let r = self.rect;
        let region = D3D11_BOX {
            left: r.x as u32,
            top: r.y as u32,
            front: 0,
            right: r.x as u32 + r.width,
            bottom: r.y as u32 + r.height,
            back: 1,
        };
        // SAFETY: `px` holds exactly width x height BGRA pixels, matching the region.
        unsafe {
            ctx.UpdateSubresource(target, 0, Some(&region), px.as_ptr().cast(), r.width * 4, 0);
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.worker.take() {
            let _ = t.join();
        }
    }
}

pub struct WinRecording {
    stop: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
    started: Instant,
    thread: Option<JoinHandle<Result<RecordingSummary>>>,
}

impl Recording for WinRecording {
    fn stop(mut self: Box<Self>) -> Result<RecordingSummary> {
        self.stop.store(true, Ordering::SeqCst);
        match self.thread.take() {
            Some(t) => t
                .join()
                .unwrap_or_else(|_| Err(Error::Backend("the recording thread crashed".into()))),
            None => Err(Error::Backend("recording already stopped".into())),
        }
    }

    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    fn frames_written(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }
}

impl Drop for WinRecording {
    fn drop(&mut self) {
        // Never leave a recording running (and a file unfinished) if the caller lets go.
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub fn start(
    target: &CaptureTarget,
    path: &Path,
    options: &RecordOptions,
    hdr: HdrHandling,
) -> Result<Box<dyn Recording>> {
    options.validate()?;
    let setup = resolve(target)?;
    let (w, h) = (even(setup.crop.width), even(setup.crop.height));
    if w < 16 || h < 16 {
        return Err(Error::Backend("the area to record is too small".into()));
    }
    let stop = Arc::new(AtomicBool::new(false));
    let frames = Arc::new(AtomicU64::new(0));
    let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();
    let (stop2, frames2) = (stop.clone(), frames.clone());
    let (path, options) = (path.to_path_buf(), options.clone());
    let setup = Shared(setup);

    let thread = std::thread::spawn(move || {
        let setup = setup;
        let res = run(
            setup.0,
            path,
            options,
            hdr,
            (w, h),
            &stop2,
            &frames2,
            &ready_tx,
        );
        if let Err(e) = &res {
            // If setup failed the caller is still waiting for the ready signal.
            let _ = ready_tx.send(Err(Error::Backend(e.to_string())));
        }
        res
    });

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(Box::new(WinRecording {
            stop,
            frames,
            started: Instant::now(),
            thread: Some(thread),
        })),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(e)
        }
        Err(_) => Err(Error::Backend(
            "the recording thread stopped unexpectedly".into(),
        )),
    }
}

#[allow(clippy::too_many_arguments)]
fn run(
    setup: Setup,
    path: PathBuf,
    options: RecordOptions,
    _hdr: HdrHandling,
    (w, h): (u32, u32),
    stop: &AtomicBool,
    frames: &AtomicU64,
    ready: &mpsc::Sender<Result<()>>,
) -> Result<RecordingSummary> {
    // SAFETY: COM/Media Foundation lifetime for this thread; MFShutdown runs at the end.
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(be)?;
    }
    let result = record(&setup, &path, &options, (w, h), stop, frames, ready);
    // SAFETY: pairs with MFStartup above.
    unsafe {
        let _ = MFShutdown();
    }
    result
}

fn record(
    setup: &Setup,
    path: &Path,
    options: &RecordOptions,
    (w, h): (u32, u32),
    stop: &AtomicBool,
    frames: &AtomicU64,
    ready: &mpsc::Sender<Result<()>>,
) -> Result<RecordingSummary> {
    let (device, context) = create_device()?;
    // SAFETY: valid interfaces on a device we just created.
    unsafe {
        if let Ok(mt) = device.cast::<ID3D11Multithread>() {
            let _ = mt.SetMultithreadProtected(true);
        }
    }
    let dxgi: IDXGIDevice = device.cast().map_err(be)?;
    // SAFETY: `dxgi` is a valid DXGI device.
    let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }.map_err(be)?;
    let winrt_device: IDirect3DDevice = inspectable.cast().map_err(be)?;

    let kbps = options
        .bitrate_kbps
        .unwrap_or_else(|| auto_bitrate_kbps(w, h, options.fps));
    // Audio sources first, so a missing microphone fails the recording before anything is created.
    let mut warnings: Vec<String> = Vec::new();
    let mut sources: Vec<Source> = Vec::new();
    let mut kinds: Vec<Kind> = Vec::new();
    for (wanted, kind) in [
        (options.system_audio, Kind::System),
        (options.microphone, Kind::Microphone),
    ] {
        if !wanted {
            continue;
        }
        match Source::open(kind) {
            Ok(s) => {
                sources.push(s);
                kinds.push(kind);
            }
            Err(e) if options.audio_optional => {
                warnings.push(format!("{} audio skipped: {e}", kind.label()))
            }
            Err(e) => return Err(e),
        }
    }
    let mut tracks_wanted = if kinds.len() == 2 && options.separate_tracks {
        2
    } else {
        usize::from(!kinds.is_empty())
    };
    let make = |tracks: usize| {
        create_writer(
            &device,
            path,
            w,
            h,
            options.fps,
            kbps,
            options.hardware_encode,
            tracks,
        )
    };
    let writer = match make(tracks_wanted) {
        Ok(w) => w,
        // Some MP4 writers take only one audio stream: fall back to a single mixed track.
        Err(_) if tracks_wanted == 2 => {
            tracks_wanted = 1;
            make(1)?
        }
        Err(e) => return Err(e),
    };
    let writer: SharedWriter = Arc::new(Mutex::new(Shared(writer)));

    // The webcam, if asked for: open it now so a missing camera fails before recording starts.
    let webcam_start = Arc::new(AtomicI64::new(i64::MAX));
    let mut webcam: Option<(camera::Camera, Overlay, Option<FileWriter>, String)> = None;
    if let Some(wc) = &options.webcam {
        let (tx, rx) = FileWriter::channel();
        let cam = camera::open(&wc.camera, wc.separate_file.is_some().then_some(tx))?;
        let rect = overlay_rect(w, h, cam.width, cam.height, wc.corner, wc.size_fraction);
        let file = wc.separate_file.as_ref().map(|path| {
            FileWriter::start(
                path,
                cam.width,
                cam.height,
                cam.fps,
                webcam_start.clone(),
                rx,
            )
        });
        let label = format!("{} ({}x{})", cam.name, cam.width, cam.height);
        let overlay = Overlay::start(cam.latest.clone(), rect, wc.mirror);
        webcam = Some((cam, overlay, file, label));
    }

    // The latest frame the capture delivered, in a texture of the source's size.
    let (sw, sh) = setup.source;
    let latest = Shared(texture(&device, sw, sh)?);
    let have_frame = Arc::new(AtomicBool::new(false));

    // A display in HDR mode is asked for in SDR by the system (see HdrHandling): video
    // tone-mapping on the GPU comes later.
    let _ = setup.hdr_display;
    // A VR eye is drawn straight into `latest` on every tick; anything else comes from
    // Windows.Graphics.Capture, which fills `latest` as frames arrive.
    let vr_feed = match setup.vr_eye {
        Some(eye) => Some(super::vr::Feed::open(&device, eye)?),
        None => None,
    };
    let vr_target = match &vr_feed {
        Some(f) => Some(f.target(&latest.0)?),
        None => None,
    };
    let copy_lock = Arc::new(Mutex::new(()));
    let wgc = match &setup.item {
        Some(item) => Some(start_wgc(
            item,
            &winrt_device,
            (sw, sh),
            &context,
            &latest,
            &have_frame,
            &copy_lock,
            options.show_cursor,
        )?),
        None => None,
    };
    if let (Some(f), Some(t)) = (&vr_feed, &vr_target) {
        f.render(&context, t);
        have_frame.store(true, Ordering::SeqCst);
    }

    let waited = Instant::now();
    while !have_frame.load(Ordering::SeqCst) {
        if waited.elapsed() > FIRST_FRAME_TIMEOUT {
            if let Some(w) = wgc {
                w.close();
            }
            return Err(Error::Backend(
                "Windows delivered no frame to record (is the screen locked?)".into(),
            ));
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    // Recording has begun.
    let _ = ready.send(Ok(()));

    let ring: Vec<ID3D11Texture2D> = (0..RING)
        .map(|_| texture(&device, w, h))
        .collect::<Result<_>>()?;
    let crop = D3D11_BOX {
        left: setup.crop.x as u32,
        top: setup.crop.y as u32,
        front: 0,
        right: setup.crop.x as u32 + w,
        bottom: setup.crop.y as u32 + h,
        back: 1,
    };
    let tick = Duration::from_nanos(1_000_000_000 / u64::from(options.fps));
    let tick_100ns = 10_000_000i64 / i64::from(options.fps);
    let start = Instant::now();
    let start_100ns = audio::now_100ns();
    webcam_start.store(start_100ns, Ordering::SeqCst);
    let track_plan: Vec<Track> = match (kinds.len(), tracks_wanted) {
        (0, _) => Vec::new(),
        (2, 2) => vec![Track::Single(0), Track::Single(1)],
        (2, _) => vec![Track::Mixed(vec![0, 1])],
        _ => vec![Track::Single(0)],
    };
    let track_names: Vec<String> = match (kinds.len(), tracks_wanted) {
        (0, _) => Vec::new(),
        (2, 2) => vec!["system".into(), "microphone".into()],
        (2, _) => vec!["system + microphone".into()],
        _ => vec![kinds[0].label().into()],
    };
    let mut engine = None;
    if !sources.is_empty() {
        for s in &sources {
            s.start()?;
        }
        let streams = writer
            .lock()
            .map(|g| g.0.audio_streams.clone())
            .unwrap_or_default();
        let target = writer.clone();
        let audio_offset = i64::from(options.audio_offset_ms) * 10_000;
        engine = Some(audio::Engine::start(
            sources,
            track_plan,
            start_100ns,
            move |track, pts, dur, pcm| {
                // SAFETY: builds a sample around a copy of the PCM block and hands it to the writer.
                unsafe {
                    let sample = MFCreateSample().map_err(be)?;
                    let buffer = MFCreateMemoryBuffer(pcm.len() as u32).map_err(be)?;
                    let mut ptr = std::ptr::null_mut();
                    buffer.Lock(&mut ptr, None, None).map_err(be)?;
                    std::ptr::copy_nonoverlapping(pcm.as_ptr(), ptr, pcm.len());
                    buffer.Unlock().map_err(be)?;
                    buffer.SetCurrentLength(pcm.len() as u32).map_err(be)?;
                    sample.AddBuffer(&buffer).map_err(be)?;
                    sample
                        .SetSampleTime((pts + audio_offset).max(0))
                        .map_err(be)?;
                    sample.SetSampleDuration(dur).map_err(be)?;
                    let g = target
                        .lock()
                        .map_err(|_| Error::Backend("writer lock poisoned".into()))?;
                    g.0.writer.WriteSample(streams[track], &sample).map_err(be)
                }
            },
        ));
    }
    let (mut n, mut dropped) = (0u64, 0u64);
    let mut write_error: Option<Error> = None;

    while !stop.load(Ordering::SeqCst) {
        let due = start + tick * n as u32;
        let now = Instant::now();
        if due > now {
            let gap = due - now;
            if gap > Duration::from_millis(2) {
                std::thread::sleep(gap - Duration::from_millis(1));
            }
            while Instant::now() < due && !stop.load(Ordering::SeqCst) {
                std::hint::spin_loop();
            }
            if stop.load(Ordering::SeqCst) {
                break;
            }
        } else if now - due > tick * 2 {
            // Fell behind (a stall): skip the ticks we missed rather than racing to catch up.
            let missed = ((now - due).as_nanos() / tick.as_nanos()) as u64;
            dropped += missed;
            n += missed;
            continue;
        }

        let target = &ring[(n as usize) % RING];
        {
            let _g = copy_lock.lock();
            if let (Some(f), Some(t)) = (&vr_feed, &vr_target) {
                // The headset picture is drawn fresh for every video frame.
                f.render(&context, t);
            }
            // SAFETY: both textures belong to the multithread-protected device.
            unsafe { context.CopySubresourceRegion(target, 0, 0, 0, 0, &latest.0, 0, Some(&crop)) };
            if let Some((_, overlay, _, _)) = webcam.as_ref() {
                overlay.draw(&context, target);
            }
        }
        // SAFETY: the texture is a valid DXGI surface; the sample wraps it without copying.
        let wrote = unsafe {
            (|| -> windows::core::Result<()> {
                let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, target, 0, false)?;
                if let Ok(b2d) = buffer.cast::<IMF2DBuffer>() {
                    buffer.SetCurrentLength(b2d.GetContiguousLength()?)?;
                }
                let sample = MFCreateVideoSampleFromSurface(None)?;
                sample.AddBuffer(&buffer)?;
                sample.SetSampleTime(n as i64 * tick_100ns)?;
                sample.SetSampleDuration(tick_100ns)?;
                let g = writer
                    .lock()
                    .map_err(|_| windows::core::Error::from_hresult(windows::core::HRESULT(-1)))?;
                g.0.writer.WriteSample(g.0.stream, &sample)
            })()
        };
        match wrote {
            Ok(()) => {
                frames.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) => {
                write_error = Some(be(e));
                break;
            }
        }
        n += 1;
    }

    // Stop the camera, then let its own file finish (it ends when the camera stops sending).
    let (webcam_label, webcam_file, webcam_dropped) = match webcam.take() {
        Some((cam, _, file, label)) => {
            cam.stop();
            let (path, dropped) = match file {
                Some(f) => {
                    let r = f.finish();
                    (
                        options
                            .webcam
                            .as_ref()
                            .and_then(|w| w.separate_file.clone()),
                        match r {
                            Ok((_, d)) => d,
                            Err(e) => {
                                warnings.push(format!("webcam file: {e}"));
                                0
                            }
                        },
                    )
                }
                None => (None, 0),
            };
            (Some(label), path, dropped)
        }
        None => (None, None, 0),
    };
    // Stop audio first: it must not write after the file is finished.
    let silence_ms = engine.map_or(0, |e| {
        let ms = e.silence_ms.clone();
        e.finish();
        ms.load(Ordering::Relaxed)
    });
    if let Some(w) = wgc {
        w.close();
    }
    // SAFETY: finishes the MP4 (writes the index) and releases the file.
    let finalized = match writer.lock() {
        Ok(g) => unsafe { g.0.writer.Finalize() },
        Err(_) => Err(windows::core::Error::from_hresult(windows::core::HRESULT(
            -1,
        ))),
    };
    if let Some(e) = write_error {
        return Err(e);
    }
    finalized.map_err(|e| Error::Backend(format!("could not finish the video file: {e}")))?;

    let written = frames.load(Ordering::Relaxed);
    Ok(RecordingSummary {
        path: path.to_path_buf(),
        width: w,
        height: h,
        fps: options.fps,
        duration: Duration::from_nanos(tick.as_nanos() as u64 * (written + dropped)),
        frames: written,
        dropped,
        encoder: if options.hardware_encode {
            "H.264 (hardware if available)".into()
        } else {
            "H.264 (software)".into()
        },
        audio_tracks: track_names,
        audio_silence_ms: silence_ms,
        warnings,
        webcam: webcam_label,
        webcam_file,
        webcam_frames_dropped: webcam_dropped,
    })
}

/// A running Windows.Graphics.Capture session feeding the `latest` texture.
struct Wgc {
    pool: Direct3D11CaptureFramePool,
    session: windows::Graphics::Capture::GraphicsCaptureSession,
    token: i64,
}

impl Wgc {
    fn close(self) {
        let _ = self.pool.RemoveFrameArrived(self.token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

#[allow(clippy::too_many_arguments)]
fn start_wgc(
    item: &GraphicsCaptureItem,
    winrt_device: &IDirect3DDevice,
    (sw, sh): (u32, u32),
    context: &ID3D11DeviceContext,
    latest: &Shared<ID3D11Texture2D>,
    have_frame: &Arc<AtomicBool>,
    copy_lock: &Arc<Mutex<()>>,
    show_cursor: bool,
) -> Result<Wgc> {
    // A display in HDR mode is asked for in SDR by the system (see HdrHandling): video
    // tone-mapping on the GPU comes later.
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        winrt_device,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        3,
        windows::Graphics::SizeInt32 {
            Width: sw as i32,
            Height: sh as i32,
        },
    )
    .map_err(be)?;

    let handler_ctx = Shared(context.clone());
    let handler_latest = Shared(latest.0.clone());
    let (flag, lock) = (have_frame.clone(), copy_lock.clone());
    let token = pool
        .FrameArrived(&TypedEventHandler::new(
            move |p: windows::core::InRef<'_, Direct3D11CaptureFramePool>, _| {
                let Some(p) = p.as_ref() else {
                    return Ok(());
                };
                let Ok(frame) = p.TryGetNextFrame() else {
                    return Ok(());
                };
                if let Ok(surface) = frame.Surface() {
                    if let Ok(access) = surface.cast::<IDirect3DDxgiInterfaceAccess>() {
                        // SAFETY: the surface is a D3D11 texture on our device.
                        if let Ok(src) = unsafe { access.GetInterface::<ID3D11Texture2D>() } {
                            let _g = lock.lock();
                            let content = frame.ContentSize().unwrap_or_default();
                            let cw = (content.Width.max(0) as u32).min(sw);
                            let ch = (content.Height.max(0) as u32).min(sh);
                            let boxed = D3D11_BOX {
                                left: 0,
                                top: 0,
                                front: 0,
                                right: cw,
                                bottom: ch,
                                back: 1,
                            };
                            // SAFETY: both textures belong to the multithread-protected device.
                            unsafe {
                                handler_ctx.0.CopySubresourceRegion(
                                    &handler_latest.0,
                                    0,
                                    0,
                                    0,
                                    0,
                                    &src,
                                    0,
                                    Some(&boxed),
                                );
                            }
                            flag.store(true, Ordering::SeqCst);
                        }
                    }
                }
                let _ = frame.Close();
                Ok(())
            },
        ))
        .map_err(be)?;
    let session = pool.CreateCaptureSession(item).map_err(be)?;
    let _ = session.SetIsBorderRequired(false);
    let _ = session.SetIsCursorCaptureEnabled(show_cursor);
    session.StartCapture().map_err(be)?;
    Ok(Wgc {
        pool,
        session,
        token,
    })
}

#[allow(dead_code)]
fn _guid_is_used(_: GUID) {}
