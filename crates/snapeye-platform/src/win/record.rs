//! Screen recording: Windows.Graphics.Capture into GPU textures, paced at a
//! steady frame rate, encoded to H.264 in an MP4 by Media Foundation.
//!
//! Frames stay on the GPU from capture to encoder. Media Foundation's sink
//! writer converts BGRA to the encoder's input format and uses a hardware
//! encoder when the machine has one, Microsoft's software encoder otherwise.
//! The same capture and pacing code also feeds the replay buffer (see `replay.rs`).

use super::{
    audio::{self, Kind, Source, Track},
    camera::{self, FileWriter},
    monitors, windows_list,
};
use snapeye_core::{
    camera::{overlay_rect, scale_bgra},
    encoder::{self, EncoderInfo, EncoderProbe},
    game::Overhead,
    recording::{auto_bitrate_kbps, even, RecordOptions, Recording, RecordingSummary},
    CaptureTarget, Error, HdrHandling, Rect, Result,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::{
    core::{factory, Interface, GUID, PCWSTR, PWSTR},
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{FILETIME, HMODULE, HWND},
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
            IMF2DBuffer, IMFActivate, IMFDXGIDeviceManager, IMFMediaType, IMFSinkWriter,
            MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateAttributes, MFCreateDXGIDeviceManager,
            MFCreateDXGISurfaceBuffer, MFCreateMFByteStreamOnStream, MFCreateMediaType,
            MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
            MFCreateVideoSampleFromSurface, MFMediaType_Audio, MFMediaType_Video, MFShutdown,
            MFStartup, MFTEnumEx, MFT_FRIENDLY_NAME_Attribute, MFTranscodeContainerType_MPEG4,
            MFVideoFormat_ARGB32, MFVideoFormat_H264, MFVideoInterlace_Progressive, MFSTARTUP_FULL,
            MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER,
            MFT_REGISTER_TYPE_INFO, MF_LOW_LATENCY, MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION,
            MF_MT_AAC_PAYLOAD_TYPE, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
            MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
            MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
            MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
            MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SINK_WRITER_D3D_MANAGER,
            MF_SINK_WRITER_DISABLE_THROTTLING, MF_TRANSCODE_CONTAINERTYPE, MF_VERSION,
        },
        System::{
            Com::{
                CoInitializeEx, CoTaskMemFree, IStream, COINIT_MULTITHREADED, STATFLAG_NONAME,
                STATSTG, STREAM_SEEK_SET,
            },
            Threading::{
                GetCurrentProcess, GetPriorityClass, GetProcessTimes, SetPriorityClass,
                BELOW_NORMAL_PRIORITY_CLASS, PROCESS_CREATION_FLAGS,
            },
            WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
                RoInitialize, RO_INIT_MULTITHREADED,
            },
        },
        UI::Shell::SHCreateMemStream,
    },
};

const RING: usize = 8; // textures in flight between us and the encoder
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) fn be(e: windows::core::Error) -> Error {
    Error::Backend(format!("video recording failed: {e}"))
}

pub(super) fn pack(hi: u32, lo: u32) -> u64 {
    (u64::from(hi) << 32) | u64::from(lo)
}

/// A COM object we have checked is safe to use from several threads (D3D11
/// objects are free-threaded, and the device has multithread protection on).
pub(super) struct Shared<T>(pub T);
// SAFETY: only used for D3D11 interfaces created on a multithread-protected device.
unsafe impl<T> Send for Shared<T> {}
// SAFETY: as above.
unsafe impl<T> Sync for Shared<T> {}

pub(super) struct Setup {
    /// The Windows.Graphics.Capture item; `None` for a VR eye, which has its own feed.
    pub item: Option<GraphicsCaptureItem>,
    /// Record this eye of a VR headset instead.
    pub vr_eye: Option<snapeye_core::vr::Eye>,
    /// Size of what the capture item delivers.
    pub source: (u32, u32),
    /// Part of it to record.
    pub crop: Rect,
    pub hdr_display: bool,
}

