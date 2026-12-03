//! Audio for recordings: system sound (WASAPI loopback of the default output) and the
//! default microphone, each kept on the recording clock and encoded to AAC.

use snapeye_core::{
    audio::{mix, to_pcm16, Converter, Timeline, CHANNELS, RATE},
    micclean::MicCleaner,
    Error, Result,
};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    thread::JoinHandle,
    time::Duration,
};
use windows::{
    core::{implement, Interface, Ref, HRESULT},
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        Media::Audio::{
            eCapture, eConsole, eRender, ActivateAudioInterfaceAsync,
            IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
            IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
            IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT,
            AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
            AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS,
            AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
            PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
        },
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, StructuredStorage::PROPVARIANT,
                CLSCTX_ALL, COINIT_MULTITHREADED,
            },
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            Threading::CreateEventW,
            Variant::VT_BLOB,
        },
    },
};

const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
/// Audio is written in blocks of about this long.
const BLOCK_FRAMES: i64 = (RATE / 50) as i64; // 20 ms
/// How far behind "now" we emit, so packets still in flight aren't mistaken for silence.
const LEAD_FRAMES: i64 = (RATE / 25) as i64; // 40 ms

fn be(e: windows::core::Error) -> Error {
    if e.code().0 as u32 == 0x8007_0005 {
        // E_ACCESSDENIED: Windows' privacy settings are blocking this app from the microphone.
        return Error::Backend(
            "Windows is blocking microphone access. Turn on \"Let desktop apps access your microphone\" in \
             Settings > Privacy & security > Microphone, then try again"
                .into(),
        );
    }
    Error::Backend(format!("audio capture failed: {e}"))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    System,
    Microphone,
    /// One application's sound (see `Source::open_app`).
    App,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::System => "system",
            Kind::Microphone => "microphone",
            Kind::App => "application",
        }
    }
}

/// An audio stream we own the right to move between threads: WASAPI clients live in the
/// multithreaded COM apartment.
pub struct Source {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    converter: Option<Converter>,
    timeline: Timeline,
    /// The microphone clean-up, when it is switched on (microphone sources only).
    cleaner: Option<MicCleaner>,
    /// The device hands out 16-bit samples instead of 32-bit float (only the one-app source).
    int16: bool,
    /// Event the one-app source must be given before it can start; closed when the source ends.
    event: Option<HANDLE>,
}
// SAFETY: created and used only in multithreaded-apartment threads, one at a time.
unsafe impl Send for Source {}

impl Drop for Source {
    fn drop(&mut self) {
        if let Some(h) = self.event.take() {
            // SAFETY: the handle was created by `open_app` and is closed only here.
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
}

/// Told when Windows has finished setting up an audio interface.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(std::sync::mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(
        &self,
        _operation: Ref<'_, IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// Breadcrumbs for finding out where a one-app recording stops, when `SNAPEYE_TRACE` is set.
fn trace(what: &str) {
    if std::env::var_os("SNAPEYE_TRACE").is_some() {
        eprintln!("trace: {what}");
    }
}

/// How the one-app stream is asked for.
struct AppFormat {
    int16: bool,
    flags: u32,
}

/// Ask Windows for a stream of one application's sound (and its child processes').
fn activate_app_client(pid: u32) -> Result<IAudioClient> {
    // SAFETY: COM calls with valid arguments; `params` outlives the call that reads the blob.
    unsafe {
        let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            ..Default::default()
        };
        params.Anonymous.ProcessLoopbackParams = AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
            TargetProcessId: pid,
            ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
        };
        // The blob points at `params` on this stack, so it must never be freed: PROPVARIANT's own
        // drop would hand that stack address to CoTaskMemFree and corrupt the heap.
        let mut pv = std::mem::ManuallyDrop::new(PROPVARIANT::default());
        {
            let inner = &mut *pv.Anonymous.Anonymous;
            inner.vt = VT_BLOB;
            inner.Anonymous.blob.cbSize =
                std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32;
            inner.Anonymous.blob.pBlobData =
                (&mut params as *mut AUDIOCLIENT_ACTIVATION_PARAMS).cast();
        }
        trace("asking Windows for the application's sound");
        let (tx, rx) = std::sync::mpsc::channel();
        let handler: IActivateAudioInterfaceCompletionHandler = Activated(tx).into();
        let op = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*pv),
            &handler,
        )
        .map_err(|e| {
            Error::Backend(format!(
                "recording one application's sound needs Windows 10 version 2004 or newer ({e})"
            ))
        })?;
        trace("waiting for Windows to answer");
        rx.recv_timeout(Duration::from_secs(10)).map_err(|_| {
            Error::Backend("Windows did not answer the request for that application's sound".into())
        })?;
        trace("answered");
        // The handler and the operation stay alive for the rest of the process: they are tiny and
        // there is one pair per recording. (Releasing them early crashed with a corrupted heap.)
        let (mut hr, mut unknown) = (HRESULT(0), None);
        op.GetActivateResult(&mut hr, &mut unknown).map_err(be)?;
        hr.ok().map_err(|e| {
            Error::Backend(format!(
                "Windows would not give that application's sound (is it still running?): {e}"
            ))
        })?;
        trace("got the result");
        std::mem::forget(op);
        std::mem::forget(handler);
        let unknown =
            unknown.ok_or_else(|| Error::Backend("no audio interface came back".into()))?;
        trace("casting to an audio client");
        let client = unknown.cast::<IAudioClient>().map_err(be);
        std::mem::forget(unknown);
        trace("cast done");
        client
    }
}

