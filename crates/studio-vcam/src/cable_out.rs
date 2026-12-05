//! The program audio into a virtual audio cable: the Windows and macOS route for the virtual
//! microphone (see `cable` and design/STUDIO-VCAM.md). The cable's render side is an ordinary output
//! device, so this opens it with cpal (WASAPI, CoreAudio) and plays what SnapEye pushes; the meeting
//! app picks the cable's capture side as its microphone.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};

/// SnapEye mixes at 48 kHz.
pub const MIX_RATE: u32 = 48_000;
/// Never queue more than this much audio (a stalled device must not grow memory).
const MAX_QUEUE_SECONDS: f32 = 0.5;

/// Names of the output devices as the system lists them (what `cable::find_cable` matches).
///
/// Never faults and never panics: a machine with no audio service, a server SKU or a thread
/// without COM gets an empty list. On Windows this talks to the MMDevice API directly with every
/// HRESULT checked (cpal's WASAPI enumeration access-violates on a host without endpoints).
pub fn output_device_names() -> Vec<String> {
    #[cfg(windows)]
    {
        windows_names::list()
    }
    #[cfg(not(windows))]
    {
        let host = cpal::default_host();
        host.output_devices()
            .map(|it| {
                it.filter_map(|d| d.description().ok().map(|x| x.name().to_string()))
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[cfg(windows)]
mod windows_names {
    use windows::core::PWSTR;
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::{
        eRender, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
        STGM_READ,
    };

    pub fn list() -> Vec<String> {
        // COM objects here must live and die on one thread with COM initialised, whatever thread
        // the caller is on, so do the whole walk on a short-lived MTA thread.
        std::thread::Builder::new()
            .name("snapeye-audio-enum".into())
            .spawn(|| std::panic::catch_unwind(enumerate).unwrap_or_default())
            .ok()
            .and_then(|h| h.join().ok())
            .unwrap_or_default()
    }

    fn enumerate() -> Vec<String> {
        let mut names = Vec::new();
        // SAFETY: plain COM calls on this thread; every result is checked and every returned
        // allocation is freed.
        unsafe {
            // S_FALSE (already initialised) and RPC_E_CHANGED_MODE are both fine to carry on from.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(enumerator) =
                CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
            else {
                return names;
            };
            let Ok(devices) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
                return names;
            };
            let Ok(count) = devices.GetCount() else {
                return names;
            };
            for i in 0..count {
                let Ok(device) = devices.Item(i) else {
                    continue;
                };
                let Ok(store) = device.OpenPropertyStore(STGM_READ) else {
                    continue;
                };
                let Ok(value) = store.GetValue(&PKEY_Device_FriendlyName) else {
                    continue;
                };
                if let Ok(text) = PropVariantToStringAlloc(&value) {
                    let s: PWSTR = text;
                    if let Ok(name) = s.to_string() {
                        names.push(name);
                    }
                    CoTaskMemFree(Some(s.0 as *const _));
                }
            }
        }
        names
    }
}

/// Interleaved stereo at `from` Hz to `to` Hz with linear interpolation, spread over `channels`
/// output channels (stereo goes to the first two, further channels are silent; mono gets the mean).
pub fn convert(
    left: &[f32],
    right: &[f32],
    from: u32,
    to: u32,
    channels: usize,
    out: &mut Vec<f32>,
) {
    let n = left.len().min(right.len());
    if n == 0 || channels == 0 {
        return;
    }
    let count = if from == to {
        n
    } else {
        (n as u64 * u64::from(to) / u64::from(from)) as usize
    };
    for i in 0..count {
        let (l, r) = if from == to {
            (left[i], right[i])
        } else {
            let pos = i as f64 * f64::from(from) / f64::from(to);
            let i0 = (pos as usize).min(n - 1);
            let i1 = (i0 + 1).min(n - 1);
            let f = (pos - i0 as f64) as f32;
            (
                left[i0] + (left[i1] - left[i0]) * f,
                right[i0] + (right[i1] - right[i0]) * f,
            )
        };
        match channels {
            1 => out.push((l + r) * 0.5),
            _ => {
                out.push(l);
                out.push(r);
                out.extend(std::iter::repeat_n(0.0, channels - 2));
            }
        }
    }
}

pub struct CableOut {
    _stream: Stream,
    queue: Arc<Mutex<VecDeque<f32>>>,
    rate: u32,
    channels: usize,
    max_samples: usize,
    pub device: String,
}

// SAFETY: the stream is only held to keep playing and dropped once; all other fields are plain data
// or behind a mutex. (cpal marks streams !Send on some platforms; the app owns this from one lock.)
unsafe impl Send for CableOut {}

impl CableOut {
    /// Open the output device called `name` (exactly as listed).
    pub fn start(name: &str) -> Result<CableOut, String> {
        let host = cpal::default_host();
        let dev = host
            .output_devices()
            .map_err(|e| e.to_string())?
            .find(|d| d.description().is_ok_and(|n| n.name() == name))
            .ok_or_else(|| format!("the audio device \"{name}\" is not there"))?;
        let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
        let (rate, channels, format) = (
            cfg.sample_rate(),
            cfg.channels() as usize,
            cfg.sample_format(),
        );
        let config: StreamConfig = cfg.into();
        let queue: Arc<Mutex<VecDeque<f32>>> = Arc::default();
        let q = queue.clone();
        let err = |e: cpal::StreamError| eprintln!("audio stream error: {e}");
        let stream = match format {
            SampleFormat::F32 => dev.build_output_stream(
                &config,
                move |d: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    let mut q = q.lock().unwrap_or_else(|p| p.into_inner());
                    for s in d.iter_mut() {
                        *s = q.pop_front().unwrap_or(0.0);
                    }
                },
                err,
                None,
            ),
            SampleFormat::I16 => dev.build_output_stream(
                &config,
                move |d: &mut [i16], _: &cpal::OutputCallbackInfo| {
                    let mut q = q.lock().unwrap_or_else(|p| p.into_inner());
                    for s in d.iter_mut() {
                        *s = (q.pop_front().unwrap_or(0.0).clamp(-1.0, 1.0) * 32767.0) as i16;
                    }
                },
                err,
                None,
            ),
            other => {
                return Err(format!(
                    "the device uses {other}, which is not supported yet"
                ))
            }
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(CableOut {
            _stream: stream,
            queue,
            rate,
            channels,
            max_samples: (MAX_QUEUE_SECONDS * rate as f32) as usize * channels,
            device: name.to_string(),
        })
    }

    /// Queue one block of program audio (48 kHz stereo); the oldest audio is dropped if the device
    /// has stalled.
    pub fn push(&mut self, left: &[f32], right: &[f32]) {
        let mut block = Vec::new();
        convert(left, right, MIX_RATE, self.rate, self.channels, &mut block);
        let mut q = self.queue.lock().unwrap_or_else(|p| p.into_inner());
        q.extend(block);
        while q.len() > self.max_samples {
            q.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host with no audio endpoints (a hosted runner, a server SKU) must give an empty list, not a
    /// fault, from any thread, with or without COM already initialised, and repeatedly.
    #[cfg(windows)]
    #[test]
    fn listing_outputs_never_faults_without_endpoints_or_com() {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(|| {
                    for _ in 0..3 {
                        let names = output_device_names();
                        assert!(names.iter().all(|n| !n.is_empty()));
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().expect("enumeration thread panicked");
        }
    }

    #[test]
    fn same_rate_stereo_is_interleaved_and_extra_channels_are_silent() {
        let mut out = Vec::new();
        convert(&[1.0, 2.0], &[3.0, 4.0], 48_000, 48_000, 4, &mut out);
        assert_eq!(out, vec![1.0, 3.0, 0.0, 0.0, 2.0, 4.0, 0.0, 0.0]);
    }

    #[test]
    fn mono_gets_the_mean() {
        let mut out = Vec::new();
        convert(&[1.0], &[3.0], 48_000, 48_000, 1, &mut out);
        assert_eq!(out, vec![2.0]);
    }

    #[test]
    fn resampling_keeps_duration_and_a_ramp() {
        let ramp: Vec<f32> = (0..480).map(|i| i as f32 / 480.0).collect();
        let mut out = Vec::new();
        convert(&ramp, &ramp, 48_000, 44_100, 2, &mut out);
        let frames = out.len() / 2;
        assert_eq!(frames, 441);
        // Monotonic and ends near the top.
        assert!(out
            .chunks(2)
            .zip(out.chunks(2).skip(1))
            .all(|(a, b)| b[0] >= a[0]));
        assert!(out[out.len() - 2] > 0.99);
    }

    #[test]
    fn empty_input_adds_nothing() {
        let mut out = Vec::new();
        convert(&[], &[], 48_000, 44_100, 2, &mut out);
        assert!(out.is_empty());
    }
}