pub(super) fn resolve(target: &CaptureTarget) -> Result<Setup> {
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
                // The feed already draws just the visible part, from the texture's top-left.
                source: (probe.crop.width, probe.crop.height),
                crop: Rect::new(0, 0, probe.crop.width, probe.crop.height),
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

pub(super) fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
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

pub(super) fn texture(device: &ID3D11Device, w: u32, h: u32) -> Result<ID3D11Texture2D> {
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

/// Where a writer puts its MP4.
pub(super) enum Target<'a> {
    File(&'a Path),
    /// A piece of the replay buffer: video only, kept in memory.
    Memory,
}

#[derive(Clone, Copy)]
pub(super) struct WriterSpec {
    pub w: u32,
    pub h: u32,
    pub fps: u32,
    pub kbps: u32,
    pub hardware: bool,
    pub audio_tracks: usize,
    /// Game mode on the processor: the simplest H.264 profile (no CABAC or B-frames), the cheapest
    /// for the software encoder.
    pub light: bool,
}

pub(super) struct Writer {
    pub writer: IMFSinkWriter,
    pub stream: u32,
    /// One stream per audio track, in track order.
    pub audio_streams: Vec<u32>,
    /// The memory the file is written into, for a `Target::Memory` writer.
    mem: Option<IStream>,
    _manager: IMFDXGIDeviceManager,
}

impl Writer {
    /// Finish the file; for a memory writer, hand back the finished MP4.
    pub fn finish(self) -> Result<Vec<u8>> {
        // SAFETY: finishes the MP4 (writes the index) and releases the file.
        unsafe { self.writer.Finalize() }
            .map_err(|e| Error::Backend(format!("could not finish the video file: {e}")))?;
        let Some(mem) = &self.mem else {
            return Ok(Vec::new());
        };
        let mut stat = STATSTG::default();
        // SAFETY: plain reads of a memory stream we own, into a buffer of the size it reports.
        unsafe {
            mem.Stat(&mut stat, STATFLAG_NONAME).map_err(be)?;
            mem.Seek(0, STREAM_SEEK_SET, None).map_err(be)?;
            let mut buf = vec![0u8; stat.cbSize as usize];
            let mut read = 0u32;
            mem.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut read))
                .ok()
                .map_err(be)?;
            buf.truncate(read as usize);
            Ok(buf)
        }
    }
}

pub(super) type SharedWriter = Arc<Mutex<Shared<Writer>>>;

/// Add AAC audio streams (16-bit PCM in) to a writer that has not begun writing.
pub(super) fn add_audio_streams(writer: &IMFSinkWriter, tracks: usize) -> Result<Vec<u32>> {
    let mut audio_streams = Vec::new();
    // SAFETY: Media Foundation setup with objects we own; every out-parameter is valid.
    unsafe {
        for _ in 0..tracks {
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
    }
    Ok(audio_streams)
}

pub(super) fn create_writer(
    device: &ID3D11Device,
    target: Target<'_>,
    spec: &WriterSpec,
) -> Result<Writer> {
    let WriterSpec {
        w,
        h,
        fps,
        kbps,
        hardware,
        audio_tracks,
        light,
    } = *spec;
    // SAFETY: Media Foundation setup with objects we own; every out-parameter is valid.
    unsafe {
        let mut token = 0u32;
        let mut manager: Option<IMFDXGIDeviceManager> = None;
        MFCreateDXGIDeviceManager(&mut token, &mut manager).map_err(be)?;
        let manager = manager.ok_or_else(|| Error::Backend("no DXGI device manager".into()))?;
        manager.ResetDevice(device, token).map_err(be)?;

        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 5).map_err(be)?;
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

        let mut mem = None;
        let writer = match target {
            Target::File(path) => {
                let wide: Vec<u16> = path
                    .as_os_str()
                    .to_string_lossy()
                    .encode_utf16()
                    .chain(Some(0))
                    .collect();
                MFCreateSinkWriterFromURL(PCWSTR(wide.as_ptr()), None, &attrs).map_err(|e| {
                    Error::Backend(format!("could not create {}: {e}", path.display()))
                })?
            }
            Target::Memory => {
                let stream = SHCreateMemStream(None)
                    .ok_or_else(|| Error::Backend("no memory for the replay buffer".into()))?;
                let bytes = MFCreateMFByteStreamOnStream(&stream).map_err(be)?;
                // Without a file name the container has to be named.
                attrs
                    .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)
                    .map_err(be)?;
                mem = Some(stream);
                MFCreateSinkWriterFromURL(PCWSTR::null(), &bytes, &attrs).map_err(be)?
            }
        };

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
        out.SetUINT32(&MF_MT_MPEG2_PROFILE, if light { 66 } else { 100 })
            .map_err(be)?; // Baseline when light, else High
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
        let mut audio_streams = add_audio_streams(&writer, audio_tracks)?;
        writer.BeginWriting().map_err(be)?;
        // Measured on Windows: the MP4 writer lists audio tracks in the reverse of the order the
        // streams were added, so a player's first audio track would be the second source. Hand
        // the streams out in reverse so track 0 in the file is the first source (system sound).
        audio_streams.reverse();
        Ok(Writer {
            writer,
            stream,
            audio_streams,
            mem,
            _manager: manager,
        })
    }
}