/// 100 ns ticks of the performance counter, the clock WASAPI timestamps use.
pub fn now_100ns() -> i64 {
    let (mut count, mut freq) = (0i64, 0i64);
    // SAFETY: valid out-parameters.
    unsafe {
        let _ = QueryPerformanceCounter(&mut count);
        let _ = QueryPerformanceFrequency(&mut freq);
    }
    if freq == 0 {
        return 0;
    }
    ((count as i128 * 10_000_000) / freq as i128) as i64
}

impl Source {
    /// Run this source through the self-tuning microphone clean-up.
    pub fn with_cleanup(mut self) -> Source {
        self.cleaner = Some(MicCleaner::new());
        self
    }

    pub fn open(kind: Kind) -> Result<Source> {
        // SAFETY: COM calls with valid arguments; every out-pointer is checked.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(be)?;
            let (flow, what) = match kind {
                Kind::System => (eRender, "no audio output device to record from"),
                Kind::Microphone => (eCapture, "no microphone found"),
                Kind::App => {
                    return Err(Error::Backend(
                        "one application's sound is opened with open_app".into(),
                    ))
                }
            };
            let device = enumerator
                .GetDefaultAudioEndpoint(flow, eConsole)
                .map_err(|_| Error::Backend(what.into()))?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(be)?;

            let mut flags =
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            if kind == Kind::System {
                flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
            }
            // Ask for exactly what the recorder wants; Windows converts if the device differs.
            let wanted = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
                nChannels: CHANNELS as u16,
                nSamplesPerSec: RATE,
                nAvgBytesPerSec: RATE * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            let mut converter = None;
            if client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 1_000_000, 0, &wanted, None)
                .is_err()
            {
                // The device refused our format: take its own and convert it ourselves.
                let client2: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(be)?;
                let mix = client2.GetMixFormat().map_err(be)?;
                let (rate, channels, tag) = (
                    (*mix).nSamplesPerSec,
                    (*mix).nChannels as usize,
                    (*mix).wFormatTag,
                );
                let plain = flags
                    & !(AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY);
                let res =
                    client2.Initialize(AUDCLNT_SHAREMODE_SHARED, plain, 1_000_000, 0, mix, None);
                CoTaskMemFree(Some(mix as *const _));
                res.map_err(be)?;
                // Mix formats are 32-bit float (plain or "extensible"); anything else we don't handle.
                if tag != WAVE_FORMAT_IEEE_FLOAT && tag != 0xFFFE {
                    return Err(Error::Backend(
                        "this audio device uses a sample format SnapEye can't read yet".into(),
                    ));
                }
                converter = Some(Converter::new(rate, channels));
                let capture: IAudioCaptureClient = client2.GetService().map_err(be)?;
                return Ok(Source {
                    client: client2,
                    capture,
                    converter,
                    timeline: Timeline::new(),
                    cleaner: None,
                    int16: false,
                    event: None,
                });
            }
            let capture: IAudioCaptureClient = client.GetService().map_err(be)?;
            Ok(Source {
                client,
                capture,
                converter,
                timeline: Timeline::new(),
                cleaner: None,
                int16: false,
                event: None,
            })
        }
    }

    /// One application's sound (and that of the programs it started), whatever device it plays
    /// on: Windows' process loopback. `pid` is the application's process id.
    pub fn open_app(pid: u32) -> Result<Source> {
        let float = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
            nChannels: CHANNELS as u16,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let pcm16 = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: CHANNELS as u16,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 4,
            nBlockAlign: 4,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let base = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
        let convert = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        // What the one-app stream accepts varies, and a failed attempt spoils the client, so each
        // try starts from a fresh one.
        let attempts = [
            (
                AppFormat {
                    int16: false,
                    flags: base,
                },
                float,
            ),
            (
                AppFormat {
                    int16: false,
                    flags: base | convert,
                },
                float,
            ),
            (
                AppFormat {
                    int16: true,
                    flags: base,
                },
                pcm16,
            ),
            (
                AppFormat {
                    int16: true,
                    flags: base | convert,
                },
                pcm16,
            ),
        ];
        let mut last = None;
        // SAFETY: COM calls with valid arguments; every out-pointer is checked.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            for (fmt, wave) in attempts {
                let client = activate_app_client(pid)?;
                trace(&format!(
                    "initialising (int16 {}, flags {:#x})",
                    fmt.int16, fmt.flags
                ));
                if let Err(e) = client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    fmt.flags,
                    1_000_000,
                    0,
                    &wave,
                    None,
                ) {
                    trace(&format!("refused: {e}"));
                    last = Some(e);
                    continue;
                }
                trace("accepted");
                let event = CreateEventW(None, false, false, None).map_err(be)?;
                let capture = client.GetService::<IAudioCaptureClient>();
                let (capture, set) = match capture {
                    Ok(c) => (c, client.SetEventHandle(event)),
                    Err(e) => {
                        let _ = CloseHandle(event);
                        return Err(be(e));
                    }
                };
                if let Err(e) = set {
                    let _ = CloseHandle(event);
                    return Err(be(e));
                }
                return Ok(Source {
                    client,
                    capture,
                    converter: None,
                    timeline: Timeline::new(),
                    cleaner: None,
                    int16: fmt.int16,
                    event: Some(event),
                });
            }
        }
        Err(last.map_or_else(
            || Error::Backend("could not start recording that application's sound".into()),
            |e| {
                Error::Backend(format!(
                    "that application's sound could not be recorded: {e}"
                ))
            },
        ))
    }

    pub fn start(&self) -> Result<()> {
        // SAFETY: the client was initialised in `open`.
        unsafe { self.client.Start() }.map_err(be)
    }

    pub fn stop(&self) {
        // SAFETY: stopping a started (or stopped) client is always allowed.
        unsafe {
            let _ = self.client.Stop();
        }
    }

    /// Move every packet the device has ready onto the timeline.
    fn drain(&mut self, start_100ns: i64) -> Result<()> {
        // SAFETY: standard GetBuffer/ReleaseBuffer loop; the data pointer is only read before release.
        unsafe {
            loop {
                if self.capture.GetNextPacketSize().map_err(be)? == 0 {
                    return Ok(());
                }
                let (mut data, mut frames, mut flags, mut qpc) =
                    (std::ptr::null_mut(), 0u32, 0u32, 0u64);
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut qpc))
                    .map_err(be)?;
                let channels = if self.converter.is_some() {
                    0
                } else {
                    CHANNELS
                };
                let mut samples: Vec<f32> = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    vec![0.0; frames as usize * if channels == 0 { 2 } else { channels }]
                } else if self.int16 {
                    std::slice::from_raw_parts(data as *const i16, frames as usize * CHANNELS)
                        .iter()
                        .map(|v| f32::from(*v) / 32768.0)
                        .collect()
                } else if channels > 0 {
                    std::slice::from_raw_parts(data as *const f32, frames as usize * CHANNELS)
                        .to_vec()
                } else {
                    // Converting from the device's own layout; the converter knows the channel count.
                    let ch = self.converter_channels();
                    std::slice::from_raw_parts(data as *const f32, frames as usize * ch).to_vec()
                };
                self.capture.ReleaseBuffer(frames).map_err(be)?;
                if let Some(c) = self.converter.as_mut() {
                    samples = c.convert(&samples);
                }
                // Some streams give no timestamp; the packet is then as new as this moment.
                let qpc = if qpc == 0 { now_100ns() } else { qpc as i64 };
                let pos = (qpc - start_100ns) * i64::from(RATE) / 10_000_000;
                let pos = match self.cleaner.as_mut() {
                    // The cleaned sound is a few milliseconds late; it goes back onto the
                    // timeline where it belongs.
                    Some(c) => c.process(pos, &mut samples),
                    None => pos,
                };
                self.timeline.push(pos, &samples);
            }
        }
    }

    fn converter_channels(&self) -> usize {
        // Only used on the fallback path; the converter was built from the same format.
        self.converter.as_ref().map_or(CHANNELS, |c| c.channels())
    }
}

