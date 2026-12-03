//! Real audio devices through cpal (WASAPI on Windows, CoreAudio on macOS, ALSA on Linux).
//!
//! One duplex run: an input device feeds the engine's channels, the engine's program goes to the
//! output device. The output callback owns the engine (`DuplexCore`); the input callback writes
//! into a lock-free ring; the control side talks to the engine through `Running::control`
//! (commands applied between blocks). No mutex is taken in either callback.

use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};

use crate::duplex::{Control, DuplexCore, Stats};
use crate::engine::Engine;
use crate::ring::{ring, Producer};

#[derive(Debug, thiserror::Error)]
pub enum DeviceError {
    #[error("no {0} device is available")]
    NoDevice(&'static str),
    #[error("{0}")]
    Audio(String),
}

fn audio<E: std::fmt::Display>(e: E) -> DeviceError {
    DeviceError::Audio(e.to_string())
}

/// A running duplex stream. Dropping it stops audio.
pub struct Running {
    _input: Option<Stream>,
    _output: Stream,
    /// Change the engine while it runs.
    pub control: Control,
    pub stats: Arc<Stats>,
    pub sample_rate: u32,
}

pub struct Options {
    /// Channel ids for the input device's channels, in order (`""` skips a channel).
    pub input_channels: Vec<String>,
}

/// The default input and output devices' common sample rate: the output device's.
pub fn default_rate() -> Result<u32, DeviceError> {
    let host = cpal::default_host();
    let out = host
        .default_output_device()
        .ok_or(DeviceError::NoDevice("output"))?;
    Ok(out.default_output_config().map_err(audio)?.sample_rate().0)
}

/// Start the default input and output devices running `engine`. `make_engine` is given the sample
/// rate so the engine matches the hardware.
pub fn start(
    make_engine: impl FnOnce(u32) -> Engine,
    opts: Options,
) -> Result<Running, DeviceError> {
    let host = cpal::default_host();
    let out_dev = host
        .default_output_device()
        .ok_or(DeviceError::NoDevice("output"))?;
    let out_cfg = out_dev.default_output_config().map_err(audio)?;
    let rate = out_cfg.sample_rate().0;
    let engine = make_engine(rate);

    // Input, if there is a device and channels to take from it.
    let (producer, consumer) = ring(rate as usize * 2);
    let mut in_channels = 0usize;
    let input = match host.default_input_device() {
        Some(dev) if !opts.input_channels.is_empty() => {
            let cfg = dev.default_input_config().map_err(audio)?;
            in_channels = cfg.channels() as usize;
            Some(build_input(
                &dev,
                cfg.sample_format(),
                cfg.into(),
                producer,
            )?)
        }
        _ => None,
    };

    let out_channels = out_cfg.channels() as usize;
    let format = out_cfg.sample_format();
    let config: StreamConfig = out_cfg.into();
    let (mut core, control, stats) = DuplexCore::new(
        engine,
        opts.input_channels,
        in_channels,
        (in_channels > 0).then_some(consumer),
    );
    let mut mix = move |out: &mut [f32]| core.fill(out, out_channels);
    let err = |e: cpal::StreamError| eprintln!("audio stream error: {e}");
    let output = match format {
        SampleFormat::F32 => out_dev.build_output_stream(
            &config,
            move |d: &mut [f32], _: &cpal::OutputCallbackInfo| mix(d),
            err,
            None,
        ),
        SampleFormat::I16 => {
            let mut scratch: Vec<f32> = vec![];
            out_dev.build_output_stream(
                &config,
                move |d: &mut [i16], _: &cpal::OutputCallbackInfo| {
                    scratch.resize(d.len(), 0.0);
                    mix(&mut scratch);
                    for (o, s) in d.iter_mut().zip(&scratch) {
                        *o = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                    }
                },
                err,
                None,
            )
        }
        other => {
            return Err(audio(format!(
                "the output device uses {other}, which is not supported yet"
            )))
        }
    }
    .map_err(audio)?;
    if let Some(i) = &input {
        i.play().map_err(audio)?;
    }
    output.play().map_err(audio)?;
    Ok(Running {
        _input: input,
        _output: output,
        control,
        stats,
        sample_rate: rate,
    })
}

fn build_input(
    dev: &Device,
    format: SampleFormat,
    config: StreamConfig,
    producer: Producer,
) -> Result<Stream, DeviceError> {
    let err = |e: cpal::StreamError| eprintln!("audio stream error: {e}");
    match format {
        SampleFormat::F32 => dev.build_input_stream(
            &config,
            move |d: &[f32], _: &cpal::InputCallbackInfo| {
                producer.push(d);
            },
            err,
            None,
        ),
        SampleFormat::I16 => {
            let mut scratch: Vec<f32> = vec![];
            dev.build_input_stream(
                &config,
                move |d: &[i16], _: &cpal::InputCallbackInfo| {
                    scratch.clear();
                    scratch.extend(d.iter().map(|s| *s as f32 / 32768.0));
                    producer.push(&scratch);
                },
                err,
                None,
            )
        }
        other => {
            return Err(audio(format!(
                "the input device uses {other}, which is not supported yet"
            )))
        }
    }
    .map_err(audio)
}

/// A running microphone capture. Dropping it stops capture.
pub struct Capture {
    _stream: Stream,
    pub sample_rate: u32,
}

/// Capture the default microphone as mono blocks (channels averaged) and hand each to `on_block`
/// with the sample rate. For caption and voice-control tools that need no output.
pub fn capture_mic(
    mut on_block: impl FnMut(&[f32], u32) + Send + 'static,
) -> Result<Capture, DeviceError> {
    let host = cpal::default_host();
    let dev = host
        .default_input_device()
        .ok_or(DeviceError::NoDevice("input"))?;
    let cfg = dev.default_input_config().map_err(audio)?;
    let (rate, ch, format) = (
        cfg.sample_rate().0,
        cfg.channels() as usize,
        cfg.sample_format(),
    );
    let config: StreamConfig = cfg.into();
    let err = |e: cpal::StreamError| eprintln!("audio stream error: {e}");
    let mono = move |d: &[f32], f: &mut dyn FnMut(&[f32], u32)| {
        let m: Vec<f32> = d
            .chunks_exact(ch.max(1))
            .map(|fr| fr.iter().sum::<f32>() / ch as f32)
            .collect();
        f(&m, rate);
    };
    let stream = match format {
        SampleFormat::F32 => dev.build_input_stream(
            &config,
            move |d: &[f32], _: &cpal::InputCallbackInfo| mono(d, &mut on_block),
            err,
            None,
        ),
        SampleFormat::I16 => dev.build_input_stream(
            &config,
            move |d: &[i16], _: &cpal::InputCallbackInfo| {
                let f: Vec<f32> = d.iter().map(|s| *s as f32 / 32768.0).collect();
                mono(&f, &mut on_block)
            },
            err,
            None,
        ),
        other => {
            return Err(audio(format!(
                "the input device uses {other}, which is not supported yet"
            )))
        }
    }
    .map_err(audio)?;
    stream.play().map_err(audio)?;
    Ok(Capture {
        _stream: stream,
        sample_rate: rate,
    })
}
