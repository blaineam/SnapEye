//! Media glue for Studio's video engine (`studio-video`): an MP4 writer and reader over Media
//! Foundation for ISO and program recording and the re-render, the cameras (capture cards are
//! cameras to Windows), and output windows for the program, preview and monitor screens.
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
            CMSH264DecoderMFT, IMFMediaType, IMFSinkWriter, IMFSourceReader, IMFTransform,
            MFAudioFormat_AAC, MFAudioFormat_Float, MFAudioFormat_PCM, MFCreateAttributes,
            MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
            MFCreateSourceReaderFromURL, MFMediaType_Audio, MFMediaType_Video, MFShutdown,
            MFStartup, MFVideoFormat_ARGB32, MFVideoFormat_H264, MFVideoFormat_NV12,
            MFVideoFormat_RGB32, MFVideoInterlace_Progressive, MFSTARTUP_FULL,
            MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_START_OF_STREAM,
            MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES,
            MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE, MF_LOW_LATENCY,
            MF_MT_AAC_PAYLOAD_TYPE, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
            MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
            MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
            MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO,
            MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SOURCE_READERF_ENDOFSTREAM,
            MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_VERSION,
        },
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED},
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
const FIRST_AUDIO: u32 = 0xFFFF_FFFD;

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
    audio: Option<AudioStream>,
}

/// The AAC stream of a file: its index in the sink writer and what has gone into it.
struct AudioStream {
    index: u32,
    rate: u32,
    channels: u8,
    frames: u64,
}

// SAFETY: the sink writer is created and used from one thread at a time (the owner moves it
// whole); Media Foundation objects created in the multithreaded apartment are free-threaded.
unsafe impl Send for Mp4Writer {}

impl Mp4Writer {
    pub fn create(path: &Path, width: u32, height: u32, fps: u32, hardware: bool) -> Result<Self> {
        Self::create_with_audio(path, width, height, fps, hardware, None)
    }

