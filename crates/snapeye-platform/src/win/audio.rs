//! Audio for recordings: system sound (WASAPI loopback of the default output) and the
//! default microphone, each kept on the recording clock and encoded to AAC.

use snapeye_core::{
    audio::{mix, to_pcm16, Converter, Timeline, CHANNELS, RATE},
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
use windows::Win32::{
    Media::Audio::{
        eCapture, eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_LOOPBACK,
        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX,
    },
    System::{
        Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED},
        Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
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
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::System => "system",
            Kind::Microphone => "microphone",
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
}
// SAFETY: created and used only in multithreaded-apartment threads, one at a time.
unsafe impl Send for Source {}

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
    pub fn open(kind: Kind) -> Result<Source> {
        // SAFETY: COM calls with valid arguments; every out-pointer is checked.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(be)?;
            let (flow, what) = match kind {
                Kind::System => (eRender, "no audio output device to record from"),
                Kind::Microphone => (eCapture, "no microphone found"),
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
                });
            }
            let capture: IAudioCaptureClient = client.GetService().map_err(be)?;
            Ok(Source {
                client,
                capture,
                converter,
                timeline: Timeline::new(),
            })
        }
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
                let pos = (qpc as i64 - start_100ns) * i64::from(RATE) / 10_000_000;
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