/// Hand one captured frame (a GPU texture) to the writer, stamped `time` for `duration`.
pub(super) fn write_frame(
    w: &Writer,
    target: &ID3D11Texture2D,
    time: i64,
    duration: i64,
) -> windows::core::Result<()> {
    // SAFETY: the texture is a valid DXGI surface; the sample wraps it without copying.
    unsafe {
        let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, target, 0, false)?;
        if let Ok(b2d) = buffer.cast::<IMF2DBuffer>() {
            buffer.SetCurrentLength(b2d.GetContiguousLength()?)?;
        }
        let sample = MFCreateVideoSampleFromSurface(None)?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(time)?;
        sample.SetSampleDuration(duration)?;
        w.writer.WriteSample(w.stream, &sample)
    }
}

// ---------------------------------------------------------------- choosing the encoder

/// The real machine behind `snapeye_core::encoder`: the GPU encoders Media Foundation lists,
/// and Microsoft's software encoder. Media Foundation chooses among the GPU encoders itself, so
/// "start" means: can a writer be set up with GPU encoding allowed at all.
struct Probe<'a> {
    device: &'a ID3D11Device,
    spec: WriterSpec,
    /// Why a kind of encoder (GPU or not) failed, so the same attempt is not repeated.
    failed: HashMap<bool, String>,
}

/// Names of the GPU H.264 encoders on this machine.
fn gpu_encoder_names() -> windows::core::Result<Vec<String>> {
    let info = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_H264,
    };
    let mut names = Vec::new();
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: the list is allocated by Media Foundation; each entry is taken (and so released)
    // once, then the array itself is freed.
    unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
            None,
            Some(&info),
            &mut list,
            &mut count,
        )?;
        for i in 0..count as usize {
            let Some(activate) = (*list.add(i)).take() else {
                continue;
            };
            let (mut p, mut len) = (PWSTR::null(), 0u32);
            let name = if activate
                .GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut p, &mut len)
                .is_ok()
            {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const _));
                s
            } else {
                "GPU video encoder".to_owned()
            };
            names.push(name);
        }
        if !list.is_null() {
            CoTaskMemFree(Some(list as *const _));
        }
    }
    Ok(names)
}

impl EncoderProbe for Probe<'_> {
    fn encoders(&mut self) -> Vec<EncoderInfo> {
        let mut all = match gpu_encoder_names() {
            Ok(names) => names.iter().map(|n| EncoderInfo::hardware(n)).collect(),
            // Could not even ask: let Media Foundation decide, as it always did.
            Err(_) => vec![EncoderInfo::hardware("GPU encoder chosen by Windows")],
        };
        // For tests on a machine with no GPU: pretend one exists and cannot start, to see the
        // fall-back to the software encoder through the real recorder.
        if std::env::var_os("SNAPEYE_TEST_BROKEN_GPU_ENCODER").is_some() {
            all.push(EncoderInfo::hardware("Test GPU Encoder"));
        }
        all.push(EncoderInfo::software("Microsoft H.264 Encoder MFT"));
        all
    }

    fn try_start(&mut self, e: &EncoderInfo) -> std::result::Result<(), String> {
        if e.name == "Test GPU Encoder" {
            return Err("simulated failure".into());
        }
        if let Some(why) = self.failed.get(&e.hardware) {
            return Err(why.clone());
        }
        let spec = WriterSpec {
            hardware: e.hardware,
            audio_tracks: 0,
            ..self.spec
        };
        // A throwaway writer into memory is the cheapest honest test: it sets the encoder up the
        // way a recording would, and fails the same way.
        match create_writer(self.device, Target::Memory, &spec) {
            Ok(_) => Ok(()),
            Err(err) => {
                let why = err.to_string();
                self.failed.insert(e.hardware, why.clone());
                Err(why)
            }
        }
    }
}