    /// As [`Mp4Writer::create`], with an AAC audio stream (`rate`, `channels`) when given. A file
    /// with an audio stream must get audio (silence is written at the end if none came), because
    /// the sink writer refuses a stream that never received a sample.
    pub fn create_with_audio(
        path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        hardware: bool,
        audio: Option<(u32, u8)>,
    ) -> Result<Self> {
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
            let audio = match audio {
                Some((rate, channels)) => {
                    let ch = u32::from(channels);
                    let out: IMFMediaType = MFCreateMediaType().map_err(be)?;
                    out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                        .map_err(be)?;
                    out.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)
                        .map_err(be)?;
                    out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
                        .map_err(be)?;
                    out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)
                        .map_err(be)?;
                    out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, ch).map_err(be)?;
                    out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16_000)
                        .map_err(be)?;
                    out.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0).map_err(be)?;
                    let index = writer.AddStream(&out).map_err(be)?;
                    let inp: IMFMediaType = MFCreateMediaType().map_err(be)?;
                    inp.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                        .map_err(be)?;
                    inp.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)
                        .map_err(be)?;
                    inp.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
                        .map_err(be)?;
                    inp.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)
                        .map_err(be)?;
                    inp.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, ch).map_err(be)?;
                    inp.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, ch * 2)
                        .map_err(be)?;
                    inp.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate * ch * 2)
                        .map_err(be)?;
                    writer.SetInputMediaType(index, &inp, None).map_err(be)?;
                    Some(AudioStream {
                        index,
                        rate,
                        channels,
                        frames: 0,
                    })
                }
                None => None,
            };
            writer.BeginWriting().map_err(be)?;
            Ok(Mp4Writer {
                writer,
                stream,
                width: ew,
                height: eh,
                frame_100ns: 10_000_000 / i64::from(fps.max(1)),
                last: -1,
                frames: 0,
                audio,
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

    /// Whether the file has an audio stream.
    pub fn has_audio(&self) -> bool {
        self.audio.is_some()
    }

    /// Append interleaved float audio at the stream's rate and channel count; the sample time is
    /// the position after what was written before (the caller delivers gap-free blocks).
    pub fn write_audio_f32(&mut self, interleaved: &[f32]) -> Result<()> {
        let Some(a) = &mut self.audio else {
            return Ok(());
        };
        let frames = (interleaved.len() / usize::from(a.channels.max(1))) as u64;
        if frames == 0 {
            return Ok(());
        }
        let mut pcm = Vec::with_capacity(interleaved.len() * 2);
        for v in interleaved {
            pcm.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
        let at = (a.frames as i128 * 10_000_000 / i128::from(a.rate)) as i64;
        let dur = (frames as i128 * 10_000_000 / i128::from(a.rate)) as i64;
        let index = a.index;
        a.frames += frames;
        // SAFETY: the buffer is locked for the copy and unlocked before use.
        unsafe {
            let buf = MFCreateMemoryBuffer(pcm.len() as u32).map_err(be)?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None).map_err(be)?;
            std::ptr::copy_nonoverlapping(pcm.as_ptr(), p, pcm.len());
            buf.Unlock().map_err(be)?;
            buf.SetCurrentLength(pcm.len() as u32).map_err(be)?;
            let sample = MFCreateSample().map_err(be)?;
            sample.AddBuffer(&buf).map_err(be)?;
            sample.SetSampleTime(at).map_err(be)?;
            sample.SetSampleDuration(dur).map_err(be)?;
            self.writer.WriteSample(index, &sample).map_err(be)?;
        }
        Ok(())
    }

    /// Finish the file; returns the number of pictures written.
    pub fn finish(mut self) -> Result<u64> {
        // The sink writer refuses a stream that never got a sample: a file made with an audio
        // stream but no audio gets a tenth of a second of silence.
        if let Some(a) = &self.audio {
            if a.frames == 0 {
                let n = (a.rate / 10) as usize * usize::from(a.channels);
                self.write_audio_f32(&vec![0.0; n])?;
            }
        }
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

/// Decode a file's AAC track to interleaved 32-bit float at its own rate and channel count.
/// `None` when the file has no audio track.
pub fn read_audio_f32(path: &Path) -> Result<Option<(u32, u8, Vec<f32>)>> {
    // SAFETY: Media Foundation setup with checked results; buffers are locked only while copied.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(be)?;
        let w = wide(path);
        let reader = MFCreateSourceReaderFromURL(PCWSTR(w.as_ptr()), None)
            .map_err(|e| Error::Backend(format!("could not open {}: {e}", path.display())))?;
        let mt: IMFMediaType = MFCreateMediaType().map_err(be)?;
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(be)?;
        mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)
            .map_err(be)?;
        if reader.SetCurrentMediaType(FIRST_AUDIO, None, &mt).is_err() {
            let _ = MFShutdown();
            return Ok(None);
        }
        let cur = reader.GetCurrentMediaType(FIRST_AUDIO).map_err(be)?;
        let rate = cur
            .GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
            .unwrap_or(48_000);
        let channels = cur.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2) as u8;
        let mut out = Vec::new();
        loop {
            let (mut flags, mut ts) = (0u32, 0i64);
            let mut sample = None;
            reader
                .ReadSample(
                    FIRST_AUDIO,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )
                .map_err(be)?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let buf = sample.ConvertToContiguousBuffer().map_err(be)?;
            let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
            buf.Lock(&mut ptr, None, Some(&mut len)).map_err(be)?;
            let bytes = std::slice::from_raw_parts(ptr, len as usize);
            out.extend(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b)),
            );
            let _ = buf.Unlock();
        }
        let _ = MFShutdown();
        Ok(Some((rate, channels, out)))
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

/// A window that shows pictures handed to it (program, preview, a monitor screen).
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

// ---- live H.264 decoding ----------------------------------------------------------------------

/// A decoded picture: top-down BGRA, tightly packed, alpha 255.
pub struct LivePicture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// The Media Foundation H.264 decoder for a live stream: whole access units in (Annex-B), pictures
/// out. One decoder per picture size; make a new one when the stream's size changes. `display` is
/// the picture's real size from the stream's parameter set (the decoder codes in whole 16-pixel
/// macroblocks and may hand over the padded size).
pub struct LiveH264Decoder {
    mft: IMFTransform,
    display: (u32, u32),
    /// Size and stride of the decoder's output buffers.
    coded: (u32, u32),
    stride: u32,
    out_size: u32,
    provides: bool,
    sent: u64,
}

// SAFETY: the transform is used from one thread at a time (the engine's receive loop).
unsafe impl Send for LiveH264Decoder {}

impl LiveH264Decoder {
    /// Is the Microsoft H.264 decoder installed? (Server editions without the desktop experience
    /// codec pack lack it.)
    pub fn available() -> bool {
        Self::create((64, 64)).is_ok()
    }

