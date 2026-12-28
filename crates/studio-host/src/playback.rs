//! Monitor playback for the desktop apps: the monitor bus (the channels switched to monitor, not
//! delayed) goes to the system's default output or a chosen one. Nothing is opened until something
//! is monitored, and monitoring starts off, so a microphone next to speakers cannot howl on first
//! launch. A few blocks at most are ever waiting: if the output falls behind, sound is dropped
//! rather than delayed.
//!
//! Windows plays with WASAPI (cpal); Linux with `pacat`, so the app links no sound library. Where
//! there is no way to play, the host does not offer the monitor switch at all.
//!
//! Latency: the mixer works in 33 ms blocks, so monitoring is some 70 to 120 ms behind. That is fine
//! for checking levels, music and a guest; it is not for a singer monitoring their own voice (use
//! the interface's direct monitoring for that).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use studio_core::time::Micros;
use studio_core::ui::{OptionView, PressError, StateView, Surface};

/// An open output taking interleaved stereo at 48 kHz.
pub trait Output {
    /// False when the output has broken (unplugged, the player exited): it is reopened.
    fn write(&mut self, interleaved: &[f32]) -> bool;
    /// How many times the device has asked for sound, where the backend can tell (else 0).
    fn callbacks(&self) -> u64 {
        0
    }
}

/// What the playback has done, for diagnostics and the checks on real devices.
#[derive(Default)]
pub struct Stats {
    pub opened: AtomicU64,
    pub closed: AtomicU64,
    /// The most callbacks any one output made.
    pub callbacks: AtomicU64,
}

/// A way to list outputs and open one (`None`: the system's default). Used on one thread.
pub trait OutputBackend: Send {
    /// `(id, name)` of the outputs there are.
    fn list(&mut self) -> Vec<(String, String)>;
    fn open(&mut self, device: Option<&str>) -> Result<Box<dyn Output>, String>;
}

/// Blocks (33 ms each) that may wait for the output.
const QUEUE: usize = 3;
/// Silence this long closes the output (nothing is monitored any more).
const IDLE: Duration = Duration::from_secs(3);
/// How often the output list is read again.
const RELIST: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Choice {
    /// The chosen output; `None` is the system default.
    device: Option<String>,
    outputs: Vec<(String, String)>,
}

