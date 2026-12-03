//! Linux: a v4l2loopback device written with plain V4L2 ioctls, a PipeWire video node through a
//! GStreamer pipeline, and a virtual microphone made with `pactl` (works on PipeWire's PulseAudio
//! server and on PulseAudio itself).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use super::FrameSink;
use crate::config::VcamFormat;
use crate::transform;

// ---- V4L2 constants and the one struct we need (linux/videodev2.h) ----
const V4L2_BUF_TYPE_VIDEO_OUTPUT: u32 = 2;
const V4L2_PIX_FMT_YUYV: u32 = u32::from_le_bytes(*b"YUYV");
const V4L2_FIELD_NONE: u32 = 1;
const V4L2_COLORSPACE_SRGB: u32 = 8;

#[repr(C)]
#[derive(Clone, Copy)]
struct PixFormat {
    width: u32,
    height: u32,
    pixelformat: u32,
    field: u32,
    bytesperline: u32,
    sizeimage: u32,
    colorspace: u32,
    priv_: u32,
    flags: u32,
    ycbcr_enc: u32,
    quantization: u32,
    xfer_func: u32,
}

#[repr(C)]
struct V4l2Format {
    type_: u32,
    // The kernel union is 200 bytes and 8-aligned on 64-bit; pad to it.
    _pad: u32,
    pix: PixFormat,
    _rest: [u8; 200 - std::mem::size_of::<PixFormat>()],
}

// _IOWR('V', 5, struct v4l2_format) with sizeof == 208 on 64-bit, 204 on 32-bit.
fn vidioc_s_fmt() -> libc::c_ulong {
    let size = std::mem::size_of::<V4l2Format>() as libc::c_ulong;
    (3 << 30) | (size << 16) | ((b'V' as libc::c_ulong) << 8) | 5
}

/// Find `/dev/videoN` nodes whose driver is v4l2loopback (their sysfs name is the card label).
pub fn loopback_devices() -> Vec<(PathBuf, String)> {
    let mut v = Vec::new();
    let Ok(rd) = std::fs::read_dir("/sys/class/video4linux") else {
        return v;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let dev = e.path().join("device/driver");
        let is_loop = std::fs::read_link(dev)
            .map(|p| p.to_string_lossy().contains("v4l2loopback"))
            .unwrap_or(false)
            || Path::new("/sys/module/v4l2loopback").exists() && {
                // loopback devices have no parent device; real cameras do
                !e.path().join("device").exists()
            };
        if is_loop {
            let label = std::fs::read_to_string(e.path().join("name"))
                .unwrap_or_default()
                .trim()
                .to_string();
            v.push((PathBuf::from("/dev").join(&name), label));
        }
    }
    v.sort();
    v
}

pub fn v4l2loopback_present() -> bool {
    Path::new("/sys/module/v4l2loopback").exists()
}