    pub fn create(display: (u32, u32)) -> Result<Self> {
        // SAFETY: Media Foundation setup; every result is checked.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(be)?;
            let mft: IMFTransform =
                CoCreateInstance(&CMSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| Error::Backend(format!("no H.264 decoder: {e}")))?;
            if let Ok(attrs) = mft.GetAttributes() {
                let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            }
            let inp: IMFMediaType = MFCreateMediaType().map_err(be)?;
            inp.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(be)?;
            inp.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .map_err(be)?;
            inp.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(be)?;
            inp.SetUINT64(&MF_MT_FRAME_SIZE, pack(display.0, display.1))
                .map_err(be)?;
            mft.SetInputType(0, &inp, 0).map_err(be)?;
            let mut d = LiveH264Decoder {
                mft,
                display,
                coded: (0, 0),
                stride: 0,
                out_size: 0,
                provides: false,
                sent: 0,
            };
            d.choose_output()?;
            d.mft
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                .map_err(be)?;
            d.mft
                .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
                .map_err(be)?;
            Ok(d)
        }
    }

    /// Pick NV12 as the output and read back the size and stride it will use.
    #[allow(unsafe_op_in_unsafe_fn)] // the whole body is Media Foundation calls with checked results
    unsafe fn choose_output(&mut self) -> Result<()> {
        let mut i = 0;
        loop {
            let t = self
                .mft
                .GetOutputAvailableType(0, i)
                .map_err(|_| Error::Backend("the decoder offers no NV12 output".into()))?;
            if t.GetGUID(&MF_MT_SUBTYPE).ok() == Some(MFVideoFormat_NV12) {
                self.mft.SetOutputType(0, &t, 0).map_err(be)?;
                break;
            }
            i += 1;
        }
        let cur = self.mft.GetOutputCurrentType(0).map_err(be)?;
        let packed = cur.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
        let (w, h) = ((packed >> 32) as u32, packed as u32);
        self.coded = if w == 0 { self.display } else { (w, h) };
        self.stride = cur
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .ok()
            .map(|s| (s as i32).unsigned_abs())
            .filter(|s| *s >= self.coded.0)
            .unwrap_or(self.coded.0);
        let info = self.mft.GetOutputStreamInfo(0).map_err(be)?;
        self.provides = info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0;
        self.out_size = info.cbSize.max(self.stride * self.coded.1 * 3 / 2);
        Ok(())
    }

    /// Feed one access unit (Annex-B); returns every picture it completed (usually 0 or 1: the
    /// decoder may hold the first picture until it has seen the next).
    pub fn push(&mut self, au: &[u8], pts_100ns: i64) -> Result<Vec<LivePicture>> {
        let mut out = Vec::new();
        // SAFETY: buffers are locked only while copied; the transform is ours alone.
        unsafe {
            let buf = MFCreateMemoryBuffer(au.len() as u32).map_err(be)?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None).map_err(be)?;
            std::ptr::copy_nonoverlapping(au.as_ptr(), p, au.len());
            buf.Unlock().map_err(be)?;
            buf.SetCurrentLength(au.len() as u32).map_err(be)?;
            let sample = MFCreateSample().map_err(be)?;
            sample.AddBuffer(&buf).map_err(be)?;
            sample.SetSampleTime(pts_100ns).map_err(be)?;
            match self.mft.ProcessInput(0, &sample, 0) {
                Ok(()) => {}
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => {}
                Err(e) => return Err(be(e)),
            }
            self.sent += 1;
            loop {
                let own = if self.provides {
                    None
                } else {
                    let b = MFCreateMemoryBuffer(self.out_size).map_err(be)?;
                    let s = MFCreateSample().map_err(be)?;
                    s.AddBuffer(&b).map_err(be)?;
                    Some(s)
                };
                let mut data = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: std::mem::ManuallyDrop::new(own),
                    dwStatus: 0,
                    pEvents: std::mem::ManuallyDrop::new(None),
                }];
                let mut status = 0u32;
                let r = self.mft.ProcessOutput(0, &mut data, &mut status);
                let sample = std::mem::ManuallyDrop::take(&mut data[0].pSample);
                let _ = std::mem::ManuallyDrop::take(&mut data[0].pEvents);
                match r {
                    Ok(()) => {
                        if let Some(s) = sample {
                            out.push(self.picture(&s)?);
                        }
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        self.choose_output()?;
                    }
                    Err(e) => return Err(be(e)),
                }
            }
        }
        Ok(out)
    }

    #[allow(unsafe_op_in_unsafe_fn)] // locks the buffer, copies and unlocks
    unsafe fn picture(
        &self,
        sample: &windows::Win32::Media::MediaFoundation::IMFSample,
    ) -> Result<LivePicture> {
        let buf = sample.ConvertToContiguousBuffer().map_err(be)?;
        let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
        buf.Lock(&mut ptr, None, Some(&mut len)).map_err(be)?;
        let data = std::slice::from_raw_parts(ptr, len as usize);
        let (w, h) = self.display;
        let (stride, ch) = (self.stride as usize, self.coded.1 as usize);
        let mut bgra = vec![255u8; w as usize * h as usize * 4];
        let uv = &data[(stride * ch).min(data.len())..];
        // BT.709 for HD, BT.601 below, limited range.
        let hd = h >= 720;
        for y in 0..h as usize {
            for x in 0..w as usize {
                let yy = f32::from(*data.get(y * stride + x).unwrap_or(&16)) - 16.0;
                let ui = (y / 2) * stride + (x & !1);
                let u = f32::from(*uv.get(ui).unwrap_or(&128)) - 128.0;
                let v = f32::from(*uv.get(ui + 1).unwrap_or(&128)) - 128.0;
                let yf = 1.164 * yy;
                let (r, g, b) = if hd {
                    (yf + 1.793 * v, yf - 0.213 * u - 0.533 * v, yf + 2.112 * u)
                } else {
                    (yf + 1.596 * v, yf - 0.392 * u - 0.813 * v, yf + 2.017 * u)
                };
                let o = (y * w as usize + x) * 4;
                bgra[o] = b.clamp(0.0, 255.0) as u8;
                bgra[o + 1] = g.clamp(0.0, 255.0) as u8;
                bgra[o + 2] = r.clamp(0.0, 255.0) as u8;
            }
        }
        let _ = buf.Unlock();
        Ok(LivePicture {
            width: w,
            height: h,
            bgra,
        })
    }
}

