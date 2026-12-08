//! Channels and inputs through the protocol: adding and removing channels, binding them to the
//! channels of an input device, a device that goes away and comes back, plug-in slots, monitor.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use studio_audio::mixer::{Bus, Channel};
use studio_audio::plugin::fake::FakeHost;
use studio_audio_rt::engine::Engine;
use studio_audio_rt::inputs::{InputsSurface, NoPlugins, MONITOR_BUS};
use studio_core::ui::{PressError, Surface};

struct Rig {
    audio: Arc<Mutex<Engine>>,
    s: InputsSurface,
}

fn rig_with(host: Box<dyn studio_audio::plugin::PluginHost + Send>) -> Rig {
    let e = Engine::new(
        48_000,
        vec![Channel::new("mic1", "Host mic", "master")],
        vec![
            Bus::new("master", "Master"),
            Bus::new(MONITOR_BUS, "Monitor"),
        ],
        "master",
    );
    let audio = Arc::new(Mutex::new(e));
    let mut s = InputsSurface::new(audio.clone(), host);
    s.adopt("mic1");
    Rig { audio, s }
}

fn rig() -> Rig {
    rig_with(Box::new(NoPlugins))
}

impl Rig {
    fn press(&mut self, id: &str, arg: Value) -> Result<(), PressError> {
        self.s.press(0, id, Some(&arg))
    }
    fn channel(&self, id: &str) -> Value {
        self.s
            .state()
            .items
            .into_iter()
            .find(|i| i["kind"] == "channel" && i["id"] == id)
            .unwrap_or_else(|| panic!("no channel item {id}"))
    }
    fn devices(&mut self, list: Value) {
        self.press("input_devices", json!({"devices": list}))
            .unwrap();
    }
    /// Switch the clean-up on `channel` to bypass, so tests hear only what they are testing.
    fn clean_off(&mut self, channel: &str) {
        let mut c = self.s.clean_rig();
        c.press(
            0,
            "cleanup_bypass",
            Some(&json!({"id": channel, "on": true})),
        )
        .unwrap();
        self.program_peak(channel, 0.1, 3);
    }
    /// Run `blocks` of 480 frames of a 1 kHz tone of amplitude `level` into `channel`; the program
    /// peak over the last block.
    fn program_peak(&self, channel: &str, level: f32, blocks: usize) -> f32 {
        let mut a = self.audio.lock().unwrap();
        let x = tone(level);
        let mut peak = 0.0f32;
        for _ in 0..blocks {
            let out = a.process(&[(channel, &x[..])], 480);
            peak = out
                .program
                .l
                .iter()
                .chain(&out.program.r)
                .fold(0.0f32, |m, v| m.max(v.abs()));
        }
        peak
    }
}

fn tone(level: f32) -> Vec<f32> {
    // 1 kHz at 48 kHz: 48 samples a cycle, 480 is whole cycles, so every block is the same
    (0..480)
        .map(|i| level * (std::f32::consts::TAU * i as f32 / 48.0).sin())
        .collect()
}

fn interface() -> Value {
    json!([
        {"id": "usb-1", "name": "Scarlett 18i20", "channels": 18},
        {"id": "builtin", "name": "Built-in microphone", "channels": 1, "default": true}
    ])
}

