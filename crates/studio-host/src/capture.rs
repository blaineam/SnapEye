//! Desktop capture for the bound channels: open each device a channel is bound to, take the bound
//! device channels, average them to mono, bring them to 48 kHz and feed the channel. It follows the
//! protocol's description (`studio_audio_rt::inputs::Wiring`): it reports the machine's devices, a
//! device that goes away is closed (its channels read `missing`), and one that returns is opened
//! again with nothing to redo.
//!
//! Windows captures with WASAPI (cpal). Linux runs `pactl` to list and `parec` to capture, so the
//! app links no sound library (PipeWire answers both through its PulseAudio side). macOS and the
//! phones capture in their own apps.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use studio_audio_rt::inputs::{InputDevice, Route, Wiring};

/// Interleaved samples, how many channels they have, and their sample rate.
pub type Sink = Box<dyn FnMut(&[f32], usize, u32) + Send>;

/// An open device. Dropping it closes it.
pub trait Stream {
    /// False once the stream has failed (the device was unplugged): it is closed and reopened.
    fn alive(&mut self) -> bool;
}

/// A way to list and open input devices.
pub trait Backend {
    fn list(&mut self) -> Vec<InputDevice>;
    fn open(&mut self, device: &InputDevice, sink: Sink) -> Result<Box<dyn Stream>, String>;
}

/// Sends mono 48 kHz sound to a channel; returns how much that channel still has waiting.
pub type Feed = Arc<dyn Fn(&str, &[f32]) -> usize + Send + Sync>;

/// The rate the mixer runs at.
const RATE: u32 = 48_000;
/// Held back before the first block (and again after an underrun), so the mixer's own clock does
/// not run into gaps between the device's blocks: about 70 ms.
const PREFILL: usize = 3_200;
/// More than this waiting means the device runs faster than the mixer: drop old sound so the delay
/// does not grow. About a quarter of a second.
pub const MOST_WAITING: usize = 12_000;

/// Linear resampling of one mono stream to 48 kHz, across block boundaries.
#[derive(Default)]
struct Resampler {
    pos: f64,
    last: f32,
}

impl Resampler {
    fn run(&mut self, input: &[f32], from: u32, out: &mut Vec<f32>) {
        if from == RATE || from == 0 {
            out.extend_from_slice(input);
            return;
        }
        let step = f64::from(from) / f64::from(RATE);
        // position 0 is the last sample of the previous block, 1 is input[0]
        while self.pos < input.len() as f64 {
            let i = self.pos.floor() as usize;
            let frac = (self.pos - i as f64) as f32;
            let a = if i == 0 { self.last } else { input[i - 1] };
            let b = input[i];
            out.push(a + (b - a) * frac);
            self.pos += step;
        }
        self.pos -= input.len() as f64;
        if let Some(l) = input.last() {
            self.last = *l;
        }
    }
}

struct Lane {
    resampler: Resampler,
    waiting: VecDeque<f32>,
    primed: bool,
}

/// What one device's blocks become: each routed channel's mono input.
struct Demux {
    routes: Arc<Mutex<Vec<Route>>>,
    feed: Feed,
    lanes: BTreeMap<String, Lane>,
}

impl Demux {
    fn block(&mut self, data: &[f32], channels: usize, rate: u32) {
        if channels == 0 {
            return;
        }
        let routes = self
            .routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        self.lanes
            .retain(|id, _| routes.iter().any(|r| &r.channel == id));
        for r in &routes {
            let picks: Vec<usize> = r
                .channels
                .iter()
                .map(|n| *n as usize)
                .filter(|n| (1..=channels).contains(n))
                .map(|n| n - 1)
                .collect();
            if picks.is_empty() {
                continue;
            }
            let mono: Vec<f32> = data
                .chunks_exact(channels)
                .map(|f| picks.iter().map(|i| f[*i]).sum::<f32>() / picks.len() as f32)
                .collect();
            let lane = self.lanes.entry(r.channel.clone()).or_insert_with(|| Lane {
                resampler: Resampler::default(),
                waiting: VecDeque::new(),
                primed: false,
            });
            let mut at48 = Vec::with_capacity(mono.len() + 8);
            lane.resampler.run(&mono, rate, &mut at48);
            lane.waiting.extend(at48);
            if !lane.primed && lane.waiting.len() < PREFILL {
                continue;
            }
            lane.primed = true;
            let send: Vec<f32> = lane.waiting.drain(..).collect();
            let queued = (self.feed)(&r.channel, &send);
            // the mixer had run dry before this arrived: hold back again next time
            if queued <= send.len() {
                lane.primed = send.len() >= PREFILL;
            }
        }
    }
}