impl Drop for LiveH264Decoder {
    fn drop(&mut self) {
        // SAFETY: pairs with the MFStartup in `create`.
        unsafe {
            let _ = MFShutdown();
        }
    }
}

// ---- clips: pictures and sound of a video file, for a cue ---------------------------------------

/// What a clip is.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipFacts {
    pub duration_100ns: i64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_video: bool,
    pub has_audio: bool,
    /// Degrees (0, 90, 180, 270) the picture is turned by metadata.
    pub rotation: u16,
}

fn int64_variant(v: i64) -> windows::Win32::System::Com::StructuredStorage::PROPVARIANT {
    // SAFETY: a zeroed PROPVARIANT is VT_EMPTY; setting the type and the 64-bit member makes it VT_I8.
    unsafe {
        let mut pv: windows::Win32::System::Com::StructuredStorage::PROPVARIANT =
            std::mem::zeroed();
        let inner = &mut *pv.Anonymous.Anonymous;
        inner.vt = windows::Win32::System::Variant::VT_I8;
        inner.Anonymous.hVal = v;
        pv
    }
}

fn open_reader(path: &Path, video: bool) -> Result<IMFSourceReader> {
    // SAFETY: Media Foundation setup with checked results.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(be)?;
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 2).map_err(be)?;
        if let Some(a) = &attrs {
            let _ = a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
        }
        let w = wide(path);
        let reader = MFCreateSourceReaderFromURL(PCWSTR(w.as_ptr()), attrs.as_ref())
            .map_err(|e| Error::Backend(format!("could not open {}: {e}", path.display())))?;
        // Only the stream this reader is for.
        let (keep, drop) = if video {
            (FIRST_VIDEO, FIRST_AUDIO)
        } else {
            (FIRST_AUDIO, FIRST_VIDEO)
        };
        let _ = reader.SetStreamSelection(drop, false);
        let _ = reader.SetStreamSelection(keep, true);
        Ok(reader)
    }
}

