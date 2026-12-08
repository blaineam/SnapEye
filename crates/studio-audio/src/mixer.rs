//! The mixer graph: channels (microphones, sources) with gain, mute, solo and pan, sending to
//! buses (program, monitor, a stream mix) that have their own gain, mute and optional soft clip.
//! Level meters sit before the channel fader and after the bus. Latency compensation delays the
//! quicker channels so channels with slow plugins stay in step.
//!
//! All maths is on 32-bit float blocks and allocation-free apart from the output buffers.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use studio_core::scene::Id;
use studio_core::time::Micros;
use studio_core::ui::{Control, OptionView, PressError, StateView, Surface};

use crate::db::{db_to_gain, pan_gains, soft_clip};
use crate::delay::{compensation, DelayLine};
use crate::meter::{Levels, Meter};

/// The bus that headphones and a separate monitor output play. Solo listens here (pre-fader,
/// centred) and never changes the other buses: soloing a microphone does not touch the broadcast.
pub const MONITOR_BUS: &str = "monitor";

#[derive(Clone, Debug, PartialEq)]
pub struct BusSend {
    pub bus: Id,
    pub gain_db: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub id: Id,
    pub name: String,
    pub gain_db: f32,
    pub mute: bool,
    pub solo: bool,
    /// -1 (left) to 1 (right).
    pub pan: f32,
    pub sends: Vec<BusSend>,
}