/// What goes into each audio track of the file.
pub enum Track {
    /// One source on its own track.
    Single(usize),
    /// Several sources summed into one track.
    Mixed(Vec<usize>),
}

pub struct Engine {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    pub silence_ms: Arc<AtomicU64>,
}

impl Engine {
    /// `write(track_index, pts_100ns, duration_100ns, pcm16)` is called for each block, in order.
    pub fn start<F>(
        mut sources: Vec<Source>,
        tracks: Vec<Track>,
        start_100ns: i64,
        write: F,
    ) -> Engine
    where
        F: Fn(usize, i64, i64, &[u8]) -> Result<()> + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let silence_ms = Arc::new(AtomicU64::new(0));
        let (stop2, silence2) = (stop.clone(), silence_ms.clone());
        let thread = std::thread::spawn(move || {
            // SAFETY: COM apartment for this thread.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let mut written = vec![0i64; tracks.len()];
            let emit = |sources: &mut Vec<Source>, until: i64, written: &mut Vec<i64>| {
                let mut blocks: Vec<Vec<f32>> = sources
                    .iter_mut()
                    .map(|s| s.timeline.take_until(until))
                    .collect();
                for (i, track) in tracks.iter().enumerate() {
                    let block = match track {
                        Track::Single(s) => std::mem::take(&mut blocks[*s]),
                        Track::Mixed(list) => list.iter().fold(Vec::new(), |acc: Vec<f32>, s| {
                            if acc.is_empty() {
                                blocks[*s].clone()
                            } else {
                                mix(&acc, &blocks[*s])
                            }
                        }),
                    };
                    if block.is_empty() {
                        continue;
                    }
                    let frames = (block.len() / CHANNELS) as i64;
                    let pts = written[i] * 10_000_000 / i64::from(RATE);
                    let dur = frames * 10_000_000 / i64::from(RATE);
                    if write(i, pts, dur, &to_pcm16(&block)).is_err() {
                        return false;
                    }
                    written[i] += frames;
                }
                true
            };
            let mut next = BLOCK_FRAMES;
            while !stop2.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
                for s in sources.iter_mut() {
                    let _ = s.drain(start_100ns);
                }
                let now = (now_100ns() - start_100ns) * i64::from(RATE) / 10_000_000 - LEAD_FRAMES;
                while next <= now {
                    if !emit(&mut sources, next, &mut written) {
                        return;
                    }
                    next += BLOCK_FRAMES;
                }
            }
            // Final blocks up to the moment recording stopped, so audio and video end together.
            for s in sources.iter_mut() {
                let _ = s.drain(start_100ns);
            }
            let end = (now_100ns() - start_100ns) * i64::from(RATE) / 10_000_000;
            let _ = emit(&mut sources, end.max(next - BLOCK_FRAMES), &mut written);
            let silence: i64 = sources.iter().map(|s| s.timeline.silence_inserted).sum();
            silence2.store(
                (silence * 1000 / i64::from(RATE)).max(0) as u64,
                Ordering::Relaxed,
            );
            for s in &sources {
                s.stop();
            }
        });
        Engine {
            stop,
            thread: Some(thread),
            silence_ms,
        }
    }

    pub fn finish(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