struct Open {
    stream: Box<dyn Stream>,
    routes: Arc<Mutex<Vec<Route>>>,
}

/// Keeps the open streams matching what the channels ask for. Call [`Feeder::sync`] often.
pub struct Feeder<B: Backend> {
    backend: B,
    wiring: Wiring,
    feed: Feed,
    open: BTreeMap<String, Open>,
    /// Ask the system for its devices every this many syncs (listing costs a program run or an
    /// enumeration; a new binding must not wait for it).
    list_every: u32,
    syncs: u32,
    devices: Vec<InputDevice>,
}

impl<B: Backend> Feeder<B> {
    pub fn new(backend: B, wiring: Wiring, feed: Feed) -> Self {
        Feeder {
            backend,
            wiring,
            feed,
            open: BTreeMap::new(),
            list_every: 1,
            syncs: 0,
            devices: vec![],
        }
    }

    /// List devices only every `n` syncs (the first one always lists).
    pub fn list_every(mut self, n: u32) -> Self {
        self.list_every = n.max(1);
        self
    }

    /// List the devices (reporting them), close what is gone or not wanted, open what is.
    pub fn sync(&mut self) {
        if self.syncs.is_multiple_of(self.list_every) {
            self.devices = self.backend.list();
        }
        self.syncs = self.syncs.wrapping_add(1);
        let devices = self.devices.clone();
        if self.wiring.devices() != devices {
            self.wiring.report(devices.clone());
        }
        let routes = self.wiring.routes();
        let mut wanted: BTreeMap<&str, Vec<Route>> = BTreeMap::new();
        for r in &routes {
            let there = devices
                .iter()
                .any(|d| d.id == r.device && r.channels.iter().all(|n| *n <= d.channels));
            if there {
                wanted.entry(r.device.as_str()).or_default().push(r.clone());
            }
        }
        self.open
            .retain(|id, o| wanted.contains_key(id.as_str()) && o.stream.alive());
        for (id, rs) in wanted {
            if let Some(o) = self.open.get(id) {
                *o.routes.lock().unwrap_or_else(|e| e.into_inner()) = rs;
                continue;
            }
            let Some(device) = devices.iter().find(|d| d.id == id) else {
                continue;
            };
            let shared = Arc::new(Mutex::new(rs));
            let mut demux = Demux {
                routes: shared.clone(),
                feed: self.feed.clone(),
                lanes: BTreeMap::new(),
            };
            let sink: Sink = Box::new(move |d, c, r| demux.block(d, c, r));
            match self.backend.open(device, sink) {
                Ok(stream) => {
                    self.open.insert(
                        id.to_string(),
                        Open {
                            stream,
                            routes: shared,
                        },
                    );
                }
                Err(e) => eprintln!("input {}: {e}", device.name),
            }
        }
    }

    /// The devices open now.
    pub fn open_devices(&self) -> Vec<String> {
        self.open.keys().cloned().collect()
    }
}

