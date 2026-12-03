//! The sound of a re-render: the recorded program audio, cut and trimmed with the same kept
//! stretches as the picture, with short dips at the joins so a cut does not click.
//!
//! The audio follows the program mix that was recorded. Swapping a shot's scene in the editor
//! changes the picture only: the sound stays what the program had, it does not switch to the new
//! camera's microphone.

use std::path::Path;

use studio_core::time::Micros;

/// Decoded sound: interleaved 32-bit float.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedAudio {
    pub rate: u32,
    pub channels: u8,
    pub samples: Vec<f32>,
}

/// Reads the audio track of a recorded file; `None` when it has none or cannot be decoded here.
pub type OpenAudio = Box<dyn Fn(&Path) -> Option<DecodedAudio> + Send + Sync>;

/// An AAC encoder delays the sound by one frame of 1024 samples, and a decoder hands that delay
/// back as leading samples. Taking it off after decoding keeps the sound where the picture is,
/// so decoding and encoding again does not slide it a little further each time.
pub const AAC_PRIMING_FRAMES: usize = 1024;

/// The platform's own decoder: Media Foundation on Windows, GStreamer elsewhere.
pub fn platform_audio() -> OpenAudio {
    Box::new(|path| {
        // The host app's own decoder, when one is registered (AVAssetReader on iOS and macOS).
        #[cfg(not(windows))]
        if let Some(cb) = crate::callbacks::reader_callbacks() {
            if cb.read_audio.is_some() {
                return crate::callbacks::callback_audio(cb, path);
            }
        }
        #[cfg(windows)]
        {
            let (rate, channels, samples) =
                snapeye_platform::studio_win::read_audio_f32(path).ok()??;
            Some(DecodedAudio {
                rate,
                channels,
                samples,
            })
        }
        #[cfg(not(windows))]
        {
            if !crate::gstmedia::available() {
                return None;
            }
            let (rate, channels) = (48_000u32, 2u8);
            let mut samples = crate::gstmedia::decode_audio(path, rate, channels)?;
            let drop = (AAC_PRIMING_FRAMES * usize::from(channels)).min(samples.len());
            samples.drain(..drop);
            Some(DecodedAudio {
                rate,
                channels,
                samples,
            })
        }
    })
}

/// The sound for an output made of the `kept` stretches of the recording (source times, in
/// order), laid end to end. Each stretch dips to silence over `fade_us` at its start (except the
/// first, whose start is the recording's start) and at its end, so joins and a trimmed end are
/// click-free. Stretches past the end of the sound are cut short.
pub fn remap_audio(a: &DecodedAudio, kept: &[(Micros, Micros)], fade_us: Micros) -> Vec<f32> {
    let ch = usize::from(a.channels.max(1));
    let frames = a.samples.len() / ch;
    let at = |us: Micros| ((us as u128 * u128::from(a.rate)) / 1_000_000) as usize;
    let fade = at(fade_us).max(1);
    let mut out = Vec::new();
    for (i, &(s, e)) in kept.iter().enumerate() {
        let (s, e) = (at(s).min(frames), at(e).min(frames));
        if e <= s {
            continue;
        }
        let len = e - s;
        let f = fade.min(len / 2).max(1);
        for k in 0..len {
            let mut g = 1.0f32;
            if k < f && i > 0 {
                g = g.min(k as f32 / f as f32);
            }
            if k >= len - f {
                g = g.min((len - 1 - k) as f32 / f as f32);
            }
            for c in 0..ch {
                out.push(a.samples[(s + k) * ch + c] * g);
            }
        }
    }
    out
}