/// The frame rate to record at. Game mode with no GPU encoder (the processor would do all the
/// encoding) records at half the rate at most: it is the cheapest thing left to give a game.
pub(super) fn effective_fps(options: &RecordOptions, gpu_encoder: bool) -> u32 {
    snapeye_core::game::effective_fps(options.game_mode, options.fps, gpu_encoder)
}

/// What `choose_encoder` decided.
pub(super) struct Chosen {
    pub hardware: bool,
    pub label: String,
    pub warning: Option<String>,
}

pub(super) fn choose_encoder(
    device: &ID3D11Device,
    spec: &WriterSpec,
    prefer_hardware: bool,
) -> Result<Chosen> {
    let mut probe = Probe {
        device,
        spec: *spec,
        failed: HashMap::new(),
    };
    match encoder::select(&mut probe, prefer_hardware) {
        Ok(s) => Ok(Chosen {
            hardware: s.chosen.hardware,
            label: s.label(),
            warning: s.warning(),
        }),
        // The trial itself failing must never stop a recording that would work: leave the choice
        // to Media Foundation as before; if recording really cannot start, creating the real
        // writer says why.
        Err(e) => Ok(Chosen {
            hardware: prefer_hardware,
            label: "H.264 (encoder chosen by Windows)".into(),
            warning: Some(format!("could not test the video encoders first: {e}")),
        }),
    }
}

// ---------------------------------------------------------------- game mode

/// Lowers this program's priority below the game's while it records, and restores it after.
pub(super) struct PriorityGuard(Option<u32>);

impl PriorityGuard {
    pub fn below_normal() -> PriorityGuard {
        // SAFETY: the pseudo-handle of this process is always valid.
        unsafe {
            let h = GetCurrentProcess();
            let before = GetPriorityClass(h);
            if before != 0 && SetPriorityClass(h, BELOW_NORMAL_PRIORITY_CLASS).is_ok() {
                return PriorityGuard(Some(before));
            }
        }
        PriorityGuard(None)
    }
}

impl Drop for PriorityGuard {
    fn drop(&mut self) {
        if let Some(before) = self.0.take() {
            // SAFETY: as above.
            unsafe {
                let _ = SetPriorityClass(GetCurrentProcess(), PROCESS_CREATION_FLAGS(before));
            }
        }
    }
}

/// Processor time this program has used so far (all its threads).
pub(super) fn process_cpu_time() -> Duration {
    let ticks = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    let (mut c, mut e, mut k, mut u) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: valid out-parameters for this process.
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) };
    if ok.is_err() {
        return Duration::ZERO;
    }
    Duration::from_nanos((ticks(k) + ticks(u)) * 100)
}

/// A measuring tape for what the recorder costs, started when recording begins.
pub(super) struct Meter {
    cpu0: Duration,
    wall0: Instant,
}

impl Meter {
    pub fn start() -> Meter {
        Meter {
            cpu0: process_cpu_time(),
            wall0: Instant::now(),
        }
    }

    pub fn read(&self) -> Overhead {
        Overhead::from_times(
            process_cpu_time().saturating_sub(self.cpu0),
            self.wall0.elapsed(),
        )
    }
}