/// What a file is, without decoding it.
pub fn clip_facts(path: &Path) -> Result<ClipFacts> {
    let r = open_reader(path, true)?;
    // SAFETY: attribute queries with checked results.
    unsafe {
        let mut f = ClipFacts {
            duration_100ns: 0,
            width: 0,
            height: 0,
            fps: 30.0,
            has_video: false,
            has_audio: false,
            rotation: 0,
        };
        if let Ok(pv) = r.GetPresentationAttribute(
            0xFFFF_FFFF,
            &windows::Win32::Media::MediaFoundation::MF_PD_DURATION,
        ) {
            f.duration_100ns = pv.Anonymous.Anonymous.Anonymous.uhVal as i64;
        }
        if let Ok(t) = r.GetNativeMediaType(FIRST_VIDEO, 0) {
            f.has_video = true;
            let sz = t.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
            f.width = (sz >> 32) as u32;
            f.height = sz as u32;
            if let Ok(fr) = t.GetUINT64(&MF_MT_FRAME_RATE) {
                let (n, d) = ((fr >> 32) as u32, fr as u32);
                if n > 0 && d > 0 {
                    f.fps = f64::from(n) / f64::from(d);
                }
            }
            f.rotation = t
                .GetUINT32(&windows::Win32::Media::MediaFoundation::MF_MT_VIDEO_ROTATION)
                .map_or(0, |v| (v % 360) as u16);
            if f.rotation == 90 || f.rotation == 270 {
                std::mem::swap(&mut f.width, &mut f.height);
            }
        }
        f.has_audio = r.GetNativeMediaType(FIRST_AUDIO, 0).is_ok();
        Ok(f)
    }
}

/// A decoded picture: width, height, BGRA bytes, time in 100 ns.
pub type ClipPicture = (u32, u32, Vec<u8>, i64);

/// How [`ClipVideoReader::open`]'s error begins when Windows has no decoder for the picture.
pub const NO_DECODABLE_VIDEO: &str = "no decodable video";

/// Decodes a clip's pictures: seek in 100 ns units, next picture as top-down BGRA.
pub struct ClipVideoReader {
    reader: IMFSourceReader,
    width: u32,
    height: u32,
    stride: usize,
    bottom_up: bool,
    rotation: u16,
}

// SAFETY: one thread at a time, free-threaded Media Foundation objects.
unsafe impl Send for ClipVideoReader {}

impl ClipVideoReader {
    pub fn open(path: &Path, rotation: u16) -> Result<Self> {
        let reader = open_reader(path, true)?;
        // SAFETY: media type negotiation with checked results.
        unsafe {
            let mt: IMFMediaType = MFCreateMediaType().map_err(be)?;
            mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(be)?;
            mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(be)?;
            reader
                .SetCurrentMediaType(FIRST_VIDEO, None, &mt)
                .map_err(|e| Error::Backend(format!("{NO_DECODABLE_VIDEO}: {e}")))?;
            let cur = reader.GetCurrentMediaType(FIRST_VIDEO).map_err(be)?;
            let packed = cur.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
            let raw = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(0) as i32;
            let width = (packed >> 32) as u32;
            Ok(ClipVideoReader {
                reader,
                width,
                height: packed as u32,
                stride: if raw == 0 {
                    width as usize * 4
                } else {
                    raw.unsigned_abs() as usize
                },
                bottom_up: raw < 0,
                rotation,
            })
        }
    }

    pub fn seek(&mut self, to_100ns: i64) -> Result<()> {
        // SAFETY: a plain position request.
        unsafe {
            let pv = int64_variant(to_100ns.max(0));
            self.reader
                .SetCurrentPosition(&windows::core::GUID::zeroed(), &pv)
                .map_err(be)
        }
    }

    /// The next picture (BGRA, tightly packed) with its time, or `None` at the end. The picture is
    /// turned by the clip's rotation metadata.
    pub fn read_next(&mut self) -> Result<Option<ClipPicture>> {
        loop {
            let (mut flags, mut ts) = (0u32, 0i64);
            let mut sample = None;
            // SAFETY: valid out-parameters; the buffer is locked only while copying.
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
                    px[3] = 255;
                }
                return Ok(Some(rotate_bgra(
                    out,
                    self.width,
                    self.height,
                    self.rotation,
                    ts,
                )));
            }
        }
    }
}