impl Channel {
    pub fn new(id: &str, name: &str, bus: &str) -> Self {
        Channel {
            id: id.into(),
            name: name.into(),
            gain_db: 0.0,
            mute: false,
            solo: false,
            pan: 0.0,
            sends: vec![BusSend {
                bus: bus.into(),
                gain_db: 0.0,
            }],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bus {
    pub id: Id,
    pub name: String,
    pub gain_db: f32,
    pub mute: bool,
    /// Soft clip above this level (0.8 is a good start); `None` leaves the sum alone.
    pub soft_clip_knee: Option<f32>,
}

impl Bus {
    pub fn new(id: &str, name: &str) -> Self {
        Bus {
            id: id.into(),
            name: name.into(),
            gain_db: 0.0,
            mute: false,
            soft_clip_knee: Some(0.8),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stereo {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

struct ChannelState {
    cfg: Channel,
    applied: f32,
    /// The gain of this channel's listen (solo) feed to the monitor bus, ramped.
    listen_applied: f32,
    latency: u32,
    delay: DelayLine,
    meter: Meter,
}

struct BusState {
    cfg: Bus,
    applied: f32,
    meter_l: Meter,
    meter_r: Meter,
}

pub struct Mixer {
    rate: u32,
    channels: Vec<ChannelState>,
    buses: Vec<BusState>,
    total_latency: u32,
}

impl Mixer {
    pub fn new(sample_rate: u32, channels: Vec<Channel>, buses: Vec<Bus>) -> Self {
        let max_delay = sample_rate as usize; // up to one second of compensation
        Mixer {
            rate: sample_rate,
            channels: channels
                .into_iter()
                .map(|c| ChannelState {
                    applied: 0.0,
                    listen_applied: 0.0,
                    latency: 0,
                    delay: DelayLine::new(max_delay),
                    meter: Meter::default(),
                    cfg: c,
                })
                .collect(),
            buses: buses
                .into_iter()
                .map(|b| BusState {
                    applied: 0.0,
                    meter_l: Meter::default(),
                    meter_r: Meter::default(),
                    cfg: b,
                })
                .collect(),
            total_latency: 0,
        }
    }

    /// Whether any channel is being listened to (solo).
    pub fn any_solo(&self) -> bool {
        self.channels.iter().any(|c| c.cfg.solo)
    }

    /// Whether there is a monitor bus: solo has somewhere to be heard.
    pub fn has_monitor(&self) -> bool {
        self.buses.iter().any(|b| b.cfg.id == MONITOR_BUS)
    }

    pub fn channel_mut(&mut self, id: &str) -> Option<&mut Channel> {
        self.channels
            .iter_mut()
            .find(|c| c.cfg.id == id)
            .map(|c| &mut c.cfg)
    }
    pub fn bus_mut(&mut self, id: &str) -> Option<&mut Bus> {
        self.buses
            .iter_mut()
            .find(|b| b.cfg.id == id)
            .map(|b| &mut b.cfg)
    }
    pub fn channels(&self) -> impl Iterator<Item = &Channel> {
        self.channels.iter().map(|c| &c.cfg)
    }
    pub fn buses(&self) -> impl Iterator<Item = &Bus> {
        self.buses.iter().map(|b| &b.cfg)
    }

    /// Add an input while the mixer runs (a phone that has just paired). Refused, with the channel
    /// handed back, if the id is already taken.
    pub fn add_channel(&mut self, channel: Channel) -> Result<(), Channel> {
        if self.channels.iter().any(|c| c.cfg.id == channel.id) {
            return Err(channel);
        }
        self.channels.push(ChannelState {
            applied: 0.0,
            listen_applied: 0.0,
            latency: 0,
            delay: DelayLine::new(self.rate as usize),
            meter: Meter::default(),
            cfg: channel,
        });
        self.recompute_compensation();
        Ok(())
    }

    /// Remove an input (a phone that closed). Returns whether it was there.
    pub fn remove_channel(&mut self, id: &str) -> bool {
        let before = self.channels.len();
        self.channels.retain(|c| c.cfg.id != id);
        let removed = self.channels.len() != before;
        if removed {
            self.recompute_compensation();
        }
        removed
    }

    fn recompute_compensation(&mut self) {
        let lat: Vec<(Id, u32)> = self
            .channels
            .iter()
            .map(|c| (c.cfg.id.clone(), c.latency))
            .collect();
        let (comp, total) = compensation(&lat);
        for c in &mut self.channels {
            c.delay.set_delay(comp[&c.cfg.id] as usize);
        }
        self.total_latency = total;
    }

    /// Tell the mixer how much delay a channel's plugins add. Every other channel is delayed to
    /// match. Returns the mixer's total latency.
    pub fn set_latency(&mut self, channel: &str, samples: u32) -> u32 {
        if let Some(c) = self.channels.iter_mut().find(|c| c.cfg.id == channel) {
            c.latency = samples;
        }
        self.recompute_compensation();
        self.total_latency
    }

    /// Latency of the whole mix, for delaying the video to match.
    pub fn latency_samples(&self) -> u32 {
        self.total_latency
    }

    pub fn channel_levels(&self, id: &str) -> Option<Levels> {
        self.channels
            .iter()
            .find(|c| c.cfg.id == id)
            .map(|c| c.meter.levels())
    }

    pub fn bus_levels(&self, id: &str) -> Option<Levels> {
        self.buses.iter().find(|b| b.cfg.id == id).map(|b| {
            let (l, r) = (b.meter_l.levels(), b.meter_r.levels());
            Levels {
                peak_db: l.peak_db.max(r.peak_db),
                rms_db: l.rms_db.max(r.rms_db),
                hold_db: l.hold_db.max(r.hold_db),
            }
        })
    }

    /// Mix one block. `inputs` are `(channel id, mono samples)`; a channel with no input, or a
    /// short one, is treated as silent for the missing part.
    pub fn process(&mut self, inputs: &[(&str, &[f32])], frames: usize) -> BTreeMap<Id, Stereo> {
        let dt = frames as f32 / self.rate as f32;
        let any_solo = self.any_solo();
        let monitor_ix = self.buses.iter().position(|b| b.cfg.id == MONITOR_BUS);
        let mut sums: Vec<Stereo> = self
            .buses
            .iter()
            .map(|_| Stereo {
                l: vec![0.0; frames],
                r: vec![0.0; frames],
            })
            .collect();
        let mut work = vec![0.0f32; frames];
        for c in &mut self.channels {
            work.fill(0.0);
            if let Some((_, x)) = inputs.iter().find(|(id, _)| *id == c.cfg.id) {
                let n = x.len().min(frames);
                work[..n].copy_from_slice(&x[..n]);
            }
            c.meter.update(&work, dt);
            c.delay.process(&mut work);
            // solo is a listen: it does not silence anything on the program
            let audible = !c.cfg.mute;
            let target = if audible {
                db_to_gain(c.cfg.gain_db)
            } else {
                0.0
            };
            let (pl, pr) = pan_gains(c.cfg.pan);
            for send in &c.cfg.sends {
                let Some(bi) = self.buses.iter().position(|b| b.cfg.id == send.bus) else {
                    continue;
                };
                // while something is soloed the monitor bus carries only the solo (below)
                if any_solo && send.bus == MONITOR_BUS {
                    continue;
                }
                let sg = db_to_gain(send.gain_db);
                let out = &mut sums[bi];
                for (i, s) in work.iter().enumerate() {
                    let g = ramp(c.applied, target, i, frames) * sg;
                    out.l[i] += s * g * pl;
                    out.r[i] += s * g * pr;
                }
            }
            c.applied = target;
            // the listen feed: the soloed channels, before their faders and mute, centred
            if let Some(mi) = monitor_ix {
                let want = if any_solo && c.cfg.solo { 1.0 } else { 0.0 };
                if want != 0.0 || c.listen_applied != 0.0 {
                    let (cl, cr) = pan_gains(0.0);
                    let out = &mut sums[mi];
                    for (i, s) in work.iter().enumerate() {
                        let g = ramp(c.listen_applied, want, i, frames);
                        out.l[i] += s * g * cl;
                        out.r[i] += s * g * cr;
                    }
                }
                c.listen_applied = want;
            }
        }
        let mut result = BTreeMap::new();
        for (b, mut out) in self.buses.iter_mut().zip(sums) {
            let target = if b.cfg.mute {
                0.0
            } else {
                db_to_gain(b.cfg.gain_db)
            };
            for i in 0..frames {
                let g = ramp(b.applied, target, i, frames);
                out.l[i] *= g;
                out.r[i] *= g;
                if let Some(k) = b.cfg.soft_clip_knee {
                    out.l[i] = soft_clip(out.l[i], k);
                    out.r[i] = soft_clip(out.r[i], k);
                }
            }
            b.applied = target;
            b.meter_l.update(&out.l, dt);
            b.meter_r.update(&out.r, dt);
            result.insert(b.cfg.id.clone(), out);
        }
        result
    }
}

/// Linear ramp across a block so a fader move or mute does not click.
fn ramp(from: f32, to: f32, i: usize, n: usize) -> f32 {
    if from == to || n == 0 {
        to
    } else {
        from + (to - from) * (i + 1) as f32 / n as f32
    }
}

impl Surface for Mixer {
    fn state(&self) -> StateView {
        let mut controls = vec![];
        let mut options = vec![];
        let mut items = vec![];
        for c in self.channels() {
            controls.push(
                Control::new(format!("mute:{}", c.id), format!("Mute {}", c.name)).active(c.mute),
            );
            controls.push(
                Control::new(format!("solo:{}", c.id), format!("Solo {}", c.name)).active(c.solo),
            );
            options.push(OptionView::range(
                &format!("gain:{}", c.id),
                &format!("{} level (dB)", c.name),
                c.gain_db as f64,
                -60.0,
                12.0,
            ));
            options.push(OptionView::range(
                &format!("pan:{}", c.id),
                &format!("{} pan", c.name),
                (c.pan * 100.0) as f64,
                -100.0,
                100.0,
            ));
            let l = self.channel_levels(&c.id).unwrap_or(Levels {
                peak_db: -100.0,
                rms_db: -100.0,
                hold_db: -100.0,
            });
            items.push(json!({"kind": "channel", "id": c.id, "name": c.name, "peak_db": l.peak_db, "hold_db": l.hold_db, "mute": c.mute}));
        }
        for b in self.buses() {
            controls.push(
                Control::new(format!("mutebus:{}", b.id), format!("Mute {}", b.name))
                    .active(b.mute),
            );
            options.push(OptionView::range(
                &format!("busgain:{}", b.id),
                &format!("{} level (dB)", b.name),
                b.gain_db as f64,
                -60.0,
                12.0,
            ));
            let l = self.bus_levels(&b.id).unwrap_or(Levels {
                peak_db: -100.0,
                rms_db: -100.0,
                hold_db: -100.0,
            });
            items.push(json!({"kind": "bus", "id": b.id, "name": b.name, "peak_db": l.peak_db, "hold_db": l.hold_db, "mute": b.mute}));
        }
        StateView {
            title: "Mixer".into(),
            status: format!("Latency {} samples", self.total_latency),
            live: false,
            controls,
            options,
            items,
            preview: None::<Value>,
        }
    }

    fn press(&mut self, _now: Micros, id: &str, _arg: Option<&Value>) -> Result<(), PressError> {
        let unknown = || PressError::Unknown(id.into());
        let (verb, target) = id.split_once(':').ok_or_else(unknown)?;
        match verb {
            "mute" => self.channel_mut(target).map(|c| c.mute = !c.mute),
            "solo" => self.channel_mut(target).map(|c| c.solo = !c.solo),
            "mutebus" => self.bus_mut(target).map(|b| b.mute = !b.mute),
            _ => None,
        }
        .ok_or_else(unknown)
    }

    fn set_option(&mut self, _now: Micros, id: &str, value: &Value) -> Result<(), PressError> {
        let unknown = || PressError::Unknown(id.into());
        let (verb, target) = id.split_once(':').ok_or_else(unknown)?;
        let exists = match verb {
            "gain" | "pan" => self.channels.iter().any(|c| c.cfg.id == target),
            "busgain" => self.buses.iter().any(|b| b.cfg.id == target),
            _ => false,
        };
        if !exists {
            return Err(unknown());
        }
        let v = value
            .as_f64()
            .filter(|v| v.is_finite())
            .ok_or_else(|| PressError::Refused(format!("bad value for '{id}'")))?
            as f32;
        let range = |lo: f32, hi: f32| {
            if (lo..=hi).contains(&v) {
                Ok(v)
            } else {
                Err(PressError::Refused(format!("'{id}' must be {lo} to {hi}")))
            }
        };
        match verb {
            "gain" => {
                let v = range(-60.0, 12.0)?;
                self.channel_mut(target).map(|c| c.gain_db = v)
            }
            "pan" => {
                let v = range(-100.0, 100.0)?;
                self.channel_mut(target).map(|c| c.pan = v / 100.0)
            }
            "busgain" => {
                let v = range(-60.0, 12.0)?;
                self.bus_mut(target).map(|b| b.gain_db = v)
            }
            _ => None,
        }
        .ok_or_else(unknown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::ui::dispatch;

    fn mixer() -> Mixer {
        let mut a = Channel::new("a", "Host", "program");
        let mut b = Channel::new("b", "Guest", "program");
        a.pan = -1.0;
        b.pan = 1.0;
        Mixer::new(
            48_000,
            vec![a, b],
            vec![
                Bus::new("program", "Program"),
                Bus::new("monitor", "Monitor"),
            ],
        )
    }

    fn run(m: &mut Mixer, a: f32, b: f32, frames: usize) -> BTreeMap<Id, Stereo> {
        let (x, y) = (vec![a; frames], vec![b; frames]);
        m.process(&[("a", &x), ("b", &y)], frames)
    }

    /// Run a few blocks so gain ramps settle, return the last.
    fn settled(m: &mut Mixer, a: f32, b: f32) -> BTreeMap<Id, Stereo> {
        for _ in 0..3 {
            run(m, a, b, 64);
        }
        run(m, a, b, 64)
    }

    #[test]
    fn channels_can_come_and_go_while_the_mixer_runs() {
        let mut m = Mixer::new(
            8000,
            vec![Channel::new("a", "A", "pgm")],
            vec![Bus::new("pgm", "Program")],
        );
        assert!(m.add_channel(Channel::new("phone", "Phone", "pgm")).is_ok());
        let again = m.add_channel(Channel::new("phone", "Other", "pgm"));
        assert_eq!(again.unwrap_err().name, "Other", "a taken id is refused");
        assert_eq!(m.channels().count(), 2);
        // the new input is mixed, and takes part in latency compensation
        m.set_latency("a", 50);
        let a = vec![0.0f32; 64];
        let p = vec![0.5f32; 64];
        let out = m.process(&[("a", &a[..]), ("phone", &p[..])], 64);
        assert!(out.contains_key("pgm"));
        assert!(m.remove_channel("phone"));
        assert!(!m.remove_channel("phone"), "gone already");
        assert_eq!(m.channels().count(), 1);
        // sound for a channel that no longer exists is ignored, not an error
        let out = m.process(&[("a", &a[..]), ("phone", &p[..])], 64);
        assert!(out["pgm"].l.iter().all(|v| v.abs() < 1e-6));
    }

    #[test]
    fn channels_land_on_their_side() {
        let mut m = mixer();
        let out = settled(&mut m, 0.5, 0.25);
        let p = &out["program"];
        assert!(
            (p.l[10] - 0.5).abs() < 1e-5 && (p.r[10] - 0.25).abs() < 1e-5,
            "{:?}",
            (p.l[10], p.r[10])
        );
        assert!(
            out["monitor"].l.iter().all(|&s| s == 0.0),
            "no sends to the monitor"
        );
    }

    #[test]
    fn gain_and_bus_gain_apply_in_decibels() {
        let mut m = mixer();
        m.channel_mut("a").unwrap().gain_db = -6.0206;
        m.bus_mut("program").unwrap().gain_db = -6.0206;
        let out = settled(&mut m, 1.0, 0.0);
        assert!((out["program"].l[3] - 0.25).abs() < 1e-3);
    }

    #[test]
    fn centre_pan_is_minus_three_db_each_side() {
        let mut m = Mixer::new(
            48_000,
            vec![Channel::new("a", "A", "program")],
            vec![Bus::new("program", "P")],
        );
        for _ in 0..4 {
            m.process(&[("a", &[0.5; 64])], 64);
        }
        let o = m.process(&[("a", &[0.5; 64])], 64);
        assert!((o["program"].l[0] - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);
        assert_eq!(o["program"].l, o["program"].r);
    }

    #[test]
    fn mute_ramps_down_without_a_click_then_is_silent() {
        let mut m = mixer();
        settled(&mut m, 0.5, 0.0);
        m.channel_mut("a").unwrap().mute = true;
        let o = run(&mut m, 0.5, 0.0, 64);
        let l = &o["program"].l;
        assert!(
            l[0] > l[32] && l[32] > l[63] && l[63].abs() < 1e-6,
            "falls smoothly: {} {} {}",
            l[0],
            l[32],
            l[63]
        );
        assert!(
            l.windows(2).all(|w| (w[0] - w[1]).abs() < 0.02),
            "no step bigger than the ramp"
        );
        assert!(run(&mut m, 0.5, 0.0, 64)["program"]
            .l
            .iter()
            .all(|&s| s == 0.0));
    }

    #[test]
    fn solo_is_a_listen_on_the_monitor_bus_and_never_changes_the_program() {
        let mut m = mixer();
        let before = settled(&mut m, 0.5, 0.25);
        let (pl, pr) = (before["program"].l[0], before["program"].r[0]);
        assert!(
            before["monitor"].l.iter().all(|&s| s == 0.0),
            "nothing is monitored to begin with"
        );
        // solo a muted channel with its fader far down: it is still heard in the monitor, before the fader
        m.channel_mut("a").unwrap().solo = true;
        m.channel_mut("a").unwrap().mute = true;
        m.channel_mut("a").unwrap().gain_db = -60.0;
        let o = settled(&mut m, 0.5, 0.25);
        // the program lost only the muted channel; the solo silenced nothing
        let b_only = o["program"].l[0] + o["program"].r[0];
        assert!(
            b_only > 0.05 && b_only < pl + pr - 0.05,
            "b still on the program: {b_only}"
        );
        let (ml, mr) = (o["monitor"].l[0], o["monitor"].r[0]);
        assert!((ml - mr).abs() < 1e-6, "centred");
        assert!(
            (ml * 2.0f32.sqrt() - 0.5).abs() < 0.05,
            "a, before its fader and mute, and only a: {ml}"
        );
        m.channel_mut("a").unwrap().solo = false;
        m.channel_mut("a").unwrap().mute = false;
        m.channel_mut("a").unwrap().gain_db = 0.0;
        let back = settled(&mut m, 0.5, 0.25);
        assert!(
            (back["program"].l[0] - pl).abs() < 1e-6 && (back["program"].r[0] - pr).abs() < 1e-6
        );
        assert!(
            back["monitor"].l.iter().all(|&s| s.abs() < 1e-6),
            "and the monitor is quiet again"
        );
    }

    #[test]
    fn solo_with_no_monitor_bus_does_nothing_to_the_program() {
        let mut m = Mixer::new(
            48_000,
            vec![
                Channel::new("a", "A", "program"),
                Channel::new("b", "B", "program"),
            ],
            vec![Bus::new("program", "Program")],
        );
        assert!(!m.has_monitor());
        let before = settled(&mut m, 0.5, 0.25);
        m.channel_mut("a").unwrap().solo = true;
        let after = settled(&mut m, 0.5, 0.25);
        assert_eq!(before["program"].l[0], after["program"].l[0]);
    }

    #[test]
    fn sends_route_to_other_buses_at_their_own_level() {
        let mut m = mixer();
        m.channel_mut("a").unwrap().sends.push(BusSend {
            bus: "monitor".into(),
            gain_db: -6.0206,
        });
        m.channel_mut("a").unwrap().sends.push(BusSend {
            bus: "nowhere".into(),
            gain_db: 0.0,
        }); // ignored
        let o = settled(&mut m, 0.8, 0.0);
        assert!((o["monitor"].l[0] - 0.4).abs() < 1e-3);
        assert!((o["program"].l[0] - 0.8).abs() < 1e-5);
    }

    #[test]
    fn a_muted_bus_is_silent_but_its_meter_works() {
        let mut m = mixer();
        m.bus_mut("program").unwrap().mute = true;
        let o = settled(&mut m, 0.5, 0.5);
        assert!(o["program"].l.iter().all(|&s| s == 0.0));
        assert_eq!(m.bus_levels("program").unwrap().peak_db, -100.0);
        assert!(
            m.channel_levels("a").unwrap().peak_db > -7.0,
            "channel meters read before the fader and the mute"
        );
    }

    #[test]
    fn the_bus_never_exceeds_full_scale() {
        let mut m = Mixer::new(
            48_000,
            (0..8)
                .map(|i| Channel::new(&format!("c{i}"), "c", "program"))
                .collect(),
            vec![Bus::new("program", "P")],
        );
        let x = vec![1.0f32; 64];
        let ins: Vec<(String, &[f32])> = (0..8).map(|i| (format!("c{i}"), x.as_slice())).collect();
        let ins: Vec<(&str, &[f32])> = ins.iter().map(|(a, b)| (a.as_str(), *b)).collect();
        for _ in 0..4 {
            let o = m.process(&ins, 64);
            assert!(o["program"]
                .l
                .iter()
                .chain(&o["program"].r)
                .all(|s| s.abs() <= 1.0));
        }
    }

    #[test]
    fn latency_compensation_lines_up_an_impulse_through_a_slow_channel() {
        let mut m = Mixer::new(
            48_000,
            vec![
                Channel::new("fast", "F", "p"),
                Channel::new("slow", "S", "p"),
            ],
            vec![Bus::new("p", "P")],
        );
        m.bus_mut("p").unwrap().soft_clip_knee = None;
        for c in ["fast", "slow"] {
            m.channel_mut(c).unwrap().pan = -1.0;
        }
        assert_eq!(m.set_latency("slow", 3), 3);
        assert_eq!(m.latency_samples(), 3);
        // settle the gain ramps with silence
        m.process(&[], 16);
        let mut fast = vec![0.0; 16];
        let mut slow = vec![0.0; 16];
        fast[0] = 1.0; // arrives immediately
        slow[3] = 1.0; // the plugin delayed it by 3 samples
        let o = m.process(&[("fast", &fast), ("slow", &slow)], 16);
        let l = &o["p"].l;
        let hot: Vec<usize> = l
            .iter()
            .enumerate()
            .filter(|(_, s)| s.abs() > 0.01)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(hot, [3], "both impulses land on sample 3: {l:?}");
        assert!((l[3] - 2.0).abs() < 1e-3);
    }

    #[test]
    fn missing_and_short_inputs_are_silence() {
        let mut m = mixer();
        let o = m.process(&[("a", &[1.0, 1.0])], 8);
        assert_eq!(o["program"].l.len(), 8);
        assert!(o["program"].l[4..].iter().all(|&s| s == 0.0));
        assert!(m.process(&[("ghost", &[1.0])], 8)["program"]
            .l
            .iter()
            .all(|&s| s == 0.0));
    }

    #[test]
    fn the_surface_mutes_solos_and_sets_levels_over_the_wire_format() {
        let mut m = mixer();
        assert_eq!(
            dispatch(&mut m, 0, &json!({"op": "press", "id": "mute:a"}))["ok"],
            true
        );
        assert!(m.channels().next().unwrap().mute);
        let r = dispatch(&mut m, 0, &json!({"op": "press", "id": "mute:a"}));
        assert_eq!(r["state"]["controls"][0]["active"], false);
        assert_eq!(
            dispatch(
                &mut m,
                0,
                &json!({"op": "set_option", "id": "gain:b", "value": -12})
            )["ok"],
            true
        );
        assert_eq!(m.channels().nth(1).unwrap().gain_db, -12.0);
        assert_eq!(
            dispatch(
                &mut m,
                0,
                &json!({"op": "set_option", "id": "pan:b", "value": -50})
            )["ok"],
            true
        );
        assert_eq!(m.channels().nth(1).unwrap().pan, -0.5);
        assert_eq!(
            dispatch(
                &mut m,
                0,
                &json!({"op": "set_option", "id": "busgain:program", "value": -3})
            )["ok"],
            true
        );
        for bad in [
            json!({"op": "set_option", "id": "gain:b", "value": 99}),
            json!({"op": "set_option", "id": "gain:zzz", "value": 0}),
            json!({"op": "set_option", "id": "gain:b", "value": "loud"}),
            json!({"op": "press", "id": "mute:zzz"}),
            json!({"op": "press", "id": "dance"}),
        ] {
            assert_eq!(dispatch(&mut m, 0, &bad)["ok"], false, "{bad}");
        }
        let s = m.state();
        assert!(
            s.items.iter().any(|i| i["kind"] == "bus")
                && s.items.iter().any(|i| i["kind"] == "channel")
        );
    }
}