pub fn pipewire_running() -> bool {
    Command::new("pw-cli")
        .arg("info")
        .arg("0")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Writes YUYV frames to a v4l2loopback output node.
pub struct V4l2Sink {
    file: File,
    fmt: Option<VcamFormat>,
}

impl V4l2Sink {
    pub fn open(dev: &Path) -> std::io::Result<V4l2Sink> {
        let file = OpenOptions::new().write(true).open(dev)?;
        Ok(V4l2Sink { file, fmt: None })
    }

    fn set_format(&mut self, f: VcamFormat) -> std::io::Result<()> {
        let mut vf = V4l2Format {
            type_: V4L2_BUF_TYPE_VIDEO_OUTPUT,
            _pad: 0,
            pix: PixFormat {
                width: f.width,
                height: f.height,
                pixelformat: V4L2_PIX_FMT_YUYV,
                field: V4L2_FIELD_NONE,
                bytesperline: f.width * 2,
                sizeimage: f.width * f.height * 2,
                colorspace: V4L2_COLORSPACE_SRGB,
                priv_: 0,
                flags: 0,
                ycbcr_enc: 0,
                quantization: 0,
                xfer_func: 0,
            },
            _rest: [0; 200 - std::mem::size_of::<PixFormat>()],
        };
        // SAFETY: `vf` matches the kernel's struct v4l2_format layout and outlives the call.
        let r = unsafe {
            libc::ioctl(
                self.file.as_raw_fd(),
                vidioc_s_fmt(),
                &mut vf as *mut V4l2Format,
            )
        };
        if r < 0 {
            return Err(std::io::Error::last_os_error());
        }
        self.fmt = Some(f);
        Ok(())
    }
}

impl FrameSink for V4l2Sink {
    fn write(&mut self, bgra: &[u8], fmt: VcamFormat) -> std::io::Result<()> {
        if self.fmt != Some(fmt) {
            self.set_format(fmt)?;
        }
        let yuy2 = transform::bgra_to_yuy2(bgra, fmt.width as usize, fmt.height as usize);
        self.file.write_all(&yuy2)
    }
}

/// A PipeWire video source node: raw BGRA frames go into a GStreamer pipeline whose
/// `pipewiresink` publishes them. Needs `gst-launch-1.0` with the PipeWire plugin
/// (`gstreamer1.0-pipewire` on Debian/Ubuntu).
pub struct PipewireSink {
    child: Child,
    stdin: std::process::ChildStdin,
}

impl PipewireSink {
    pub fn start(name: &str, fmt: VcamFormat) -> std::io::Result<PipewireSink> {
        let mut child = Command::new("gst-launch-1.0")
            .arg("-q")
            .args(["fdsrc", "fd=0", "blocksize=0", "do-timestamp=true", "!", "rawvideoparse"])
            .arg(format!("width={}", fmt.width))
            .arg(format!("height={}", fmt.height))
            .arg("format=bgra")
            .arg(format!("framerate={}/1", fmt.fps))
            .args(["!", "videoconvert", "!"])
            .arg(caps_to_i420(fmt))
            .args(["!", "pipewiresink", "mode=provide"])
            .arg(format!(
                "stream-properties=props,media.class=Video/Source,media.name={n},node.name=snapeye-camera,node.description={n}",
                n = name.replace(char::is_whitespace, "_")
            ))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| std::io::Error::other("no stdin"))?;
        Ok(PipewireSink { child, stdin })
    }
}

fn caps_to_i420(fmt: VcamFormat) -> String {
    format!(
        "video/x-raw,format=I420,width={},height={},framerate={}/1",
        fmt.width, fmt.height, fmt.fps
    )
}

impl FrameSink for PipewireSink {
    fn write(&mut self, bgra: &[u8], _: VcamFormat) -> std::io::Result<()> {
        self.stdin.write_all(bgra)
    }
}

