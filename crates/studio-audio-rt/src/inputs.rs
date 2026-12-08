//! Channels and inputs: add, remove and rename mixer channels, bind a channel to a chosen input
//! device and chosen channels of it, show a missing device, edit a channel's plug-in chain, and
//! monitor. The mixer's own controls (mute, solo, gain, pan, bus gain) are delegated to the mixer.
//! Protocol: `design/STUDIO-PROTOCOL.md`, "Inputs and channels".
//!
//! The engine never opens a device here: apps and hosts capture (each platform its own way), and
//! feed each channel its mono 48 kHz sound with `Host::feed_audio`. This surface is the agreed
//! description of what to capture: each channel item says which device and which channels of it,
//! and whether that device is there now. When the list of devices changes the host reports it
//! (`input_devices`); a bound device that goes away reads `missing` and a returning one reads `ok`
//! again with nothing to redo.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::engine::Engine as AudioEngine;
use crate::hosts::{BuiltinHost, CompositeHost};
use serde_json::{json, Value};
use studio_audio::demo::{DemoKind, DemoSource};
use studio_audio::mixer::{BusSend, Channel};
use studio_audio::plugin::{
    ChainSpec, PluginError, PluginHost, PluginInfo, PluginInstance, SlotSpec,
};
use studio_clean::plugin::{CleanPlugin, StereoCleanPlugin};
use studio_clean::surface::{CleanRig, MASTER};
use studio_clean::{Role, Settings};
use studio_core::time::Micros;
use studio_core::ui::{OptionView, PressError, StateView, Surface};

/// The most plug-ins on one channel (the clean-up counts).
pub const MAX_SLOTS: usize = 8;
/// The most channels a host can have.
pub const MAX_CHANNELS: usize = 32;
/// The most a binding can name: one channel of an interface, or two (a stereo source summed).
const MAX_BOUND: usize = 2;
pub use studio_audio::mixer::MONITOR_BUS;

/// An input device the host reported.
#[derive(Clone, Debug, PartialEq)]
pub struct InputDevice {
    pub id: String,
    pub name: String,
    pub channels: u32,
    pub default: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Binding {
    device: String,
    /// 1-based channel numbers of the device.
    channels: Vec<u32>,
}

/// What the monitor plays besides the channels sent to it. Cloning shares it.
#[derive(Clone, Default)]
pub struct Listen {
    program: Arc<std::sync::atomic::AtomicBool>,
}

impl Listen {
    /// Whether the program mix is also heard in the monitor (the option `monitor_program`). The
    /// host adds it to the monitor block unless something is soloed (a solo is heard alone).
    pub fn program(&self) -> bool {
        self.program.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// A bound channel: what a capture has to read and where the sound goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub channel: String,
    pub device: String,
    /// 1-based channel numbers of the device, averaged to the channel's mono input.
    pub channels: Vec<u32>,
}

/// What a capture shares with the surface: it reports the devices the machine has and reads which
/// channels want which of them. Cloning shares it. A host that captures in the same process (the
/// Windows and Linux apps) uses this; apps that capture elsewhere use the `input_devices` press and
/// the state.
#[derive(Clone, Default)]
pub struct Wiring {
    devices: Arc<Mutex<Vec<InputDevice>>>,
    routes: Arc<Mutex<Vec<Route>>>,
}

impl Wiring {
    /// Replace the list of devices the machine has now.
    pub fn report(&self, devices: Vec<InputDevice>) {
        *self.devices.lock().unwrap_or_else(|e| e.into_inner()) = devices;
    }

