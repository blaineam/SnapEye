//! Real audio devices through cpal (WASAPI on Windows, CoreAudio on macOS, ALSA on Linux).
//!
//! One duplex run: an input device feeds the engine's channels, the engine's program goes to the
//! output device. The output callback owns the engine (`DuplexCore`); the input callback writes
//! into a lock-free ring; the control side talks to the engine through `Running::control`
//! (commands applied between blocks). No mutex is taken in either callback.

use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};

use crate::duplex::{Control, DuplexCore, InputPort, Stats};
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
    _inputs: Vec<Stream>,
    _output: Stream,
    /// Change the engine while it runs.
    pub control: Control,
    pub stats: Arc<Stats>,
    pub sample_rate: u32,
}

#[derive(Default)]
pub struct Options {
    /// Channel ids for the default input device's channels, in order (`""` skips a channel).
    pub input_channels: Vec<String>,
    /// More input devices by name (a camera's own microphone, a USB audio interface), each with
    /// the ids its channels go to. Use [`list_input_devices`] for the names, and
    /// `camera_mic::match_camera_microphone` to find the one that belongs to a camera.
    pub extra_inputs: Vec<ExtraInput>,
}

pub struct ExtraInput {
    pub device: String,
    pub channel_ids: Vec<String>,
}

/// Names of the input devices on this machine.
pub fn list_input_devices() -> Vec<String> {
    cpal::default_host()
        .input_devices()
        .map(|d| {
            d.filter_map(|d| d.description().ok().map(|x| x.name().to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// An input device with its channel count, for the `input_devices` press: the app passes
/// `{id: name, name, channels, default}` for each.
#[derive(Clone, Debug, PartialEq)]
pub struct InputInfo {
    pub name: String,
    pub channels: u32,
    pub default: bool,
}

/// The input devices on this machine with how many channels each delivers (an interface with
/// eighteen inputs lists eighteen).
pub fn list_inputs() -> Vec<InputInfo> {
    let host = cpal::default_host();
    let default = host
        .default_input_device()
        .and_then(|d| d.description().ok().map(|x| x.name().to_string()));
    host.input_devices()
        .map(|devs| {
            devs.filter_map(|d| {
                let name = d.description().ok()?.name().to_string();
                let channels = d.default_input_config().ok()?.channels() as u32;
                Some(InputInfo {
                    default: default.as_deref() == Some(name.as_str()),
                    name,
                    channels,
                })
            })
            .collect()
        })
        .unwrap_or_default()
}

/// The default input and output devices' common sample rate: the output device's.
pub fn default_rate() -> Result<u32, DeviceError> {
    let host = cpal::default_host();
    let out = host
        .default_output_device()
        .ok_or(DeviceError::NoDevice("output"))?;
    Ok(out.default_output_config().map_err(audio)?.sample_rate())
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
    let rate = out_cfg.sample_rate();
    let engine = make_engine(rate);

    // Inputs: the default device for `input_channels`, and any named extra devices.
    let mut ports: Vec<InputPort> = vec![];
    let mut streams: Vec<Stream> = vec![];
    let mut open = |dev: &Device, ids: Vec<String>| -> Result<(), DeviceError> {
        let cfg = dev.default_input_config().map_err(audio)?;
        let channels = cfg.channels() as usize;
        let (producer, consumer) = ring(rate as usize * 2);
        streams.push(build_input(dev, cfg.sample_format(), cfg.into(), producer)?);
        ports.push(InputPort {
            ids,
            channels,
            ring: consumer,
        });
        Ok(())
    };
    if !opts.input_channels.is_empty() {
        if let Some(dev) = host.default_input_device() {
            open(&dev, opts.input_channels)?;
        }
    }
    for extra in opts.extra_inputs {
        let dev = host
            .input_devices()
            .map_err(audio)?
            .find(|d| d.description().is_ok_and(|n| n.name() == extra.device))
            .ok_or_else(|| {
                audio(format!(
                    "the input device \"{}\" is not there",
                    extra.device
                ))
            })?;
        open(&dev, extra.channel_ids)?;
    }

    let out_channels = out_cfg.channels() as usize;
    let format = out_cfg.sample_format();
    let config: StreamConfig = out_cfg.into();
    let (mut core, control, stats) = DuplexCore::with_ports(engine, ports);
    let mut mix = move |out: &mut [f32]| core.fill(out, out_channels);
    let err = |e: cpal::Error| eprintln!("audio stream error: {e}");
    let output = match format {
        SampleFormat::F32 => out_dev.build_output_stream(
            config,
            move |d: &mut [f32], _: &cpal::OutputCallbackInfo| mix(d),
            err,
            None,
        ),
        SampleFormat::I16 => {
            let mut scratch: Vec<f32> = vec![];
            out_dev.build_output_stream(
                config,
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
    for i in &streams {
        i.play().map_err(audio)?;
    }
    output.play().map_err(audio)?;
    Ok(Running {
        _inputs: streams,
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
    let err = |e: cpal::Error| eprintln!("audio stream error: {e}");
    match format {
        SampleFormat::F32 => dev.build_input_stream(
            config,
            move |d: &[f32], _: &cpal::InputCallbackInfo| {
                producer.push(d);
            },
            err,
            None,
        ),
        SampleFormat::I16 => {
            let mut scratch: Vec<f32> = vec![];
            dev.build_input_stream(
                config,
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

/// Capture every channel of the input called `name`, interleaved, as the device delivers it:
/// `on_block(samples, channels, sample_rate)`. `on_error` runs if the stream breaks (unplugged).
pub fn open_input(
    name: &str,
    mut on_block: impl FnMut(&[f32], usize, u32) + Send + 'static,
    mut on_error: impl FnMut() + Send + 'static,
) -> Result<Capture, DeviceError> {
    let host = cpal::default_host();
    let dev = host
        .input_devices()
        .map_err(audio)?
        .find(|d| d.description().is_ok_and(|n| n.name() == name))
        .ok_or_else(|| audio(format!("the input device \"{name}\" is not there")))?;
    let cfg = dev.default_input_config().map_err(audio)?;
    let (rate, ch, format) = (
        cfg.sample_rate(),
        cfg.channels() as usize,
        cfg.sample_format(),
    );
    let config: StreamConfig = cfg.into();
    let err = move |e: cpal::Error| {
        eprintln!("audio stream error: {e}");
        on_error();
    };
    let stream = match format {
        SampleFormat::F32 => dev.build_input_stream(
            config,
            move |d: &[f32], _: &cpal::InputCallbackInfo| on_block(d, ch, rate),
            err,
            None,
        ),
        SampleFormat::I16 => {
            let mut scratch: Vec<f32> = vec![];
            dev.build_input_stream(
                config,
                move |d: &[i16], _: &cpal::InputCallbackInfo| {
                    scratch.clear();
                    scratch.extend(d.iter().map(|s| *s as f32 / 32768.0));
                    on_block(&scratch, ch, rate);
                },
                err,
                None,
            )
        }
        SampleFormat::I32 => {
            let mut scratch: Vec<f32> = vec![];
            dev.build_input_stream(
                config,
                move |d: &[i32], _: &cpal::InputCallbackInfo| {
                    scratch.clear();
                    scratch.extend(d.iter().map(|s| *s as f32 / 2_147_483_648.0));
                    on_block(&scratch, ch, rate);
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
    .map_err(audio)?;
    stream.play().map_err(audio)?;
    Ok(Capture {
        _stream: stream,
        sample_rate: rate,
    })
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
        cfg.sample_rate(),
        cfg.channels() as usize,
        cfg.sample_format(),
    );
    let config: StreamConfig = cfg.into();
    let err = |e: cpal::Error| eprintln!("audio stream error: {e}");
    let mono = move |d: &[f32], f: &mut dyn FnMut(&[f32], u32)| {
        let m: Vec<f32> = d
            .chunks_exact(ch.max(1))
            .map(|fr| fr.iter().sum::<f32>() / ch as f32)
            .collect();
        f(&m, rate);
    };
    let stream = match format {
        SampleFormat::F32 => dev.build_input_stream(
            config,
            move |d: &[f32], _: &cpal::InputCallbackInfo| mono(d, &mut on_block),
            err,
            None,
        ),
        SampleFormat::I16 => dev.build_input_stream(
            config,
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