impl Drop for PipewireSink {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn pactl(args: &[&str]) -> std::io::Result<String> {
    let out = Command::new("pactl").args(args).output()?;
    if !out.status.success() {
        return Err(std::io::Error::other(
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The virtual microphone: a null sink SnapEye plays the program audio into, and a source on top of
/// it that meeting apps list as a microphone. Both are unloaded on drop, so nothing is left behind.
pub struct VirtualMic {
    pub sink_name: String,
    pub source_name: String,
    modules: Vec<String>,
}

impl VirtualMic {
    pub fn create(name: &str) -> std::io::Result<VirtualMic> {
        let id: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect();
        let sink_name = format!("{id}_sink");
        let source_name = id;
        let m1 = pactl(&[
            "load-module",
            "module-null-sink",
            &format!("sink_name={sink_name}"),
            &format!("sink_properties=device.description={name:?}-output"),
        ])?;
        let m2 = match pactl(&[
            "load-module",
            "module-remap-source",
            &format!("master={sink_name}.monitor"),
            &format!("source_name={source_name}"),
            &format!("source_properties=device.description={name:?}"),
        ]) {
            Ok(m) => m,
            Err(e) => {
                let _ = pactl(&["unload-module", &m1]);
                return Err(e);
            }
        };
        Ok(VirtualMic {
            sink_name,
            source_name,
            modules: vec![m2, m1],
        })
    }
}

impl Drop for VirtualMic {
    fn drop(&mut self) {
        for m in self.modules.drain(..) {
            let _ = pactl(&["unload-module", &m]);
        }
    }
}

/// Source names the sound server currently lists (used by tests and the status line).
pub fn list_sources() -> Vec<String> {
    pactl(&["list", "short", "sources"])
        .map(|s| {
            s.lines()
                .filter_map(|l| l.split('\t').nth(1).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v4l2_format_struct_matches_kernel_size() {
        // struct v4l2_format is 208 bytes on 64-bit Linux (type + padding + 200-byte union).
        if cfg!(target_pointer_width = "64") {
            assert_eq!(std::mem::size_of::<V4l2Format>(), 208);
            assert_eq!(vidioc_s_fmt(), 0xC0D0_5605);
        }
        assert_eq!(std::mem::size_of::<PixFormat>(), 48);
    }
}

/// Plays the program audio into the virtual microphone's sink (`pacat` from the PulseAudio tools,
/// which PipeWire's Pulse server answers): interleaved 32-bit float stereo at 48 kHz.
pub struct MicFeed {
    child: Child,
    stdin: std::process::ChildStdin,
}

impl MicFeed {
    pub const RATE: u32 = 48_000;

    pub fn start(sink: &str) -> std::io::Result<MicFeed> {
        let mut child = Command::new("pacat")
            .args(["--playback", "--raw", "--format=float32le", "--channels=2"])
            .arg(format!("--rate={}", Self::RATE))
            .arg(format!("--device={sink}"))
            .arg("--client-name=SnapEye")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| std::io::Error::other("no stdin"))?;
        Ok(MicFeed { child, stdin })
    }

    /// Send one block (left and right of equal length).
    pub fn push(&mut self, left: &[f32], right: &[f32]) -> std::io::Result<()> {
        let mut bytes = Vec::with_capacity(left.len() * 8);
        for (l, r) in left.iter().zip(right) {
            bytes.extend_from_slice(&l.to_le_bytes());
            bytes.extend_from_slice(&r.to_le_bytes());
        }
        self.stdin.write_all(&bytes)
    }
}

impl Drop for MicFeed {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The virtual microphone with its audio feed, as the app runs it.
pub struct LinuxMic {
    feed: MicFeed,
    _mic: VirtualMic,
}

impl LinuxMic {
    pub fn start(name: &str) -> std::io::Result<LinuxMic> {
        let mic = VirtualMic::create(name)?;
        let feed = MicFeed::start(&mic.sink_name)?;
        Ok(LinuxMic { feed, _mic: mic })
    }

    pub fn push(&mut self, left: &[f32], right: &[f32]) -> std::io::Result<()> {
        self.feed.push(left, right)
    }
}

/// The virtual camera as the app runs it: a ring fed by a [`Session`](crate::session::Session) and a
/// pump writing it to a v4l2loopback device when one exists, else to a PipeWire video node.
pub struct LinuxCamera {
    session: Option<crate::session::Session>,
    pub via: String,
    pump: Option<super::Pump>,
}

impl LinuxCamera {
    pub fn start(cfg: crate::config::VcamConfig) -> Result<LinuxCamera, String> {
        let fmt = cfg.format.clamped();
        let ring = crate::ring::Ring::in_memory(crate::ring::DEFAULT_SLOTS, VcamFormat::MAX, fmt);
        let (sink, via): (Box<dyn FrameSink>, String) = if let Some((dev, label)) =
            loopback_devices().into_iter().next()
        {
            let s = V4l2Sink::open(&dev).map_err(|e| format!("{}: {e}", dev.display()))?;
            (Box::new(s), format!("v4l2loopback {label}"))
        } else if pipewire_running() {
            let s = PipewireSink::start(&cfg.name, fmt).map_err(|e| e.to_string())?;
            (Box::new(s), "PipeWire".to_string())
        } else {
            return Err(
                    "No virtual camera device: load v4l2loopback or run PipeWire with GStreamer's PipeWire plugin"
                        .into(),
                );
        };
        let session = crate::session::Session::start(ring.clone(), cfg, std::time::Instant::now())
            .map_err(|e| e.to_string())?;
        let pump = Some(super::Pump::start(ring, sink));
        Ok(LinuxCamera {
            session: Some(session),
            via,
            pump,
        })
    }

    /// The session pictures are sent through.
    pub fn session(&mut self) -> &mut crate::session::Session {
        self.session.as_mut().expect("the session lives until drop")
    }
}

impl Drop for LinuxCamera {
    fn drop(&mut self) {
        if let Some(s) = self.session.take() {
            s.stop();
        }
        if let Some(p) = self.pump.take() {
            p.stop();
        }
    }
}