    pub fn devices(&self) -> Vec<InputDevice> {
        self.devices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The bound channels, whether or not their device is there.
    pub fn routes(&self) -> Vec<Route> {
        self.routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn publish(&self, routes: Vec<Route>) {
        *self.routes.lock().unwrap_or_else(|e| e.into_inner()) = routes;
    }
}

struct Chan {
    binding: Option<Binding>,
    /// Set by `input_state`; cleared when the device list changes.
    forced: Option<bool>,
    slots: Vec<SlotSpec>,
    pair: Option<String>,
    demo: Option<DemoKind>,
}

/// Demo sources by channel id, shared with the host's audio tick.
pub type Demos = Arc<Mutex<BTreeMap<String, DemoSource>>>;

pub struct InputsSurface {
    audio: Arc<Mutex<AudioEngine>>,
    clean: CleanRig,
    builtin: BuiltinHost,
    other: Box<dyn PluginHost + Send>,
    catalog: Vec<PluginInfo>,
    wiring: Wiring,
    listen: Listen,
    chans: BTreeMap<String, Chan>,
    demos: Demos,
}

fn refused(m: impl Into<String>) -> PressError {
    PressError::Refused(m.into())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.trim_matches('-').chars().take(20).collect::<String>();
    if s.is_empty() {
        "in".into()
    } else {
        s
    }
}

fn clean_slot(id: &str) -> SlotSpec {
    SlotSpec {
        plugin: format!("builtin:clean:{id}"),
        bypass: false,
        state: None,
    }
}

impl InputsSurface {
    /// `other` is the plug-in host for everything that is not built in (VST3, Audio Units); its
    /// `scan()` is the catalogue the page offers. The master's clean-up is set up here.
    pub fn new(audio: Arc<Mutex<AudioEngine>>, other: Box<dyn PluginHost + Send>) -> Self {
        let mut s = InputsSurface {
            audio,
            clean: CleanRig::new(),
            builtin: BuiltinHost::default(),
            catalog: vec![],
            other,
            wiring: Wiring::default(),
            listen: Listen::default(),
            chans: BTreeMap::new(),
            demos: Arc::new(Mutex::new(BTreeMap::new())),
        };
        s.catalog = s.other.scan();
        let rig = s.clean.clone();
        s.builtin
            .register_stereo(&format!("builtin:clean:{MASTER}"), move |rate| {
                let start = rig
                    .control(MASTER)
                    .map_or_else(Settings::default, |c| c.settings());
                let (p, ctl) = StereoCleanPlugin::new(rate, Role::Master, start);
                rig.add(MASTER, ctl);
                Box::new(p)
            });
        let spec = ChainSpec {
            slots: vec![clean_slot(MASTER)],
        };
        if let Ok(mut a) = s.audio.lock() {
            let mut host = CompositeHost {
                builtin: &mut s.builtin,
                other: &mut *s.other,
            };
            a.set_bus_chain("master", &spec, &mut host);
        }
        s
    }

    /// The clean-up controls (merge this into the composite as well: it is the same rig).
    pub fn clean_rig(&self) -> CleanRig {
        self.clean.clone()
    }

    /// The demo sources the host's audio tick must feed.
    pub fn demos(&self) -> Demos {
        self.demos.clone()
    }

    /// Take over a channel the host made itself (`mic1`): give it its clean-up and list it here.
    pub fn adopt(&mut self, id: &str) {
        let _ = self.setup_chain(id, vec![clean_slot(id)]);
        self.chans.insert(
            id.into(),
            Chan {
                binding: None,
                forced: None,
                slots: vec![clean_slot(id)],
                pair: None,
                demo: None,
            },
        );
    }

    /// Replace the list of input devices the system has now (the same as the `input_devices` press).
    pub fn set_devices(&mut self, devices: Vec<InputDevice>) {
        self.wiring.report(devices);
        for c in self.chans.values_mut() {
            c.forced = None;
        }
    }

    /// What else the monitor plays (see [`Listen`]).
    pub fn listen(&self) -> Listen {
        self.listen.clone()
    }

    /// The shared view a capture uses (see [`Wiring`]).
    pub fn wiring(&self) -> Wiring {
        self.wiring.clone()
    }

    fn publish(&self) {
        self.wiring.publish(
            self.chans
                .iter()
                .filter_map(|(id, c)| {
                    c.binding.as_ref().map(|b| Route {
                        channel: id.clone(),
                        device: b.device.clone(),
                        channels: b.channels.clone(),
                    })
                })
                .collect(),
        );
    }

    fn register_clean(&mut self, id: &str) {
        let rig = self.clean.clone();
        let who = id.to_string();
        self.builtin
            .register(&format!("builtin:clean:{id}"), "Clean-up", move |rate| {
                // a rebuilt chain keeps what the user set
                let start = rig
                    .control(&who)
                    .map_or_else(Settings::default, |c| c.settings());
                let (p, ctl) = CleanPlugin::new(rate, Role::Feed, start);
                rig.add(&who, ctl);
                Box::new(p)
            });
    }

    /// Build a channel's chain from `slots` (slot 0 is the clean-up). The error is the first
    /// problem a slot reported.
    fn setup_chain(&mut self, id: &str, slots: Vec<SlotSpec>) -> Result<(), String> {
        if !self
            .builtin
            .scan()
            .iter()
            .any(|p| p.id == format!("builtin:clean:{id}"))
        {
            self.register_clean(id);
        }
        let spec = ChainSpec { slots };
        let mut a = self
            .audio
            .lock()
            .map_err(|_| "The engine stopped".to_string())?;
        let before = a.problems().len();
        let mut host = CompositeHost {
            builtin: &mut self.builtin,
            other: &mut *self.other,
        };
        a.set_input_chain(id, &spec, &mut host);
        match a.problems().iter().skip(before).find(|(w, _)| w == id) {
            Some((_, p)) => Err(p.error.to_string()),
            None => Ok(()),
        }
    }

    fn state_of(&self, c: &Chan) -> &'static str {
        if c.demo.is_some() {
            return "demo";
        }
        let Some(b) = &c.binding else {
            return "unassigned";
        };
        if let Some(ok) = c.forced {
            return if ok { "ok" } else { "missing" };
        }
        match self.wiring.devices().iter().find(|d| d.id == b.device) {
            Some(d) if b.channels.iter().all(|n| *n <= d.channels) => "ok",
            _ => "missing",
        }
    }

    fn check_binding(&self, device: &str, channels: &[u32]) -> Result<Binding, PressError> {
        if device.is_empty() || device.len() > 200 {
            return Err(refused("That input has no usable id"));
        }
        if channels.is_empty() || channels.len() > MAX_BOUND || channels.contains(&0) {
            return Err(refused(
                "Name one or two channels of the input, counting from 1",
            ));
        }
        if let Some(d) = self.wiring.devices().iter().find(|d| d.id == device) {
            if let Some(n) = channels.iter().find(|n| **n > d.channels) {
                return Err(refused(format!(
                    "{} has {} channel{}, not {n}",
                    d.name,
                    d.channels,
                    if d.channels == 1 { "" } else { "s" }
                )));
            }
        }
        Ok(Binding {
            device: device.into(),
            channels: channels.to_vec(),
        })
    }

    fn parse_input(&self, v: &Value) -> Result<Binding, PressError> {
        let device = v
            .get("device")
            .and_then(Value::as_str)
            .ok_or_else(|| refused("The input needs a device"))?;
        let channels = parse_channels(v.get("channels"))?;
        self.check_binding(device, &channels)
    }

    fn add_channel(&mut self, arg: Option<&Value>) -> Result<(), PressError> {
        let a = arg.ok_or_else(|| refused("channel_add needs a name"))?;
        let name = a.get("name").and_then(Value::as_str).unwrap_or("").trim();
        if name.is_empty() || name.chars().count() > 40 {
            return Err(refused("Give the channel a name of 1 to 40 characters"));
        }
        let width = a.get("channels").and_then(Value::as_u64).unwrap_or(1);
        if !(1..=2).contains(&width) {
            return Err(refused("A channel is mono (1) or a stereo pair (2)"));
        }
        let demo = match a.get("demo").and_then(Value::as_str) {
            None => None,
            Some(s) => Some(DemoKind::parse(s).ok_or_else(|| refused("demo is voice or music"))?),
        };
        let id = match a.get("id").and_then(Value::as_str) {
            Some(i) if valid_id(i) => i.to_string(),
            Some(_) => {
                return Err(refused(
                    "A channel id is 1 to 32 of a to z, 0 to 9, - and _",
                ))
            }
            None => {
                let base = slug(name);
                let mut n = 1;
                let mut id = base.clone();
                while self.exists(&id) || (width == 2 && self.exists(&format!("{id}-r"))) {
                    n += 1;
                    id = format!("{base}-{n}");
                }
                id
            }
        };
        let ids: Vec<String> = if width == 2 {
            vec![id.clone(), format!("{id}-r")]
        } else {
            vec![id.clone()]
        };
        if ids.iter().any(|i| self.exists(i)) {
            return Err(refused(format!("There is already a channel '{id}'")));
        }
        let total = self
            .audio
            .lock()
            .map_err(|_| refused("The engine stopped"))?
            .mixer_ref()
            .channels()
            .count();
        if total + ids.len() > MAX_CHANNELS {
            return Err(refused("That is the most channels there can be"));
        }
        // bindings: one device with the named channels; a pair takes one channel for each side
        let input = match a.get("input") {
            Some(v) if !v.is_null() => Some(self.parse_input(v)?),
            _ => None,
        };
        let bindings: Vec<Option<Binding>> = match (&input, width) {
            (None, _) => vec![None; ids.len()],
            (Some(b), 1) => vec![Some(b.clone())],
            (Some(b), _) => {
                if b.channels.len() != 2 {
                    return Err(refused("A stereo pair takes two channels of the input"));
                }
                vec![
                    Some(Binding {
                        device: b.device.clone(),
                        channels: vec![b.channels[0]],
                    }),
                    Some(Binding {
                        device: b.device.clone(),
                        channels: vec![b.channels[1]],
                    }),
                ]
            }
        };
        for (n, cid) in ids.iter().enumerate() {
            let label = if width == 2 {
                format!("{name} {}", if n == 0 { "L" } else { "R" })
            } else {
                name.to_string()
            };
            let mut ch = Channel::new(cid, &label, "master");
            if width == 2 {
                ch.pan = if n == 0 { -1.0 } else { 1.0 };
            }
            {
                let mut e = self
                    .audio
                    .lock()
                    .map_err(|_| refused("The engine stopped"))?;
                e.add_channel(ch).map_err(|_| refused("That id is taken"))?;
            }
            if let Err(e) = self.setup_chain(cid, vec![clean_slot(cid)]) {
                return Err(refused(e));
            }
            self.chans.insert(
                cid.clone(),
                Chan {
                    binding: bindings[n].clone(),
                    forced: None,
                    slots: vec![clean_slot(cid)],
                    pair: (width == 2).then(|| ids[1 - n].clone()),
                    demo,
                },
            );
            if let Some(k) = demo {
                if let Ok(mut d) = self.demos.lock() {
                    d.insert(cid.clone(), DemoSource::new(k, 48_000));
                }
            }
        }
        Ok(())
    }

    fn exists(&self, id: &str) -> bool {
        id == MASTER
            || self
                .audio
                .lock()
                .map(|a| a.mixer_ref().channel_levels(id).is_some())
                .unwrap_or(true)
    }

    fn managed(&self, a: Option<&Value>, key: &str) -> Result<String, PressError> {
        let id = a
            .and_then(|a| a.get(key))
            .and_then(Value::as_str)
            .ok_or_else(|| refused(format!("This needs the channel's {key}")))?;
        if self.chans.contains_key(id) {
            Ok(id.to_string())
        } else if self.exists(id) {
            Err(refused(
                "That channel belongs to a guest or a clip; it has no input to set",
            ))
        } else {
            Err(refused(format!("There is no channel '{id}'")))
        }
    }

    fn remove_channel(&mut self, arg: Option<&Value>) -> Result<(), PressError> {
        let id = self.managed(arg, "id")?;
        let mut gone = vec![id.clone()];
        if let Some(p) = self.chans[&id].pair.clone() {
            gone.push(p);
        }
        for g in gone {
            self.chans.remove(&g);
            self.clean.remove(&g);
            if let Ok(mut d) = self.demos.lock() {
                d.remove(&g);
            }
            if let Ok(mut a) = self.audio.lock() {
                a.remove_channel(&g);
            }
        }
        Ok(())
    }

    fn rename_channel(&mut self, arg: Option<&Value>) -> Result<(), PressError> {
        let id = self.managed(arg, "id")?;
        let name = arg
            .and_then(|a| a.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if name.is_empty() || name.chars().count() > 40 {
            return Err(refused("Give the channel a name of 1 to 40 characters"));
        }
        let pair = self.chans[&id].pair.clone();
        let mut a = self
            .audio
            .lock()
            .map_err(|_| refused("The engine stopped"))?;
        match pair {
            None => {
                if let Some(c) = a.mixer().channel_mut(&id) {
                    c.name = name.into();
                }
            }
            Some(other) => {
                let (left, right) = if id.ends_with("-r") {
                    (&other, &id)
                } else {
                    (&id, &other)
                };
                if let Some(c) = a.mixer().channel_mut(left) {
                    c.name = format!("{name} L");
                }
                if let Some(c) = a.mixer().channel_mut(right) {
                    c.name = format!("{name} R");
                }
            }
        }
        Ok(())
    }

    fn bind(&mut self, arg: Option<&Value>) -> Result<(), PressError> {
        let id = self.managed(arg, "id")?;
        let a = arg.expect("managed() checked");
        if a.get("device").is_none_or(Value::is_null) {
            self.chans.get_mut(&id).expect("managed").binding = None;
            self.chans.get_mut(&id).expect("managed").forced = None;
            return Ok(());
        }
        let b = self.parse_input(a)?;
        // choosing a real input takes a sample channel over: its own sound stops
        if self
            .chans
            .get_mut(&id)
            .and_then(|c| c.demo.take())
            .is_some()
        {
            if let Ok(mut d) = self.demos.lock() {
                d.remove(&id);
            }
        }
        let pair = self.chans[&id].pair.clone();
        match pair {
            Some(other) if b.channels.len() == 2 => {
                let (l, r) = if id.ends_with("-r") {
                    (&other, &id)
                } else {
                    (&id, &other)
                };
                for (cid, n) in [(l.clone(), b.channels[0]), (r.clone(), b.channels[1])] {
                    let c = self.chans.get_mut(&cid).expect("a pair is kept together");
                    c.binding = Some(Binding {
                        device: b.device.clone(),
                        channels: vec![n],
                    });
                    c.forced = None;
                }
            }
            Some(_) if b.channels.len() == 1 => {
                let c = self.chans.get_mut(&id).expect("managed");
                c.binding = Some(b);
                c.forced = None;
            }
            Some(_) => {
                return Err(refused(
                    "A stereo pair takes two channels, one for each side; or set one side with one",
                ))
            }
            None => {
                let c = self.chans.get_mut(&id).expect("managed");
                c.binding = Some(b);
                c.forced = None;
            }
        }
        Ok(())
    }

    fn report_devices(&mut self, arg: Option<&Value>) -> Result<(), PressError> {
        let list = arg
            .and_then(|a| a.get("devices"))
            .and_then(Value::as_array)
            .ok_or_else(|| refused("input_devices needs a devices list"))?;
        if list.len() > 64 {
            return Err(refused("That is too many devices"));
        }
        let mut out: Vec<InputDevice> = vec![];
        for d in list {
            let id = d.get("id").and_then(Value::as_str).unwrap_or("");
            let name = d.get("name").and_then(Value::as_str).unwrap_or(id);
            let channels = d.get("channels").and_then(Value::as_u64).unwrap_or(0);
            if id.is_empty() || id.len() > 200 || channels == 0 || channels > 256 {
                return Err(refused("Each device needs an id and 1 to 256 channels"));
            }
            if out.iter().any(|o| o.id == id) {
                return Err(refused(format!("The device '{id}' is listed twice")));
            }
            out.push(InputDevice {
                id: id.into(),
                name: name.chars().take(80).collect(),
                channels: channels as u32,
                default: d.get("default").and_then(Value::as_bool).unwrap_or(false),
            });
        }
        self.set_devices(out);
        Ok(())
    }

    fn force_state(&mut self, arg: Option<&Value>) -> Result<(), PressError> {
        let id = self.managed(arg, "id")?;
        let ok = match arg.and_then(|a| a.get("state")).and_then(Value::as_str) {
            Some("ok") => true,
            Some("missing") => false,
            _ => return Err(refused("state is ok or missing")),
        };
        let c = self.chans.get_mut(&id).expect("managed");
        if c.binding.is_none() {
            return Err(refused("That channel has no input to be missing"));
        }
        c.forced = Some(ok);
        Ok(())
    }

    fn plugin_edit(&mut self, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        let ch = self.managed(arg, "channel")?;
        let a = arg.expect("managed");
        let mut slots = self.chans[&ch].slots.clone();
        match id {
            "plugin_add" => {
                let plugin = a
                    .get("plugin")
                    .and_then(Value::as_str)
                    .ok_or_else(|| refused("plugin_add needs a plugin id"))?;
                if !self.catalog.iter().any(|p| p.id == plugin) {
                    return Err(refused(
                        "There is no plug-in with that id; see the catalogue",
                    ));
                }
                if slots.len() >= MAX_SLOTS {
                    return Err(refused("That is the most plug-ins on one channel"));
                }
                slots.push(SlotSpec {
                    plugin: plugin.into(),
                    bypass: false,
                    state: None,
                });
            }
            "plugin_remove" | "plugin_bypass" => {
                let slot = a
                    .get("slot")
                    .and_then(Value::as_u64)
                    .map(|s| s as usize)
                    .ok_or_else(|| refused("This needs a slot"))?;
                if slot >= slots.len() {
                    return Err(refused("There is no plug-in in that slot"));
                }
                if slot == 0 {
                    return Err(refused(if id == "plugin_remove" {
                        "The clean-up stays; switch it off with cleanup_bypass"
                    } else {
                        "Switch the clean-up off with cleanup_bypass"
                    }));
                }
                if id == "plugin_remove" {
                    slots.remove(slot);
                } else {
                    let on = a
                        .get("on")
                        .and_then(Value::as_bool)
                        .unwrap_or(!slots[slot].bypass);
                    slots[slot].bypass = on;
                    self.chans.get_mut(&ch).expect("managed").slots[slot].bypass = on;
                    if let Ok(mut e) = self.audio.lock() {
                        e.set_input_bypass(&ch, slot, on);
                    }
                    return Ok(());
                }
            }
            _ => unreachable!(),
        }
        match self.setup_chain(&ch, slots.clone()) {
            Ok(()) => {
                self.chans.get_mut(&ch).expect("managed").slots = slots;
                Ok(())
            }
            Err(e) => {
                // put the old chain back
                let old = self.chans[&ch].slots.clone();
                let _ = self.setup_chain(&ch, old);
                Err(refused(format!("That plug-in could not be used: {e}")))
            }
        }
    }

    fn set_monitor(&mut self, ch: &str, on: bool) -> Result<(), PressError> {
        let mut a = self
            .audio
            .lock()
            .map_err(|_| refused("The engine stopped"))?;
        if !a.mixer_ref().buses().any(|b| b.id == MONITOR_BUS) {
            return Err(refused("This host has no monitor output"));
        }
        let c = a
            .mixer()
            .channel_mut(ch)
            .ok_or_else(|| PressError::Unknown(format!("monitor:{ch}")))?;
        c.sends.retain(|s| s.bus != MONITOR_BUS);
        if on {
            c.sends.push(BusSend {
                bus: MONITOR_BUS.into(),
                gain_db: 0.0,
            });
        }
        Ok(())
    }

    fn press_inner(
        &mut self,
        now: Micros,
        id: &str,
        arg: Option<&Value>,
    ) -> Result<(), PressError> {
        match id {
            "channel_add" => self.add_channel(arg),
            "channel_remove" => self.remove_channel(arg),
            "channel_rename" => self.rename_channel(arg),
            "channel_input" => self.bind(arg),
            "input_devices" => self.report_devices(arg),
            "input_state" => self.force_state(arg),
            "plugin_add" | "plugin_remove" | "plugin_bypass" => self.plugin_edit(id, arg),
            _ => {
                let mut a = self
                    .audio
                    .lock()
                    .map_err(|_| refused("The engine stopped"))?;
                if id.starts_with("solo:") && !a.mixer_ref().has_monitor() {
                    return Err(refused(
                        "Solo is heard in the monitor output, and this host has none",
                    ));
                }
                a.mixer().press(now, id, arg)
            }
        }
    }
}

fn parse_channels(v: Option<&Value>) -> Result<Vec<u32>, PressError> {
    let list = v
        .and_then(Value::as_array)
        .ok_or_else(|| refused("Name the channels of the input, for example [3]"))?;
    list.iter()
        .map(|n| {
            n.as_u64()
                .filter(|n| (1..=256).contains(n))
                .map(|n| n as u32)
                .ok_or_else(|| refused("Channel numbers count from 1"))
        })
        .collect()
}

impl Surface for InputsSurface {
    fn state(&self) -> StateView {
        let Ok(a) = self.audio.lock() else {
            return StateView {
                status: "The engine stopped".into(),
                ..Default::default()
            };
        };
        let mut v = a.mixer_ref().state();
        let devices = self.wiring.devices();
        let monitored: Vec<String> = a
            .mixer_ref()
            .channels()
            .filter(|c| c.sends.iter().any(|s| s.bus == MONITOR_BUS))
            .map(|c| c.id.clone())
            .collect();
        let has_monitor = a.mixer_ref().buses().any(|b| b.id == MONITOR_BUS);
        // (no monitor bus: no `monitor` field and no option, so the apps show no switch)
        for item in &mut v.items {
            if item["kind"] != "channel" {
                continue;
            }
            let id = item["id"].as_str().unwrap_or("").to_string();
            if has_monitor {
                item["monitor"] = json!(monitored.contains(&id));
            }
            match self.chans.get(&id) {
                Some(c) => {
                    item["device_state"] = json!(self.state_of(c));
                    item["input"] = c.binding.as_ref().map_or(
                        Value::Null,
                        |b| json!({"device": b.device, "channels": b.channels}),
                    );
                    // the device's name for the row, and where this channel's sound comes from
                    item["input_name"] = c.binding.as_ref().map_or(Value::Null, |b| {
                        json!(devices
                            .iter()
                            .find(|d| d.id == b.device)
                            .map_or(b.device.as_str(), |d| d.name.as_str()))
                    });
                    item["source"] = json!(if c.demo.is_some() {
                        "sample"
                    } else if c.binding.is_some() {
                        "input"
                    } else {
                        "unassigned"
                    });
                    item["pair"] = json!(c.pair);
                    item["demo"] = json!(c.demo.map(DemoKind::id));
                    item["slots"] = json!(c
                        .slots
                        .iter()
                        .enumerate()
                        .map(|(i, s)| {
                            let name = if i == 0 {
                                "Clean-up".to_string()
                            } else {
                                self.catalog
                                    .iter()
                                    .find(|p| p.id == s.plugin)
                                    .map_or(s.plugin.clone(), |p| p.name.clone())
                            };
                            json!({"slot": i, "plugin": s.plugin, "name": name, "bypass": s.bypass, "builtin": i == 0})
                        })
                        .collect::<Vec<_>>());
                    item["removable"] = json!(true);
                }
                None => {
                    // a guest's or a clip's channel: the host feeds it, nothing to assign
                    item["device_state"] = json!("none");
                    item["input"] = Value::Null;
                    item["input_name"] = Value::Null;
                    item["source"] = json!("fed");
                    item["slots"] = json!([]);
                    item["removable"] = json!(false);
                }
            }
        }
        if has_monitor {
            v.options.push(OptionView::toggle(
                "monitor_program",
                "Hear the program in the monitor",
                self.listen.program(),
            ));
            for i in &v.items.clone() {
                if i["kind"] == "channel" {
                    let id = i["id"].as_str().unwrap_or("");
                    let name = i["name"].as_str().unwrap_or(id);
                    v.options.push(OptionView::toggle(
                        &format!("monitor:{id}"),
                        &format!("Monitor {name}"),
                        monitored.iter().any(|m| m == id),
                    ));
                }
            }
        }
        if !has_monitor {
            // a solo is heard in the monitor: with none, there is nothing for it to do
            for c in &mut v.controls {
                if c.id.starts_with("solo:") {
                    c.disabled = true;
                }
            }
        }
        for d in &devices {
            v.items
                .push(json!({"kind": "input_device", "id": d.id, "name": d.name,
                "channels": d.channels, "default": d.default, "present": true}));
        }
        // a bound device that is not in the list still shows, so the page can name what is missing
        let mut seen: Vec<&str> = devices.iter().map(|d| d.id.as_str()).collect();
        for c in self.chans.values() {
            if let Some(b) = &c.binding {
                if !seen.contains(&b.device.as_str()) {
                    seen.push(&b.device);
                    v.items.push(json!({"kind": "input_device", "id": b.device, "name": b.device,
                        "channels": b.channels.iter().max().copied().unwrap_or(0), "default": false, "present": false}));
                }
            }
        }
        v.items
            .push(json!({"kind": "plugin_catalog", "id": "plugins",
            "plugins": self.catalog.iter().map(|p| json!({
                "id": p.id, "name": p.name, "vendor": p.vendor,
                "format": format!("{:?}", p.format).to_lowercase(),
            })).collect::<Vec<_>>()}));
        v.title = "Mixer".into();
        v
    }

    fn press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        let done = self.press_inner(now, id, arg);
        self.publish();
        done
    }

    fn set_option(&mut self, now: Micros, id: &str, value: &Value) -> Result<(), PressError> {
        if id == "monitor_program" {
            let on = value
                .as_bool()
                .or_else(|| value.as_f64().map(|v| v >= 0.5))
                .ok_or_else(|| refused(format!("bad value for '{id}'")))?;
            let has = self
                .audio
                .lock()
                .map_err(|_| refused("The engine stopped"))?
                .mixer_ref()
                .has_monitor();
            if !has {
                return Err(refused("This host has no monitor output"));
            }
            self.listen
                .program
                .store(on, std::sync::atomic::Ordering::SeqCst);
            return Ok(());
        }
        if let Some(ch) = id.strip_prefix("monitor:") {
            // a toggle arrives as a boolean, or as 0 and 1 from the Apple apps
            let on = value
                .as_bool()
                .or_else(|| value.as_f64().map(|v| v >= 0.5))
                .ok_or_else(|| refused(format!("bad value for '{id}'")))?;
            return self.set_monitor(ch, on);
        }
        let mut a = self
            .audio
            .lock()
            .map_err(|_| refused("The engine stopped"))?;
        a.mixer().set_option(now, id, value)
    }
}

/// A host with no other plug-in format: the catalogue is empty.
pub struct NoPlugins;

impl PluginHost for NoPlugins {
    fn scan(&mut self) -> Vec<PluginInfo> {
        vec![]
    }
    fn load(&mut self, plugin: &str, _rate: u32) -> Result<Box<dyn PluginInstance>, PluginError> {
        Err(PluginError::Missing(plugin.into()))
    }
    fn sandboxed(&self) -> bool {
        false
    }
}