/// The running capture thread. Dropping it closes every stream.
pub struct CaptureThread {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for CaptureThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Run a feeder on a thread of its own (streams are made and dropped there), syncing a few times a
/// second so a binding takes effect at once and a plugged device within a second or two.
pub fn spawn<B: Backend + 'static>(
    make: impl FnOnce() -> B + Send + 'static,
    wiring: Wiring,
    feed: Feed,
) -> Option<CaptureThread> {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::Builder::new()
        .name("input-capture".into())
        .spawn(move || {
            // bindings are followed every 0.4 s, devices listed every 2 s
            let mut feeder = Feeder::new(make(), wiring, feed).list_every(5);
            while !flag.load(Ordering::SeqCst) {
                feeder.sync();
                // short naps so stopping does not wait
                for _ in 0..4 {
                    if flag.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        })
        .ok()?;
    Some(CaptureThread {
        stop,
        thread: Some(thread),
    })
}

#[cfg(windows)]
pub mod wasapi {
    //! WASAPI through cpal. A device's id is its name.
    use super::*;
    use studio_audio_rt::device;

    #[derive(Default)]
    pub struct Wasapi;

    struct Open {
        _capture: device::Capture,
        broken: Arc<AtomicBool>,
    }

    impl Stream for Open {
        fn alive(&mut self) -> bool {
            !self.broken.load(Ordering::SeqCst)
        }
    }

    impl Backend for Wasapi {
        fn list(&mut self) -> Vec<InputDevice> {
            device::list_inputs()
                .into_iter()
                .map(|d| InputDevice {
                    id: d.name.clone(),
                    name: d.name,
                    channels: d.channels,
                    default: d.default,
                })
                .collect()
        }

        fn open(
            &mut self,
            device: &InputDevice,
            mut sink: Sink,
        ) -> Result<Box<dyn Stream>, String> {
            let broken = Arc::new(AtomicBool::new(false));
            let flag = broken.clone();
            let capture = device::open_input(
                &device.id,
                move |d, c, r| sink(d, c, r),
                move || flag.store(true, Ordering::SeqCst),
            )
            .map_err(|e| e.to_string())?;
            Ok(Box::new(Open {
                _capture: capture,
                broken,
            }))
        }
    }
}

pub mod pulse {
    //! PulseAudio (and PipeWire through it) by the `pactl` and `parec` programs.
    use super::*;
    use std::io::Read;
    use std::process::{Child, Command, Stdio};

    /// The sources in `pactl list sources`, without the monitors of outputs. `default` is the
    /// name `pactl get-default-source` printed.
    pub fn parse_sources(listing: &str, default: &str) -> Vec<InputDevice> {
        let mut out = vec![];
        let (mut name, mut label, mut channels) = (String::new(), String::new(), 0u32);
        let mut flush = |name: &mut String, label: &mut String, channels: &mut u32| {
            if !name.is_empty() && *channels > 0 && !name.ends_with(".monitor") {
                out.push(InputDevice {
                    id: name.clone(),
                    name: if label.is_empty() {
                        name.clone()
                    } else {
                        label.clone()
                    },
                    channels: *channels,
                    default: name == default.trim(),
                });
            }
            name.clear();
            label.clear();
            *channels = 0;
        };
        for line in listing.lines() {
            let t = line.trim();
            if t.starts_with("Source #") {
                flush(&mut name, &mut label, &mut channels);
            } else if let Some(v) = t.strip_prefix("Name:") {
                name = v.trim().into();
            } else if let Some(v) = t.strip_prefix("Description:") {
                label = v.trim().into();
            } else if let Some(v) = t.strip_prefix("Sample Specification:") {
                // "s16le 2ch 48000Hz"
                channels = v
                    .split_whitespace()
                    .find_map(|w| w.strip_suffix("ch"))
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0);
            }
        }
        flush(&mut name, &mut label, &mut channels);
        out
    }

    /// The `parec` arguments that deliver every channel of `device` as raw 48 kHz floats.
    pub fn record_args(device: &InputDevice) -> Vec<String> {
        vec![
            format!("--device={}", device.id),
            "--rate=48000".into(),
            format!("--channels={}", device.channels),
            "--format=float32le".into(),
            "--raw".into(),
            "--no-remap".into(),
            "--no-remix".into(),
            "--latency-msec=20".into(),
        ]
    }

    pub struct Pulse {
        pactl: String,
        parec: String,
    }

    impl Default for Pulse {
        fn default() -> Self {
            Pulse {
                pactl: "pactl".into(),
                parec: "parec".into(),
            }
        }
    }

    impl Pulse {
        /// With other programs in place of `pactl` and `parec` (tests).
        pub fn with_programs(pactl: &str, parec: &str) -> Self {
            Pulse {
                pactl: pactl.into(),
                parec: parec.into(),
            }
        }

        fn run(&self, args: &[&str]) -> String {
            Command::new(&self.pactl)
                .args(args)
                .env("LC_ALL", "C")
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default()
        }
    }

    struct Recording {
        child: Child,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Stream for Recording {
        fn alive(&mut self) -> bool {
            matches!(self.child.try_wait(), Ok(None))
        }
    }

    impl Drop for Recording {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    impl Backend for Pulse {
        fn list(&mut self) -> Vec<InputDevice> {
            let default = self.run(&["get-default-source"]);
            parse_sources(&self.run(&["list", "sources"]), &default)
        }

        fn open(
            &mut self,
            device: &InputDevice,
            mut sink: Sink,
        ) -> Result<Box<dyn Stream>, String> {
            let channels = device.channels as usize;
            let mut child = Command::new(&self.parec)
                .args(record_args(device))
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("parec could not start: {e}"))?;
            let mut out = child.stdout.take().ok_or("parec gave no output")?;
            let thread = std::thread::Builder::new()
                .name("parec".into())
                .spawn(move || {
                    let frame = channels * 4;
                    let mut buf = vec![0u8; frame * 960];
                    let mut have = 0;
                    while let Ok(n) = out.read(&mut buf[have..]) {
                        if n == 0 {
                            break;
                        }
                        have += n;
                        let whole = have / frame * frame;
                        if whole > 0 {
                            let samples: Vec<f32> = buf[..whole]
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .map(|b| f32::from_le_bytes(*b))
                                .collect();
                            sink(&samples, channels, RATE);
                            buf.copy_within(whole..have, 0);
                            have -= whole;
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
            Ok(Box::new(Recording {
                child,
                thread: Some(thread),
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: &str, channels: u32) -> InputDevice {
        InputDevice {
            id: id.into(),
            name: id.to_uppercase(),
            channels,
            default: false,
        }
    }

    /// A backend whose devices the test plugs and unplugs, and whose blocks the test pushes.
    #[derive(Clone, Default)]
    struct Fake {
        devices: Arc<Mutex<Vec<InputDevice>>>,
        sinks: Arc<Mutex<BTreeMap<String, Sink>>>,
        broken: Arc<Mutex<Vec<String>>>,
        opened: Arc<Mutex<Vec<String>>>,
    }

    struct FakeStream {
        id: String,
        broken: Arc<Mutex<Vec<String>>>,
        sinks: Arc<Mutex<BTreeMap<String, Sink>>>,
    }

    impl Stream for FakeStream {
        fn alive(&mut self) -> bool {
            !self.broken.lock().unwrap().contains(&self.id)
        }
    }

    impl Drop for FakeStream {
        fn drop(&mut self) {
            self.sinks.lock().unwrap().remove(&self.id);
        }
    }

    impl Backend for Fake {
        fn list(&mut self) -> Vec<InputDevice> {
            self.devices.lock().unwrap().clone()
        }
        fn open(&mut self, d: &InputDevice, sink: Sink) -> Result<Box<dyn Stream>, String> {
            self.opened.lock().unwrap().push(d.id.clone());
            self.sinks.lock().unwrap().insert(d.id.clone(), sink);
            Ok(Box::new(FakeStream {
                id: d.id.clone(),
                broken: self.broken.clone(),
                sinks: self.sinks.clone(),
            }))
        }
    }

    impl Fake {
        /// A block in which channel `n` (1-based) of the device holds the value `n / 100`.
        fn push(&self, id: &str, channels: usize, frames: usize, rate: u32) {
            let data: Vec<f32> = (0..frames)
                .flat_map(|_| (1..=channels).map(|n| n as f32 / 100.0))
                .collect();
            if let Some(s) = self.sinks.lock().unwrap().get_mut(id) {
                s(&data, channels, rate);
            }
        }
    }

    type Heard = Arc<Mutex<BTreeMap<String, Vec<f32>>>>;

    fn listener() -> (Heard, Feed) {
        let heard: Heard = Default::default();
        let h = heard.clone();
        let feed: Feed = Arc::new(move |ch, s| {
            let mut g = h.lock().unwrap();
            let v = g.entry(ch.to_string()).or_default();
            v.extend_from_slice(s);
            v.len()
        });
        (heard, feed)
    }

    /// A surface with channels bound, so the wiring is exactly what the presses make.
    fn wired(binds: &[(&str, &str, &[u32])]) -> (studio_audio_rt::inputs::InputsSurface, Wiring) {
        use studio_audio::mixer::{Bus, Channel};
        use studio_core::ui::Surface;
        let e = studio_audio_rt::engine::Engine::new(
            48_000,
            vec![Channel::new("spare", "Spare", "master")],
            vec![Bus::new("master", "Master")],
            "master",
        );
        let mut s = studio_audio_rt::inputs::InputsSurface::new(
            Arc::new(Mutex::new(e)),
            Box::new(studio_audio_rt::inputs::NoPlugins),
        );
        for (ch, device, channels) in binds {
            s.press(
                0,
                "channel_add",
                Some(&serde_json::json!({"id": ch, "name": ch, "input": {"device": device, "channels": channels}})),
            )
            .unwrap();
        }
        let w = s.wiring();
        (s, w)
    }

    #[test]
    fn each_bound_channel_gets_its_own_device_channels_as_mono() {
        let fake = Fake::default();
        *fake.devices.lock().unwrap() = vec![dev("usb", 8)];
        let (_s, w) = wired(&[("vocal", "usb", &[3]), ("sum", "usb", &[5, 6])]);
        let (heard, feed) = listener();
        let mut f = Feeder::new(fake.clone(), w, feed);
        f.sync();
        assert_eq!(
            f.open_devices(),
            ["usb"],
            "one stream however many channels use it"
        );
        for _ in 0..10 {
            fake.push("usb", 8, 480, 48_000);
        }
        let h = heard.lock().unwrap();
        assert!(h["vocal"].iter().all(|v| (v - 0.03).abs() < 1e-6));
        assert!(
            h["sum"].iter().all(|v| (v - 0.055).abs() < 1e-6),
            "5 and 6 averaged"
        );
        assert_eq!(
            h["vocal"].len(),
            4_800,
            "nothing lost once the hold-back is past"
        );
    }

    #[test]
    fn sound_is_held_back_briefly_before_the_first_block() {
        let fake = Fake::default();
        *fake.devices.lock().unwrap() = vec![dev("usb", 2)];
        let (_s, w) = wired(&[("a", "usb", &[1])]);
        let (heard, feed) = listener();
        let mut f = Feeder::new(fake.clone(), w, feed);
        f.sync();
        fake.push("usb", 2, 480, 48_000);
        assert!(heard.lock().unwrap().get("a").is_none(), "10 ms is held");
        for _ in 0..6 {
            fake.push("usb", 2, 480, 48_000);
        }
        assert_eq!(
            heard.lock().unwrap()["a"].len(),
            3_360,
            "all of it, once there is enough"
        );
    }

    #[test]
    fn a_device_at_44100_arrives_at_48000() {
        let fake = Fake::default();
        *fake.devices.lock().unwrap() = vec![dev("cam", 1)];
        let (_s, w) = wired(&[("a", "cam", &[1])]);
        let (heard, feed) = listener();
        let mut f = Feeder::new(fake.clone(), w, feed);
        f.sync();
        for _ in 0..100 {
            fake.push("cam", 1, 441, 44_100);
        }
        let n = heard.lock().unwrap()["a"].len();
        assert!(
            (47_990..=48_010).contains(&n),
            "one second in, one second out: {n}"
        );
        assert!(heard.lock().unwrap()["a"]
            .iter()
            .skip(2)
            .all(|v| (v - 0.01).abs() < 1e-6));
    }

    #[test]
    fn unplugging_closes_and_replugging_opens_again_and_the_surface_hears_of_both() {
        use studio_core::ui::Surface;
        let fake = Fake::default();
        *fake.devices.lock().unwrap() = vec![dev("usb", 4)];
        let (s, w) = wired(&[("a", "usb", &[2])]);
        let state_of = |s: &studio_audio_rt::inputs::InputsSurface| {
            s.state()
                .items
                .into_iter()
                .find(|i| i["id"] == "a" && i["kind"] == "channel")
                .unwrap()["device_state"]
                .clone()
        };
        let (_h, feed) = listener();
        let mut f = Feeder::new(fake.clone(), w, feed);
        f.sync();
        assert_eq!(state_of(&s), "ok");
        fake.devices.lock().unwrap().clear();
        f.sync();
        assert!(f.open_devices().is_empty());
        assert_eq!(state_of(&s), "missing");
        *fake.devices.lock().unwrap() = vec![dev("usb", 4)];
        f.sync();
        assert_eq!(f.open_devices(), ["usb"]);
        assert_eq!(state_of(&s), "ok");
        // a stream that broke while the device is still listed is reopened
        fake.broken.lock().unwrap().push("usb".into());
        f.sync();
        fake.broken.lock().unwrap().clear();
        f.sync();
        assert_eq!(fake.opened.lock().unwrap().len(), 3);
    }

    #[test]
    fn rebinding_and_unbinding_take_effect_without_reopening_the_device() {
        use studio_core::ui::Surface;
        let fake = Fake::default();
        *fake.devices.lock().unwrap() = vec![dev("usb", 4)];
        let (mut s, w) = wired(&[("a", "usb", &[1])]);
        let (heard, feed) = listener();
        let mut f = Feeder::new(fake.clone(), w, feed);
        f.sync();
        for _ in 0..8 {
            fake.push("usb", 4, 480, 48_000);
        }
        s.press(
            0,
            "channel_input",
            Some(&serde_json::json!({"id": "a", "device": "usb", "channels": [4]})),
        )
        .unwrap();
        f.sync();
        heard.lock().unwrap().clear();
        fake.push("usb", 4, 4_800, 48_000);
        assert!(heard.lock().unwrap()["a"]
            .iter()
            .all(|v| (v - 0.04).abs() < 1e-6));
        assert_eq!(fake.opened.lock().unwrap().len(), 1);
        s.press(
            0,
            "channel_input",
            Some(&serde_json::json!({"id": "a", "device": null})),
        )
        .unwrap();
        f.sync();
        assert!(
            f.open_devices().is_empty(),
            "nothing wants the device: it is closed"
        );
    }

    #[test]
    fn devices_are_listed_now_and_then_but_bindings_are_followed_every_time() {
        let fake = Fake::default();
        *fake.devices.lock().unwrap() = vec![dev("usb", 2)];
        let (_s, w) = wired(&[("a", "usb", &[1])]);
        let (_h, feed) = listener();
        let mut f = Feeder::new(fake.clone(), w.clone(), feed).list_every(3);
        f.sync();
        assert_eq!(f.open_devices(), ["usb"], "the first sync lists and opens");
        fake.devices.lock().unwrap().clear();
        f.sync();
        f.sync();
        assert_eq!(f.open_devices(), ["usb"], "not listed again yet");
        f.sync();
        assert!(
            f.open_devices().is_empty(),
            "the third sync later it is gone"
        );
        assert!(w.devices().is_empty());
    }

    #[test]
    fn pactl_sources_are_read_without_the_monitors() {
        let listing = "Source #0\n\tState: SUSPENDED\n\tName: alsa_output.pci.analog-stereo.monitor\n\tDescription: Monitor of Built-in Audio\n\tSample Specification: s32le 2ch 48000Hz\nSource #1\n\tName: alsa_input.usb-Focusrite_Scarlett_18i20-00.multichannel-input\n\tDescription: Scarlett 18i20 USB\n\tSample Specification: s32le 18ch 48000Hz\nSource #2\n\tName: alsa_input.pci.analog-stereo\n\tDescription: Built-in Audio Analog Stereo\n\tSample Specification: s16le 2ch 44100Hz\n";
        let d = pulse::parse_sources(listing, "alsa_input.pci.analog-stereo\n");
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].channels, d[0].default), (18, false));
        assert_eq!(d[1].name, "Built-in Audio Analog Stereo");
        assert!(d[1].default);
        let args = pulse::record_args(&d[0]);
        assert!(args.contains(&"--channels=18".to_string()));
        assert!(args.contains(&"--no-remap".to_string()));
        assert!(args[0].starts_with("--device=alsa_input.usb-Focusrite"));
    }

    /// The real process plumbing, with a stand-in for `parec` that writes known frames.
    #[cfg(unix)]
    #[test]
    fn a_recorder_programs_output_reaches_the_channel_and_its_exit_is_noticed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("capture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // two channels: 0.25 and 0.5, for 8192 frames, then the program ends
        let mut data = vec![];
        for _ in 0..8192 {
            data.extend_from_slice(&0.25f32.to_le_bytes());
            data.extend_from_slice(&0.5f32.to_le_bytes());
        }
        std::fs::write(dir.join("frames.raw"), &data).unwrap();
        let parec = dir.join("parec");
        std::fs::write(
            &parec,
            format!("#!/bin/sh\ncat '{}'\n", dir.join("frames.raw").display()),
        )
        .unwrap();
        std::fs::set_permissions(&parec, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (heard, feed) = listener();
        let mut backend = pulse::Pulse::with_programs("false", parec.to_str().unwrap());
        let routes = Arc::new(Mutex::new(vec![Route {
            channel: "a".into(),
            device: "x".into(),
            channels: vec![2],
        }]));
        let mut demux = Demux {
            routes,
            feed,
            lanes: BTreeMap::new(),
        };
        let mut stream = backend
            .open(&dev("x", 2), Box::new(move |d, c, r| demux.block(d, c, r)))
            .unwrap();
        for _ in 0..200 {
            if !stream.alive()
                && heard
                    .lock()
                    .unwrap()
                    .get("a")
                    .is_some_and(|v| v.len() >= 8192)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!stream.alive(), "the recorder ended: the stream says so");
        let h = heard.lock().unwrap();
        assert_eq!(h["a"].len(), 8192);
        assert!(h["a"].iter().all(|v| *v == 0.5));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