/// The camera picture, shrunk and drawn into each recorded frame. A worker thread does the
/// shrinking whenever a new camera picture arrives, so the recording loop only has to upload.
pub(super) struct Overlay {
    rect: Rect,
    scaled: Arc<Mutex<Option<Arc<Vec<u8>>>>>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Overlay {
    pub fn start(latest: Arc<camera::Latest>, rect: Rect, mirror: bool) -> Overlay {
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
    pub fn draw(&self, ctx: &ID3D11DeviceContext, target: &ID3D11Texture2D) {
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

// ---------------------------------------------------------------- the capture

/// A running capture of one target: the newest frame is kept in `latest`, and a pacing loop
/// copies it out at a steady rate.
pub(super) struct CaptureRig {
    pub context: ID3D11DeviceContext,
    wgc: Mutex<Option<Wgc>>,
    /// A VR eye is drawn straight into `latest` on every tick.
    vr_feed: Option<super::vr::Feed>,
    vr_target: Option<super::vr::Target>,
    latest: Shared<ID3D11Texture2D>,
    copy_lock: Arc<Mutex<()>>,
    ring: Vec<ID3D11Texture2D>,
    crop: D3D11_BOX,
}

impl CaptureRig {
    /// Start capturing and wait for the first frame, so a recording only "starts" once there is
    /// something to record.
    pub fn start(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        setup: &Setup,
        options: &RecordOptions,
        (w, h): (u32, u32),
    ) -> Result<CaptureRig> {
        let dxgi: IDXGIDevice = device.cast().map_err(be)?;
        // SAFETY: `dxgi` is a valid DXGI device.
        let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }.map_err(be)?;
        let winrt_device: IDirect3DDevice = inspectable.cast().map_err(be)?;

        // The latest frame the capture delivered, in a texture of the source's size.
        let (sw, sh) = setup.source;
        let latest = Shared(texture(device, sw, sh)?);
        let have_frame = Arc::new(AtomicBool::new(false));

        // A display in HDR mode is asked for in SDR by the system (see HdrHandling): video
        // tone-mapping on the GPU comes later.
        let _ = setup.hdr_display;
        // A VR eye is drawn straight into `latest` on every tick; anything else comes from
        // Windows.Graphics.Capture, which fills `latest` as frames arrive.
        let vr_feed = match setup.vr_eye {
            Some(eye) => Some(super::vr::Feed::open(device, eye)?),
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
                context,
                &latest,
                &have_frame,
                &copy_lock,
                options.show_cursor,
            )?),
            None => None,
        };
        if let (Some(f), Some(t)) = (&vr_feed, &vr_target) {
            f.render(context, t);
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

        let ring: Vec<ID3D11Texture2D> = (0..RING)
            .map(|_| texture(device, w, h))
            .collect::<Result<_>>()?;
        let crop = D3D11_BOX {
            left: setup.crop.x as u32,
            top: setup.crop.y as u32,
            front: 0,
            right: setup.crop.x as u32 + w,
            bottom: setup.crop.y as u32 + h,
            back: 1,
        };
        Ok(CaptureRig {
            context: context.clone(),
            wgc: Mutex::new(wgc),
            vr_feed,
            vr_target,
            latest,
            copy_lock,
            ring,
            crop,
        })
    }

    pub fn stop(&self) {
        if let Some(w) = self.wgc.lock().ok().and_then(|mut g| g.take()) {
            w.close();
        }
    }
}

/// The clock of a recording.
pub(super) struct Pace {
    pub tick: Duration,
    pub tick_100ns: i64,
    pub start: Instant,
    /// Wait out the last millisecond before a frame by spinning: steadier timing, but it keeps a
    /// core busy. Off in game mode.
    pub spin: bool,
}

impl Pace {
    pub fn new(fps: u32, spin: bool) -> Pace {
        Pace {
            tick: Duration::from_nanos(1_000_000_000 / u64::from(fps)),
            tick_100ns: 10_000_000i64 / i64::from(fps),
            start: Instant::now(),
            spin,
        }
    }
}

/// Take a copy of the newest frame at every tick until `stop`, and hand it to `submit` (with the
/// tick number). Returns the tick reached, the ticks skipped because the recorder fell behind,
/// and the error that ended it early, if any.
pub(super) fn run_paced<F>(
    rig: &CaptureRig,
    overlay: Option<&Overlay>,
    pace: &Pace,
    stop: &AtomicBool,
    mut submit: F,
) -> (u64, u64, Option<Error>)
where
    F: FnMut(u64, &ID3D11Texture2D) -> Result<()>,
{
    let (tick, start) = (pace.tick, pace.start);
    let (mut n, mut dropped) = (0u64, 0u64);
    while !stop.load(Ordering::SeqCst) {
        let due = start + tick * n as u32;
        let now = Instant::now();
        if due > now {
            let gap = due - now;
            if pace.spin {
                if gap > Duration::from_millis(2) {
                    std::thread::sleep(gap - Duration::from_millis(1));
                }
                while Instant::now() < due && !stop.load(Ordering::SeqCst) {
                    std::hint::spin_loop();
                }
            } else {
                std::thread::sleep(gap);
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

        let target = &rig.ring[(n as usize) % RING];
        {
            let _g = rig.copy_lock.lock();
            if let (Some(f), Some(t)) = (&rig.vr_feed, &rig.vr_target) {
                // The headset picture is drawn fresh for every video frame.
                f.render(&rig.context, t);
            }
            // SAFETY: both textures belong to the multithread-protected device.
            unsafe {
                rig.context.CopySubresourceRegion(
                    target,
                    0,
                    0,
                    0,
                    0,
                    &rig.latest.0,
                    0,
                    Some(&rig.crop),
                )
            };
            if let Some(o) = overlay {
                o.draw(&rig.context, target);
            }
        }
        if let Err(e) = submit(n, target) {
            return (n, dropped, Some(e));
        }
        n += 1;
    }
    (n, dropped, None)
}

/// A device with the multithread protection the capture callbacks rely on.
pub(super) fn create_protected_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (device, context) = create_device()?;
    // SAFETY: valid interfaces on a device we just created.
    unsafe {
        if let Ok(mt) = device.cast::<ID3D11Multithread>() {
            let _ = mt.SetMultithreadProtected(true);
        }
    }
    Ok((device, context))
}

/// The sound sources a recording asked for. A source that is missing fails the recording, unless
/// the sound was on by default rather than asked for by name.
pub(super) struct AudioSetup {
    pub sources: Vec<Source>,
    pub kinds: Vec<Kind>,
    pub warnings: Vec<String>,
}

pub(super) fn open_audio(options: &RecordOptions) -> Result<AudioSetup> {
    let mut a = AudioSetup {
        sources: Vec::new(),
        kinds: Vec::new(),
        warnings: Vec::new(),
    };
    // One application's sound takes the place of everything the computer plays.
    let first = match &options.audio_app {
        Some(app) => Some((Kind::App, Some(app.clone()))),
        None => options.system_audio.then_some((Kind::System, None)),
    };
    let wanted = first
        .into_iter()
        .chain(options.microphone.then_some((Kind::Microphone, None)));
    for (kind, app) in wanted {
        let opened = match &app {
            Some(app) => super::apps::resolve(app).and_then(Source::open_app),
            None => Source::open(kind),
        };
        match opened {
            Ok(s) => {
                let s = if kind == Kind::Microphone && options.clean_microphone {
                    s.with_cleanup()
                } else {
                    s
                };
                a.sources.push(s);
                a.kinds.push(kind);
            }
            // A named application that is not there is never silently skipped.
            Err(e) if options.audio_optional && app.is_none() => a
                .warnings
                .push(format!("{} audio skipped: {e}", kind.label())),
            Err(e) => return Err(e),
        }
    }
    Ok(a)
}

/// What goes on each audio track, and what to call them in the summary.
pub(super) fn plan_tracks(kinds: &[Kind], tracks_wanted: usize) -> (Vec<Track>, Vec<String>) {
    match (kinds.len(), tracks_wanted) {
        (0, _) => (Vec::new(), Vec::new()),
        (2, 2) => (
            vec![Track::Single(0), Track::Single(1)],
            vec![kinds[0].label().into(), kinds[1].label().into()],
        ),
        (2, _) => (
            vec![Track::Mixed(vec![0, 1])],
            vec![format!("{} + {}", kinds[0].label(), kinds[1].label())],
        ),
        _ => (vec![Track::Single(0)], vec![kinds[0].label().into()]),
    }
}

// ---------------------------------------------------------------- a recording to a file

pub struct WinRecording {
    stop: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
    started: Instant,
    meter: Meter,
    thread: Option<JoinHandle<Result<RecordingSummary>>>,
    /// Held while recording in game mode; restores the priority afterwards.
    _priority: Option<PriorityGuard>,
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

    fn overhead(&self) -> Option<Overhead> {
        Some(self.meter.read())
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

/// The size to record (rounded down to even) for a resolved target.
pub(super) fn recorded_size(setup: &Setup) -> Result<(u32, u32)> {
    let (w, h) = (even(setup.crop.width), even(setup.crop.height));
    if w < 16 || h < 16 {
        return Err(Error::Backend("the area to record is too small".into()));
    }
    Ok((w, h))
}

pub fn start(
    target: &CaptureTarget,
    path: &Path,
    options: &RecordOptions,
    hdr: HdrHandling,
) -> Result<Box<dyn Recording>> {
    options.validate()?;
    let setup = resolve(target)?;
    let (w, h) = recorded_size(&setup)?;
    let priority = options.game_mode.then(PriorityGuard::below_normal);
    let stop = Arc::new(AtomicBool::new(false));
    let frames = Arc::new(AtomicU64::new(0));
    let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();
    let (stop2, frames2) = (stop.clone(), frames.clone());
    let (path, options) = (path.to_path_buf(), options.clone());
    let setup = Shared(setup);
    let meter = Meter::start();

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
            meter,
            thread: Some(thread),
            _priority: priority,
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

/// Media Foundation and COM for the length of `f`, on this thread.
pub(super) fn with_media_foundation<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    // SAFETY: COM/Media Foundation lifetime for this thread; MFShutdown runs at the end.
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(be)?;
    }
    let result = f();
    // SAFETY: pairs with MFStartup above.
    unsafe {
        let _ = MFShutdown();
    }
    result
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
    with_media_foundation(|| record(&setup, &path, &options, (w, h), stop, frames, ready))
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
    let (device, context) = create_protected_device()?;

    let kbps = options
        .bitrate_kbps
        .unwrap_or_else(|| auto_bitrate_kbps(w, h, options.fps));
    // Audio sources first, so a missing microphone fails the recording before anything is created.
    let AudioSetup {
        sources,
        kinds,
        mut warnings,
    } = open_audio(options)?;
    let mut tracks_wanted = if kinds.len() == 2 && options.separate_tracks {
        2
    } else {
        usize::from(!kinds.is_empty())
    };
    let spec = WriterSpec {
        w,
        h,
        fps: options.fps,
        kbps,
        hardware: options.hardware_encode,
        audio_tracks: tracks_wanted,
        light: false,
    };
    // Decide GPU or software encoding up front, with a note if a GPU encoder was wanted and broke.
    let chosen = choose_encoder(&device, &spec, options.hardware_encode)?;
    warnings.extend(chosen.warning.clone());
    let fps = effective_fps(options, chosen.hardware);
    if fps != options.fps {
        warnings.push(format!(
            "game mode: no GPU encoder is available, so recording at {fps} fps to spare the processor"
        ));
    }
    let kbps = options
        .bitrate_kbps
        .unwrap_or_else(|| auto_bitrate_kbps(w, h, fps));
    let spec = WriterSpec { fps, kbps, ..spec };
    let make = |tracks: usize| {
        create_writer(
            &device,
            Target::File(path),
            &WriterSpec {
                hardware: chosen.hardware,
                audio_tracks: tracks,
                light: options.game_mode && !chosen.hardware,
                ..spec
            },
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

    let rig = CaptureRig::start(&device, &context, setup, options, (w, h))?;

    // Recording has begun.
    let _ = ready.send(Ok(()));

    let pace = Pace::new(fps, !options.game_mode);
    let start_100ns = audio::now_100ns();
    webcam_start.store(start_100ns, Ordering::SeqCst);
    let (track_plan, track_names) = plan_tracks(&kinds, tracks_wanted);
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
        let tap = options.audio_tap.clone();
        engine = Some(audio::Engine::start(
            sources,
            track_plan,
            start_100ns,
            move |track, pts, dur, pcm| {
                if let Some(t) = &tap {
                    (t.0)(track, pts, pcm);
                }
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

    let overlay = webcam.as_ref().map(|(_, o, _, _)| o);
    let (n, dropped, write_error) = run_paced(&rig, overlay, &pace, stop, |n, target| {
        let g = writer
            .lock()
            .map_err(|_| Error::Backend("writer lock poisoned".into()))?;
        write_frame(&g.0, target, n as i64 * pace.tick_100ns, pace.tick_100ns).map_err(be)?;
        frames.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    let _ = n;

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
    rig.stop();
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
        fps,
        duration: Duration::from_nanos(pace.tick.as_nanos() as u64 * (written + dropped)),
        frames: written,
        dropped,
        encoder: chosen.label,
        audio_tracks: track_names,
        audio_silence_ms: silence_ms,
        warnings,
        webcam: webcam_label,
        webcam_file,
        webcam_frames_dropped: webcam_dropped,
    })
}

/// A running Windows.Graphics.Capture session feeding the `latest` texture.
pub(super) struct Wgc {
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