/// Turn a BGRA picture by 90, 180 or 270 degrees clockwise.
fn rotate_bgra(px: Vec<u8>, w: u32, h: u32, deg: u16, ts: i64) -> (u32, u32, Vec<u8>, i64) {
    let (wu, hu) = (w as usize, h as usize);
    match deg {
        90 | 270 => {
            let mut out = vec![0u8; px.len()];
            for y in 0..hu {
                for x in 0..wu {
                    let (nx, ny) = if deg == 90 {
                        (hu - 1 - y, x)
                    } else {
                        (y, wu - 1 - x)
                    };
                    let (s, d) = ((y * wu + x) * 4, (ny * hu + nx) * 4);
                    out[d..d + 4].copy_from_slice(&px[s..s + 4]);
                }
            }
            (h, w, out, ts)
        }
        180 => {
            let mut out = vec![0u8; px.len()];
            for i in 0..wu * hu {
                let d = (wu * hu - 1 - i) * 4;
                out[d..d + 4].copy_from_slice(&px[i * 4..i * 4 + 4]);
            }
            (w, h, out, ts)
        }
        _ => (w, h, px, ts),
    }
}

/// Decodes a clip's sound as 48 kHz stereo float.
pub struct ClipAudioReader {
    reader: IMFSourceReader,
    rate: u32,
    channels: u8,
}

// SAFETY: as above.
unsafe impl Send for ClipAudioReader {}

impl ClipAudioReader {
    pub fn open(path: &Path) -> Result<Self> {
        let reader = open_reader(path, false)?;
        // SAFETY: media type negotiation with checked results.
        unsafe {
            let mt: IMFMediaType = MFCreateMediaType().map_err(be)?;
            mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                .map_err(be)?;
            mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)
                .map_err(be)?;
            // Ask for what we want; the reader may not convert the rate or channels.
            let _ = mt.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000);
            let _ = mt.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2);
            if reader.SetCurrentMediaType(FIRST_AUDIO, None, &mt).is_err() {
                let plain: IMFMediaType = MFCreateMediaType().map_err(be)?;
                plain
                    .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                    .map_err(be)?;
                plain
                    .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)
                    .map_err(be)?;
                reader
                    .SetCurrentMediaType(FIRST_AUDIO, None, &plain)
                    .map_err(|e| Error::Backend(format!("no decodable sound: {e}")))?;
            }
            let cur = reader.GetCurrentMediaType(FIRST_AUDIO).map_err(be)?;
            Ok(ClipAudioReader {
                reader,
                rate: cur
                    .GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
                    .unwrap_or(48_000),
                channels: cur.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2) as u8,
            })
        }
    }

    pub fn seek(&mut self, to_100ns: i64) -> Result<()> {
        // SAFETY: a plain position request.
        unsafe {
            let pv = int64_variant(to_100ns.max(0));
            self.reader
                .SetCurrentPosition(&windows::core::GUID::zeroed(), &pv)
                .map_err(be)
        }
    }

    /// The next run of sound as 48 kHz stereo (resampled and mixed here if the reader gave
    /// something else), with its time; `None` at the end.
    pub fn read_next(&mut self) -> Result<Option<(Vec<f32>, i64)>> {
        loop {
            let (mut flags, mut ts) = (0u32, 0i64);
            let mut sample = None;
            // SAFETY: valid out-parameters; the buffer is locked only while copying.
            unsafe {
                self.reader
                    .ReadSample(
                        FIRST_AUDIO,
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
                let bytes = std::slice::from_raw_parts(ptr, len as usize);
                let raw: Vec<f32> = bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b))
                    .collect();
                let _ = buf.Unlock();
                return Ok(Some((to_stereo_48k(&raw, self.rate, self.channels), ts)));
            }
        }
    }
}

/// Interleaved float at any rate and channel count as 48 kHz stereo (mono is doubled, more than
/// two channels keep the first two; the rate is changed by linear interpolation).
pub fn to_stereo_48k(raw: &[f32], rate: u32, channels: u8) -> Vec<f32> {
    let ch = usize::from(channels.max(1));
    let frames = raw.len() / ch;
    let at = |i: usize, c: usize| raw[i * ch + c.min(ch - 1)];
    if rate == 48_000 {
        let mut out = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            out.extend([at(i, 0), at(i, 1)]);
        }
        return out;
    }
    let n = (frames as u64 * 48_000 / u64::from(rate.max(1))) as usize;
    let mut out = Vec::with_capacity(n * 2);
    for k in 0..n {
        let src = k as f64 * f64::from(rate) / 48_000.0;
        let (i0, f) = (src.floor() as usize, (src - src.floor()) as f32);
        let i1 = (i0 + 1).min(frames.saturating_sub(1));
        let i0 = i0.min(frames.saturating_sub(1));
        for c in 0..2 {
            out.push(at(i0, c) + (at(i1, c) - at(i0, c)) * f);
        }
    }
    out
}