fn refused(r: Result<(), PressError>) -> String {
    match r {
        Err(PressError::Refused(m)) => m,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_mono_channel_is_bound_to_chosen_channel_of_an_interface() {
    let mut r = rig();
    r.devices(interface());
    r.press(
        "channel_add",
        json!({"id": "vocal", "name": "Vocal", "input": {"device": "usb-1", "channels": [3]}}),
    )
    .unwrap();
    let c = r.channel("vocal");
    assert_eq!(c["name"], "Vocal");
    assert_eq!(c["input"], json!({"device": "usb-1", "channels": [3]}));
    assert_eq!(c["device_state"], "ok");
    assert_eq!(c["slots"][0]["name"], "Clean-up");
    assert_eq!(c["slots"][0]["builtin"], true);
    // the faders work on the new channel like on any other
    r.s.set_option(0, "gain:vocal", &json!(-6.0)).unwrap();
    r.s.press(0, "mute:vocal", None).unwrap();
    assert_eq!(r.channel("vocal")["mute"], true);
    // and the clean-up is there for it
    assert!(r
        .s
        .state()
        .items
        .iter()
        .any(|i| i["kind"] == "input_device" && i["id"] == "usb-1"));
}

#[test]
fn a_stereo_pair_is_two_channels_panned_apart_from_two_channels_of_the_interface() {
    let mut r = rig();
    r.devices(interface());
    r.press(
        "channel_add",
        json!({"id": "keys", "name": "Keys", "channels": 2, "input": {"device": "usb-1", "channels": [5, 6]}}),
    )
    .unwrap();
    let (l, rr) = (r.channel("keys"), r.channel("keys-r"));
    assert_eq!(l["name"], "Keys L");
    assert_eq!(rr["name"], "Keys R");
    assert_eq!(l["input"]["channels"], json!([5]));
    assert_eq!(rr["input"]["channels"], json!([6]));
    assert_eq!(l["pair"], "keys-r");
    let pans: Vec<f64> = {
        let st = r.s.state();
        ["keys", "keys-r"]
            .iter()
            .map(|id| {
                st.options
                    .iter()
                    .find(|o| o.id == format!("pan:{id}"))
                    .unwrap()
                    .value
                    .as_f64()
                    .unwrap()
            })
            .collect()
    };
    assert_eq!(pans, vec![-100.0, 100.0]);
    // renaming and removing treat the pair as one
    r.press("channel_rename", json!({"id": "keys", "name": "Piano"}))
        .unwrap();
    assert_eq!(r.channel("keys")["name"], "Piano L");
    assert_eq!(r.channel("keys-r")["name"], "Piano R");
    // re-binding the pair moves both sides
    r.press(
        "channel_input",
        json!({"id": "keys", "device": "usb-1", "channels": [7, 8]}),
    )
    .unwrap();
    assert_eq!(r.channel("keys")["input"]["channels"], json!([7]));
    assert_eq!(r.channel("keys-r")["input"]["channels"], json!([8]));
    r.press("channel_remove", json!({"id": "keys-r"})).unwrap();
    assert!(r
        .s
        .state()
        .items
        .iter()
        .all(|i| i["id"] != "keys" && i["id"] != "keys-r"));
}

#[test]
fn a_device_that_goes_away_reads_missing_and_rebinds_when_it_comes_back() {
    let mut r = rig();
    r.devices(interface());
    r.press(
        "channel_add",
        json!({"id": "vocal", "name": "Vocal", "input": {"device": "usb-1", "channels": [3]}}),
    )
    .unwrap();
    assert_eq!(r.channel("vocal")["device_state"], "ok");
    // unplugged
    r.devices(json!([{"id": "builtin", "name": "Built-in microphone", "channels": 1}]));
    let c = r.channel("vocal");
    assert_eq!(c["device_state"], "missing");
    assert_eq!(
        c["input"],
        json!({"device": "usb-1", "channels": [3]}),
        "the choice is kept"
    );
    let gone =
        r.s.state()
            .items
            .into_iter()
            .find(|i| i["kind"] == "input_device" && i["id"] == "usb-1")
            .unwrap();
    assert_eq!(gone["present"], false, "the page can name what is missing");
    // back (a different interface with that id but fewer channels is still missing)
    r.devices(json!([{"id": "usb-1", "name": "Scarlett 2i2", "channels": 2}]));
    assert_eq!(r.channel("vocal")["device_state"], "missing");
    r.devices(interface());
    assert_eq!(r.channel("vocal")["device_state"], "ok", "no action needed");
}

#[test]
fn the_host_can_say_a_channel_is_missing_until_the_list_changes() {
    let mut r = rig();
    r.devices(interface());
    r.press(
        "channel_add",
        json!({"id": "a", "name": "A", "input": {"device": "builtin", "channels": [1]}}),
    )
    .unwrap();
    r.press("input_state", json!({"id": "a", "state": "missing"}))
        .unwrap();
    assert_eq!(r.channel("a")["device_state"], "missing");
    r.devices(interface());
    assert_eq!(r.channel("a")["device_state"], "ok");
    assert!(
        refused(r.press("input_state", json!({"id": "mic1", "state": "missing"})))
            .contains("no input")
    );
    assert!(
        refused(r.press("input_state", json!({"id": "a", "state": "maybe"})))
            .contains("ok or missing")
    );
}

#[test]
fn unassigned_none_and_unbinding() {
    let mut r = rig();
    assert_eq!(r.channel("mic1")["device_state"], "unassigned");
    r.devices(interface());
    r.press(
        "channel_input",
        json!({"id": "mic1", "device": "builtin", "channels": [1]}),
    )
    .unwrap();
    assert_eq!(r.channel("mic1")["device_state"], "ok");
    r.press("channel_input", json!({"id": "mic1", "device": null}))
        .unwrap();
    assert_eq!(r.channel("mic1")["device_state"], "unassigned");
    assert_eq!(r.channel("mic1")["input"], Value::Null);
    // a channel somebody else made (a paired phone) has nothing to assign
    r.audio
        .lock()
        .unwrap()
        .add_channel(Channel::new("phone-1", "Phone", "master"))
        .unwrap();
    assert_eq!(r.channel("phone-1")["device_state"], "none");
    assert!(
        refused(r.press("channel_remove", json!({"id": "phone-1"}))).contains("guest or a clip")
    );
    assert!(refused(r.press(
        "channel_input",
        json!({"id": "nobody", "device": "x", "channels": [1]})
    ))
    .contains("no channel"));
}

#[test]
fn bad_requests_are_refused_in_plain_words() {
    let mut r = rig();
    r.devices(interface());
    let add = |r: &mut Rig, v: Value| refused(r.press("channel_add", v));
    assert!(add(&mut r, json!({"name": ""})).contains("name"));
    assert!(add(&mut r, json!({"name": "x", "channels": 3})).contains("mono"));
    assert!(add(&mut r, json!({"name": "x", "id": "Bad Id"})).contains("a to z"));
    assert!(add(&mut r, json!({"name": "x", "id": "mic1"})).contains("already"));
    assert!(add(
        &mut r,
        json!({"name": "x", "input": {"device": "builtin", "channels": [2]}})
    )
    .contains("has 1 channel, not 2"));
    assert!(add(
        &mut r,
        json!({"name": "x", "input": {"device": "usb-1", "channels": [0]}})
    )
    .contains("from 1"));
    assert!(add(
        &mut r,
        json!({"name": "x", "input": {"device": "usb-1", "channels": [1, 2, 3]}})
    )
    .contains("one or two"));
    assert!(add(
        &mut r,
        json!({"name": "x", "channels": 2, "input": {"device": "usb-1", "channels": [1]}})
    )
    .contains("two channels"));
    assert!(add(&mut r, json!({"name": "x", "demo": "tuba"})).contains("voice or music"));
    // nothing half-made was left behind
    assert!(r.s.state().items.iter().all(|i| i["name"] != "x"));
    // two channels summed (a stereo source into one fader) is fine
    r.press(
        "channel_add",
        json!({"name": "Stereo mic", "input": {"device": "usb-1", "channels": [1, 2]}}),
    )
    .unwrap();
    // generated ids do not collide
    r.press("channel_add", json!({"name": "Stereo mic"}))
        .unwrap();
    r.press("channel_add", json!({"name": "Stereo mic"}))
        .unwrap();
    let ids: Vec<String> =
        r.s.state()
            .items
            .iter()
            .filter(|i| i["kind"] == "channel")
            .map(|i| i["id"].as_str().unwrap().to_string())
            .collect();
    assert!(
        ids.contains(&"stereo-mic".into())
            && ids.contains(&"stereo-mic-2".into())
            && ids.contains(&"stereo-mic-3".into()),
        "{ids:?}"
    );
    // the most channels
    for i in 0..40 {
        if r.press("channel_add", json!({"id": format!("c{i}"), "name": "c"}))
            .is_err()
        {
            assert!(i > 20, "not too early");
            return;
        }
    }
    panic!("a limit on channels");
}

#[test]
fn plugin_slots_are_added_bypassed_and_removed_and_really_change_the_sound() {
    let mut r = rig_with(Box::new(FakeHost));
    r.clean_off("mic1");
    let st = r.s.state();
    let cat = st
        .items
        .iter()
        .find(|i| i["kind"] == "plugin_catalog")
        .unwrap();
    let plugin = cat["plugins"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(cat["plugins"][0]["name"], "Half");
    let open = r.program_peak("mic1", 0.5, 20);
    r.press("plugin_add", json!({"channel": "mic1", "plugin": plugin}))
        .unwrap();
    let c = r.channel("mic1");
    assert_eq!(c["slots"][1]["name"], "Half");
    assert_eq!(c["slots"][1]["bypass"], false);
    let halved = r.program_peak("mic1", 0.5, 20);
    assert!(
        (halved / open - 0.5).abs() < 0.05,
        "half as loud: {open} -> {halved}"
    );
    r.press("plugin_bypass", json!({"channel": "mic1", "slot": 1}))
        .unwrap();
    assert_eq!(r.channel("mic1")["slots"][1]["bypass"], true);
    let back = r.program_peak("mic1", 0.5, 20);
    assert!((back / open - 1.0).abs() < 0.05, "bypassed: {back}");
    r.press(
        "plugin_bypass",
        json!({"channel": "mic1", "slot": 1, "on": false}),
    )
    .unwrap();
    assert_eq!(r.channel("mic1")["slots"][1]["bypass"], false);
    r.press("plugin_remove", json!({"channel": "mic1", "slot": 1}))
        .unwrap();
    assert_eq!(r.channel("mic1")["slots"].as_array().unwrap().len(), 1);
    let after = r.program_peak("mic1", 0.5, 20);
    assert!((after / open - 1.0).abs() < 0.05, "removed: {after}");
    // refusals
    assert!(
        refused(r.press("plugin_remove", json!({"channel": "mic1", "slot": 0})))
            .contains("cleanup_bypass")
    );
    assert!(
        refused(r.press("plugin_bypass", json!({"channel": "mic1", "slot": 0})))
            .contains("cleanup_bypass")
    );
    assert!(
        refused(r.press("plugin_remove", json!({"channel": "mic1", "slot": 4})))
            .contains("no plug-in")
    );
    assert!(refused(r.press(
        "plugin_add",
        json!({"channel": "mic1", "plugin": "nothing:here"})
    ))
    .contains("no plug-in"));
    for _ in 0..7 {
        r.press("plugin_add", json!({"channel": "mic1", "plugin": plugin}))
            .unwrap();
    }
    assert!(
        refused(r.press("plugin_add", json!({"channel": "mic1", "plugin": plugin})))
            .contains("most plug-ins")
    );
}

#[test]
fn rebuilding_a_chain_keeps_the_clean_up_settings() {
    let mut r = rig_with(Box::new(FakeHost));
    let plugin = "gain:0.5:0";
    let clean = r.s.clean_rig();
    let ctl = clean.control("mic1").expect("a clean-up on mic1");
    let mut set = ctl.settings();
    set.noise.on = !set.noise.on;
    set.noise.strength = 0.77;
    ctl.set_settings(set.clone());
    // the control applies its change on the next audio block
    r.program_peak("mic1", 0.1, 4);
    r.press("plugin_add", json!({"channel": "mic1", "plugin": plugin}))
        .unwrap();
    let now = clean.control("mic1").unwrap().settings();
    assert_eq!(now.noise.on, set.noise.on);
    assert!(
        (now.noise.strength - 0.77).abs() < 1e-6,
        "{}",
        now.noise.strength
    );
}

#[test]
fn a_new_channel_has_its_own_clean_up_and_losing_the_channel_takes_it_away() {
    let mut r = rig();
    let rig_surface = r.s.clean_rig();
    r.press("channel_add", json!({"id": "vocal", "name": "Vocal"}))
        .unwrap();
    let st = rig_surface.state();
    assert!(st.items.iter().any(|i| i["channel"] == "vocal"));
    // it presses like the others
    let mut cr = rig_surface;
    cr.press(
        0,
        "cleanup_feature",
        Some(&json!({"id": "vocal", "feature": "noise", "on": true})),
    )
    .unwrap();
    r.press("channel_remove", json!({"id": "vocal"})).unwrap();
    assert!(cr.state().items.iter().all(|i| i["channel"] != "vocal"));
    assert!(r
        .audio
        .lock()
        .unwrap()
        .mixer_ref()
        .channel_levels("vocal")
        .is_none());
}

#[test]
fn monitor_sends_a_channel_to_the_monitor_bus_only_when_asked() {
    let mut r = rig();
    r.clean_off("mic1");
    let monitor_peak = |r: &Rig| {
        let mut a = r.audio.lock().unwrap();
        let x = tone(0.4);
        let mut p = 0.0f32;
        for _ in 0..20 {
            let out = a.process(&[("mic1", &x[..])], 480);
            p = out
                .live
                .get(MONITOR_BUS)
                .map_or(0.0, |m| m.l.iter().fold(0.0f32, |m, v| m.max(v.abs())));
        }
        p
    };
    assert_eq!(monitor_peak(&r), 0.0, "nothing is monitored to begin with");
    assert_eq!(r.channel("mic1")["monitor"], false);
    r.s.set_option(0, "monitor:mic1", &json!(true)).unwrap();
    assert_eq!(r.channel("mic1")["monitor"], true);
    assert!(monitor_peak(&r) > 0.05, "the channel is on the monitor bus");
    let st = r.s.state();
    assert_eq!(
        st.options
            .iter()
            .find(|o| o.id == "monitor:mic1")
            .unwrap()
            .value,
        json!(true)
    );
    assert!(
        st.options.iter().any(|o| o.id == "busgain:monitor"),
        "the monitor level"
    );
    r.s.set_option(0, "busgain:monitor", &json!(-12.0)).unwrap();
    r.s.set_option(0, "monitor:mic1", &json!(false)).unwrap();
    assert_eq!(monitor_peak(&r), 0.0);
    // the Apple apps send 1 and 0
    r.s.set_option(0, "monitor:mic1", &json!(1.0)).unwrap();
    assert_eq!(r.channel("mic1")["monitor"], true);
    r.s.set_option(0, "monitor:mic1", &json!(0.0)).unwrap();
    assert_eq!(r.channel("mic1")["monitor"], false);
    assert!(matches!(
        r.s.set_option(0, "monitor:nobody", &json!(true)),
        Err(PressError::Unknown(_))
    ));
    assert!(refused(r.s.set_option(0, "monitor:mic1", &json!("yes"))).contains("bad value"));
    // a host without a monitor output says so
    let e = Engine::new(
        48_000,
        vec![Channel::new("m", "M", "master")],
        vec![Bus::new("master", "Master")],
        "master",
    );
    let mut bare = InputsSurface::new(Arc::new(Mutex::new(e)), Box::new(NoPlugins));
    assert!(refused(bare.set_option(0, "monitor:m", &json!(true))).contains("no monitor output"));
    assert!(bare
        .state()
        .options
        .iter()
        .all(|o| !o.id.starts_with("monitor:")));
}

#[test]
fn a_demo_channel_makes_its_own_sound_and_is_not_bound_to_a_device() {
    let mut r = rig();
    r.press(
        "channel_add",
        json!({"id": "demo-voice", "name": "Demo voice", "demo": "voice"}),
    )
    .unwrap();
    r.press(
        "channel_add",
        json!({"id": "demo-music", "name": "Demo music", "demo": "music"}),
    )
    .unwrap();
    assert_eq!(r.channel("demo-voice")["device_state"], "demo");
    assert_eq!(r.channel("demo-music")["demo"], "music");
    // the host tick takes these sources and feeds the channels
    let demos = r.s.demos();
    let mut peaks = vec![];
    for _ in 0..40 {
        let blocks: Vec<(String, Vec<f32>)> = demos
            .lock()
            .unwrap()
            .iter_mut()
            .map(|(id, d)| (id.clone(), d.next_block(1600)))
            .collect();
        let ins: Vec<(&str, &[f32])> = blocks
            .iter()
            .map(|(i, b)| (i.as_str(), b.as_slice()))
            .collect();
        r.audio.lock().unwrap().process(&ins, 1600);
        peaks.push(
            r.audio
                .lock()
                .unwrap()
                .mixer_ref()
                .channel_levels("demo-music")
                .unwrap()
                .peak_db,
        );
    }
    assert!(
        peaks.iter().cloned().fold(f32::MIN, f32::max) > -30.0,
        "the meter moves: {peaks:?}"
    );
    r.press("channel_remove", json!({"id": "demo-voice"}))
        .unwrap();
    assert!(!demos.lock().unwrap().contains_key("demo-voice"));
}

/// The owner's complaint: a channel with a real input chosen must meter that input and nothing else.
#[test]
fn choosing_a_real_input_takes_over_a_sample_channel_and_the_meter_follows_the_input() {
    let mut r = rig();
    r.devices(interface());
    r.press(
        "channel_add",
        json!({"id": "host", "name": "Host", "demo": "voice"}),
    )
    .unwrap();
    let c = r.channel("host");
    assert_eq!(
        (c["source"].as_str(), c["device_state"].as_str()),
        (Some("sample"), Some("demo"))
    );
    assert_eq!(c["input_name"], Value::Null);
    r.press(
        "channel_input",
        json!({"id": "host", "device": "builtin", "channels": [1]}),
    )
    .unwrap();
    let c = r.channel("host");
    assert_eq!(c["source"], "input");
    assert_eq!(c["device_state"], "ok");
    assert_eq!(c["input_name"], "Built-in microphone");
    assert!(
        !r.s.demos().lock().unwrap().contains_key("host"),
        "its own sound stops"
    );
    // the host's tick feeds only what the input delivers: a quiet room reads quiet, a loud one loud
    let meter = |r: &Rig, level: f32| -> f32 {
        let mut a = r.audio.lock().unwrap();
        let x = tone(level);
        for _ in 0..20 {
            a.process(&[("host", &x[..])], 480);
        }
        a.mixer_ref().channel_levels("host").unwrap().peak_db
    };
    let quiet = meter(&r, 0.01);
    let loud = meter(&r, 0.5);
    let silent = {
        let mut a = r.audio.lock().unwrap();
        for _ in 0..200 {
            a.process(&[], 480);
        }
        a.mixer_ref().channel_levels("host").unwrap().peak_db
    };
    assert!(
        (quiet - (-40.0)).abs() < 1.5,
        "0.01 reads about -40 dBFS: {quiet}"
    );
    assert!(
        (loud - (-6.0)).abs() < 1.5,
        "0.5 reads about -6 dBFS: {loud}"
    );
    assert!(loud - quiet > 30.0, "the meter follows the level");
    assert!(silent < -50.0, "and falls when there is nothing: {silent}");
    // the device going away is shown with its name, not as a live meter
    r.devices(json!([]));
    let c = r.channel("host");
    assert_eq!(
        (c["device_state"].as_str(), c["input_name"].as_str()),
        (Some("missing"), Some("builtin"))
    );
}

#[test]
fn only_known_presses_and_the_mixers_own_ids_pass_through() {
    let mut r = rig();
    assert!(matches!(
        r.s.press(0, "channel_explode", None),
        Err(PressError::Unknown(_))
    ));
    r.s.press(0, "solo:mic1", None).unwrap();
    let st = r.s.state();
    assert!(st.controls.iter().any(|c| c.id == "solo:mic1" && c.active));
}

#[cfg(feature = "cpal")]
#[test]
fn the_machines_inputs_list_with_channel_counts() {
    // (a CI machine may have no sound device: the list is then empty, never a failure)
    let list = studio_audio_rt::device::list_inputs();
    for d in &list {
        assert!(!d.name.is_empty() && d.channels >= 1, "{d:?}");
    }
    assert!(list.iter().filter(|d| d.default).count() <= 1);
}