/// The running playback thread; hand it the monitor bus block by block.
pub struct Playback {
    blocks: SyncSender<Vec<f32>>,
    choice: Arc<Mutex<Choice>>,
    stop: Arc<AtomicBool>,
    stats: Arc<Stats>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Playback {
    pub fn stats(&self) -> Arc<Stats> {
        self.stats.clone()
    }

    pub fn start(backend: impl OutputBackend + 'static) -> Option<Playback> {
        Playback::start_with_idle(backend, IDLE)
    }

    fn start_with_idle(backend: impl OutputBackend + 'static, idle: Duration) -> Option<Playback> {
        let (blocks, rx) = sync_channel(QUEUE);
        let choice = Arc::new(Mutex::new(Choice::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (c, f) = (choice.clone(), stop.clone());
        let stats = Arc::new(Stats::default());
        let counted = stats.clone();
        let thread = std::thread::Builder::new()
            .name("monitor-out".into())
            .spawn(move || run(backend, rx, &c, &f, idle, &counted))
            .ok()?;
        Some(Playback {
            blocks,
            choice,
            stop,
            stats,
            thread: Some(thread),
        })
    }

    /// One block of the monitor bus. Never waits: a full queue drops the block.
    pub fn feed(&self) -> impl Fn(&[f32], &[f32]) + Send + Sync + 'static {
        let tx = self.blocks.clone();
        move |l, r| {
            let both: Vec<f32> = l.iter().zip(r).flat_map(|(a, b)| [*a, *b]).collect();
            if let Err(TrySendError::Disconnected(_)) = tx.try_send(both) {
                // the thread is gone with the engine
            }
        }
    }

    /// The control for which output to use.
    pub fn surface(&self) -> PlaybackSurface {
        PlaybackSurface {
            choice: self.choice.clone(),
            external: false,
        }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(
    mut backend: impl OutputBackend,
    rx: Receiver<Vec<f32>>,
    choice: &Mutex<Choice>,
    stop: &AtomicBool,
    idle: Duration,
    stats: &Stats,
) {
    // close the output, counting it
    let close = |open: &mut Option<(Option<String>, Box<dyn Output>)>| {
        if let Some((_, o)) = open.take() {
            stats.callbacks.fetch_max(o.callbacks(), Ordering::SeqCst);
            drop(o);
            stats.closed.fetch_add(1, Ordering::SeqCst);
        }
    };
    let lock = || choice.lock().unwrap_or_else(|e| e.into_inner());
    let mut open: Option<(Option<String>, Box<dyn Output>)> = None;
    let mut last_sound = Instant::now();
    let mut listed: Option<Instant> = None;
    let mut retry_after = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        if listed.is_none_or(|t| t.elapsed() > RELIST) {
            let outputs = backend.list();
            lock().outputs = outputs;
            listed = Some(Instant::now());
        }
        let block = match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(b) => b,
            Err(RecvTimeoutError::Timeout) => {
                if open.is_some() && last_sound.elapsed() > idle {
                    close(&mut open);
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let sound = block.iter().any(|v| v.abs() > 1e-5);
        if sound {
            last_sound = Instant::now();
        } else if open.is_none() {
            continue; // silence opens nothing
        } else if last_sound.elapsed() > idle {
            close(&mut open);
            continue;
        }
        let wanted = lock().device.clone();
        if open.as_ref().is_some_and(|(d, _)| *d != wanted) {
            close(&mut open);
        }
        if open.is_none() {
            if Instant::now() < retry_after {
                continue;
            }
            match backend.open(wanted.as_deref()) {
                Ok(o) => {
                    stats.opened.fetch_add(1, Ordering::SeqCst);
                    open = Some((wanted, o));
                }
                Err(e) => {
                    eprintln!("monitor output: {e}");
                    retry_after = Instant::now() + Duration::from_secs(2);
                    continue;
                }
            }
        }
        if let Some((_, o)) = &mut open {
            let ok = o.write(&block);
            stats.callbacks.fetch_max(o.callbacks(), Ordering::SeqCst);
            if !ok {
                close(&mut open);
                retry_after = Instant::now() + Duration::from_millis(500);
            }
        }
    }
    close(&mut open);
}

/// The option `monitor_output`: which output the monitor plays on ("" is the system default).
pub struct PlaybackSurface {
    choice: Arc<Mutex<Choice>>,
    /// The app plays the monitor itself and reports its outputs (`output_devices`).
    external: bool,
}

/// For an app that plays the monitor itself (the macOS app through the C interface): it reports
/// its output devices with the press `output_devices` and plays on the one `monitor_output` names.
pub fn external_surface() -> PlaybackSurface {
    PlaybackSurface {
        choice: Arc::new(Mutex::new(Choice::default())),
        external: true,
    }
}

impl Surface for PlaybackSurface {
    fn state(&self) -> StateView {
        let c = self.choice.lock().unwrap_or_else(|e| e.into_inner());
        let mut choices: Vec<(&str, &str)> = vec![("", "System default")];
        choices.extend(c.outputs.iter().map(|(i, n)| (i.as_str(), n.as_str())));
        let current = c.device.as_deref().unwrap_or("");
        StateView {
            options: vec![OptionView::select(
                "monitor_output",
                "Monitor output",
                current,
                &choices,
            )],
            ..Default::default()
        }
    }

    fn press(&mut self, _now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        if id != "output_devices" || !self.external {
            return Err(PressError::Unknown(id.into()));
        }
        let list = arg
            .and_then(|a| a.get("devices"))
            .and_then(Value::as_array)
            .ok_or_else(|| PressError::Refused("output_devices needs a devices list".into()))?;
        if list.len() > 64 {
            return Err(PressError::Refused("That is too many devices".into()));
        }
        let mut outputs: Vec<(String, String)> = vec![];
        for d in list {
            let id = d.get("id").and_then(Value::as_str).unwrap_or("");
            if id.is_empty() || id.len() > 200 || outputs.iter().any(|(i, _)| i == id) {
                return Err(PressError::Refused(
                    "Each output needs its own id of up to 200 characters".into(),
                ));
            }
            let name = d.get("name").and_then(Value::as_str).unwrap_or(id);
            outputs.push((id.into(), name.chars().take(80).collect()));
        }
        let mut c = self.choice.lock().unwrap_or_else(|e| e.into_inner());
        // a chosen output that is gone falls back to the system default
        if c.device
            .as_ref()
            .is_some_and(|d| !outputs.iter().any(|(i, _)| i == d))
        {
            c.device = None;
        }
        c.outputs = outputs;
        Ok(())
    }

    fn set_option(&mut self, _now: Micros, id: &str, value: &Value) -> Result<(), PressError> {
        if id != "monitor_output" {
            return Err(PressError::Unknown(id.into()));
        }
        let v = value
            .as_str()
            .filter(|v| v.len() <= 200)
            .ok_or_else(|| PressError::Refused("monitor_output takes an output's id".into()))?;
        let mut c = self.choice.lock().unwrap_or_else(|e| e.into_inner());
        if !v.is_empty() && !c.outputs.iter().any(|(i, _)| i == v) {
            return Err(PressError::Refused(
                "There is no output with that id".into(),
            ));
        }
        c.device = (!v.is_empty()).then(|| v.to_string());
        Ok(())
    }
}

#[cfg(windows)]
pub mod wasapi {
    //! WASAPI through cpal. An output's id is its name.
    use super::*;
    use studio_audio_rt::device;

    #[derive(Default)]
    pub struct Wasapi;

    struct Open(device::Player);

    impl Output for Open {
        fn write(&mut self, interleaved: &[f32]) -> bool {
            self.0.write(interleaved)
        }
        fn callbacks(&self) -> u64 {
            self.0.callbacks()
        }
    }

    impl OutputBackend for Wasapi {
        fn list(&mut self) -> Vec<(String, String)> {
            device::list_outputs()
                .into_iter()
                .map(|n| (n.clone(), n))
                .collect()
        }
        fn open(&mut self, device: Option<&str>) -> Result<Box<dyn Output>, String> {
            device::open_output(device)
                .map(|p| Box::new(Open(p)) as Box<dyn Output>)
                .map_err(|e| e.to_string())
        }
    }
}

pub mod pulse {
    //! PulseAudio (and PipeWire through it) by the `pactl` and `pacat` programs.
    use super::*;
    use std::io::Write;
    use std::process::{Child, ChildStdin, Command, Stdio};

    /// `(name, description)` of the sinks in `pactl list sinks`.
    pub fn parse_sinks(listing: &str) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = vec![];
        for line in listing.lines() {
            let t = line.trim();
            if let Some(v) = t.strip_prefix("Name:") {
                out.push((v.trim().into(), v.trim().into()));
            } else if let Some(v) = t.strip_prefix("Description:") {
                if let Some(last) = out.last_mut() {
                    last.1 = v.trim().into();
                }
            }
        }
        out
    }

    pub fn play_args(device: Option<&str>) -> Vec<String> {
        let mut a = vec![
            "--playback".into(),
            "--rate=48000".into(),
            "--channels=2".into(),
            "--format=float32le".into(),
            "--raw".into(),
            "--latency-msec=40".into(),
        ];
        if let Some(d) = device {
            a.push(format!("--device={d}"));
        }
        a
    }

    pub struct Pulse {
        pactl: String,
        pacat: String,
    }

    impl Default for Pulse {
        fn default() -> Self {
            Pulse {
                pactl: "pactl".into(),
                pacat: "pacat".into(),
            }
        }
    }

    impl Pulse {
        pub fn with_programs(pactl: &str, pacat: &str) -> Self {
            Pulse {
                pactl: pactl.into(),
                pacat: pacat.into(),
            }
        }

        /// Whether there is a player to run; without it the monitor switch is not offered.
        pub fn available(&self) -> bool {
            Command::new(&self.pacat)
                .arg("--version")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        }
    }

    struct Playing {
        child: Child,
        stdin: Option<ChildStdin>,
    }

    impl Output for Playing {
        fn write(&mut self, interleaved: &[f32]) -> bool {
            let bytes: Vec<u8> = interleaved.iter().flat_map(|v| v.to_le_bytes()).collect();
            self.stdin
                .as_mut()
                .is_some_and(|s| s.write_all(&bytes).is_ok())
        }
    }

    impl Drop for Playing {
        fn drop(&mut self) {
            drop(self.stdin.take());
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    impl OutputBackend for Pulse {
        fn list(&mut self) -> Vec<(String, String)> {
            let out = Command::new(&self.pactl)
                .args(["list", "sinks"])
                .env("LC_ALL", "C")
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output();
            match out {
                Ok(o) if o.status.success() => parse_sinks(&String::from_utf8_lossy(&o.stdout)),
                _ => vec![],
            }
        }
        fn open(&mut self, device: Option<&str>) -> Result<Box<dyn Output>, String> {
            let mut child = Command::new(&self.pacat)
                .args(play_args(device))
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("pacat could not start: {e}"))?;
            let stdin = child.stdin.take();
            Ok(Box::new(Playing { child, stdin }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Fake {
        opened: Arc<Mutex<Vec<Option<String>>>>,
        heard: Arc<Mutex<Vec<f32>>>,
        closed: Arc<Mutex<usize>>,
        broken: Arc<AtomicBool>,
    }

    struct FakeOut(Fake);

    impl Output for FakeOut {
        fn write(&mut self, d: &[f32]) -> bool {
            self.0.heard.lock().unwrap().extend_from_slice(d);
            !self.0.broken.load(Ordering::SeqCst)
        }
    }

    impl Drop for FakeOut {
        fn drop(&mut self) {
            *self.0.closed.lock().unwrap() += 1;
        }
    }

    impl OutputBackend for Fake {
        fn list(&mut self) -> Vec<(String, String)> {
            vec![("phones".into(), "Headphones".into())]
        }
        fn open(&mut self, device: Option<&str>) -> Result<Box<dyn Output>, String> {
            self.opened.lock().unwrap().push(device.map(String::from));
            Ok(Box::new(FakeOut(self.clone())))
        }
    }

    fn until(what: &str, mut ok: impl FnMut() -> bool) {
        for _ in 0..300 {
            if ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{what}");
    }

    #[test]
    fn silence_opens_nothing_and_sound_plays_on_the_default_output() {
        let fake = Fake::default();
        let p = Playback::start_with_idle(fake.clone(), Duration::from_millis(300)).unwrap();
        let feed = p.feed();
        for _ in 0..5 {
            feed(&[0.0; 160], &[0.0; 160]);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            fake.opened.lock().unwrap().is_empty(),
            "nothing monitored, nothing opened"
        );
        feed(&[0.5; 160], &[0.25; 160]);
        until("sound is played", || {
            fake.heard.lock().unwrap().len() >= 320
        });
        assert_eq!(*fake.opened.lock().unwrap(), vec![None]);
        let h = fake.heard.lock().unwrap().clone();
        assert_eq!(
            &h[..4],
            &[0.5, 0.25, 0.5, 0.25],
            "interleaved left and right"
        );
        // quiet again: after a while the output is closed
        until("closed after silence", || {
            feed(&[0.0; 160], &[0.0; 160]);
            *fake.closed.lock().unwrap() == 1
        });
    }

    #[test]
    fn choosing_an_output_moves_playback_there_and_a_broken_one_is_reopened() {
        let fake = Fake::default();
        let p = Playback::start(fake.clone()).unwrap();
        let feed = p.feed();
        let mut s = p.surface();
        until("outputs listed", || {
            s.state().options[0]
                .choices
                .iter()
                .any(|(i, _)| i == "phones")
        });
        assert_eq!(
            s.state().options[0].choices[0],
            (String::new(), "System default".into())
        );
        assert!(matches!(
            s.set_option(0, "monitor_output", &"nowhere".into()),
            Err(PressError::Refused(_))
        ));
        feed(&[0.5; 16], &[0.5; 16]);
        until("opened", || fake.opened.lock().unwrap().len() == 1);
        s.set_option(0, "monitor_output", &"phones".into()).unwrap();
        until("moved", || {
            feed(&[0.5; 16], &[0.5; 16]);
            fake.opened.lock().unwrap().last() == Some(&Some("phones".to_string()))
        });
        assert_eq!(s.state().options[0].value, "phones");
        let before = fake.opened.lock().unwrap().len();
        fake.broken.store(true, Ordering::SeqCst);
        feed(&[0.5; 16], &[0.5; 16]);
        std::thread::sleep(Duration::from_millis(50));
        fake.broken.store(false, Ordering::SeqCst);
        until("reopened", || {
            feed(&[0.5; 16], &[0.5; 16]);
            fake.opened.lock().unwrap().len() > before
        });
    }

    #[test]
    fn a_slow_output_drops_sound_instead_of_falling_behind() {
        struct Slow;
        struct SlowOut;
        impl Output for SlowOut {
            fn write(&mut self, _: &[f32]) -> bool {
                std::thread::sleep(Duration::from_millis(200));
                true
            }
        }
        impl OutputBackend for Slow {
            fn list(&mut self) -> Vec<(String, String)> {
                vec![]
            }
            fn open(&mut self, _: Option<&str>) -> Result<Box<dyn Output>, String> {
                Ok(Box::new(SlowOut))
            }
        }
        let p = Playback::start(Slow).unwrap();
        let feed = p.feed();
        let t = Instant::now();
        for _ in 0..100 {
            feed(&[0.5; 16], &[0.5; 16]);
        }
        assert!(
            t.elapsed() < Duration::from_millis(100),
            "the mixer is never held up"
        );
    }

    #[test]
    fn an_app_that_plays_the_monitor_itself_reports_its_outputs_and_reads_the_choice() {
        let mut s = external_surface();
        let r =
            |s: &mut PlaybackSurface, v: serde_json::Value| s.press(0, "output_devices", Some(&v));
        assert!(r(&mut s, serde_json::json!({"devices": [{"id": "a", "name": "Speakers"}, {"id": "b", "name": "Headphones"}]})).is_ok());
        let o = &s.state().options[0];
        assert_eq!(o.id, "monitor_output");
        assert_eq!(o.choices.len(), 3, "the default and two outputs");
        assert!(matches!(
            s.set_option(0, "monitor_output", &"nowhere".into()),
            Err(PressError::Refused(_))
        ));
        s.set_option(0, "monitor_output", &"b".into()).unwrap();
        assert_eq!(s.state().options[0].value, "b");
        // unplugged: the choice falls back to the system default
        r(
            &mut s,
            serde_json::json!({"devices": [{"id": "a", "name": "Speakers"}]}),
        )
        .unwrap();
        assert_eq!(s.state().options[0].value, "");
        assert!(matches!(
            r(
                &mut s,
                serde_json::json!({"devices": [{"id": "a"}, {"id": "a"}]})
            ),
            Err(PressError::Refused(_))
        ));
        // a host that plays the monitor itself does not take them
        let p = Playback::start(Fake::default()).unwrap();
        assert!(matches!(
            p.surface().press(
                0,
                "output_devices",
                Some(&serde_json::json!({"devices": []}))
            ),
            Err(PressError::Unknown(_))
        ));
    }

    #[test]
    fn pactl_sinks_and_the_player_arguments() {
        let l = "Sink #1\n\tName: alsa_output.usb.analog-stereo\n\tDescription: USB Headphones\nSink #2\n\tName: snapeye_out\n\tDescription: SnapEye Out\n";
        let s = pulse::parse_sinks(l);
        assert_eq!(
            s[0],
            (
                "alsa_output.usb.analog-stereo".into(),
                "USB Headphones".into()
            )
        );
        assert_eq!(s.len(), 2);
        assert!(!pulse::play_args(None)
            .iter()
            .any(|a| a.starts_with("--device")));
        assert!(pulse::play_args(Some("x")).contains(&"--device=x".to_string()));
        assert!(pulse::play_args(None).contains(&"--latency-msec=40".to_string()));
    }

    /// The real process plumbing with a stand-in for `pacat` that keeps what it is sent.
    #[cfg(unix)]
    #[test]
    fn a_player_program_gets_the_samples() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("playback-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let got = dir.join("got.raw");
        let pacat = dir.join("pacat");
        std::fs::write(&pacat, format!("#!/bin/sh\ncat > '{}'\n", got.display())).unwrap();
        std::fs::set_permissions(&pacat, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut b = pulse::Pulse::with_programs("false", pacat.to_str().unwrap());
        assert!(b.list().is_empty());
        // Another test thread that forks while this script is still open for writing holds a copy
        // of the descriptor until its own exec, and an exec of the script in that moment fails
        // with "text file busy" (os error 26): the open is tried again, as a person would.
        let mut tries = 0;
        let mut o = loop {
            match b.open(None) {
                Ok(o) => break o,
                Err(e) if e.contains("os error 26") && tries < 200 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("the stand-in player did not start: {e}"),
            }
        };
        assert!(o.write(&[0.25, -0.25]));
        // Dropping the output kills the player (it must not linger), so the player is waited for
        // until it has kept the samples: a fixed sleep was not enough on a loaded machine, where the
        // shell had not started `cat` yet.
        let until = Instant::now() + Duration::from_secs(60);
        while std::fs::metadata(&got).map_or(0, |m| m.len()) < 8 {
            assert!(Instant::now() < until, "the player never kept the samples");
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(o);
        let data = std::fs::read(&got).unwrap();
        assert_eq!(
            data,
            [0.25f32.to_le_bytes(), (-0.25f32).to_le_bytes()].concat()
        );
        assert!(!pulse::Pulse::with_programs("false", "/nonexistent/pacat").available());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
