//! The host and its protocol surface with a scripted listener (no model needed): load, arm,
//! hear, follow, override, undo, disarm, all through `press` the way the window and the phone do.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use studio_core::ui::{dispatch, Surface};
use studio_follow::replay::parse_transcript;
use studio_follow::{Micros, TimedWord};
use studio_pilot::host::{Listener, PilotHost};
use studio_pilot::surface::PilotSurface;

/// Says the scripted words once enough audio has gone by.
struct Script {
    words: Vec<TimedWord>,
    next: usize,
    fed_us: Micros,
    at0: Option<Micros>,
}

impl Listener for Script {
    fn accept(&mut self, at: Micros, pcm: &[i16]) -> Vec<TimedWord> {
        let a0 = *self.at0.get_or_insert(at);
        self.fed_us = at + pcm.len() as u64 * 1_000_000 / 16_000 - a0;
        let mut out = vec![];
        while self.next < self.words.len() && self.words[self.next].end_us <= self.fed_us {
            let mut w = self.words[self.next].clone();
            w.start_us += a0;
            w.end_us += a0;
            out.push(w);
            self.next += 1;
        }
        out
    }
    fn finish(&mut self) -> Vec<TimedWord> {
        vec![]
    }
}

fn slides() -> Value {
    json!({
        "mode": "songs",
        "lead_ms": 0,
        "slides": [
            {"id":"v1","group":"Verse 1","lines":["Amazing grace how sweet the sound","That saved a wretch like me","I once was lost but now am found","Was blind but now I see"]},
            {"id":"c","group":"Chorus","lines":["My chains are gone I have been set free","My God my Saviour has ransomed me","And like a flood his mercy reigns","Unending love amazing grace"]},
            {"id":"v2","group":"Verse 2","lines":["The Lord has promised good to me","His word my hope secures","He will my shield and portion be","As long as life endures"]}
        ]
    })
}

fn host_with(words: &str) -> Arc<Mutex<PilotHost>> {
    let mut h = PilotHost::default();
    let w = parse_transcript(words);
    h.set_factory(Box::new(move || {
        Ok(Box::new(Script {
            words: w.clone(),
            next: 0,
            fed_us: 0,
            at0: None,
        }))
    }));
    Arc::new(Mutex::new(h))
}

fn press(s: &mut PilotSurface, id: &str, arg: Value) -> Value {
    dispatch(s, 0, &json!({"op":"press","id":id,"arg":arg}))
}

fn follow(v: &Value) -> &Value {
    v["state"]["items"]
        .as_array()
        .and_then(|a| a.iter().find(|i| i["kind"] == "follow"))
        .expect("a follow item")
}

fn listen(h: &Arc<Mutex<PilotHost>>, seconds: f64) {
    let block = vec![0.0f32; 1600];
    for _ in 0..(seconds * 10.0) as usize {
        let mut g = h.lock().unwrap();
        g.feed(&block, 16_000);
    }
}

#[test]
fn load_arm_hear_follow_and_disarm_through_the_protocol() {
    let h = host_with(
        "1.0 that saved a wretch like me\n5.0 i once was lost but now am found\n9.0 was blind but now i see\n13.0 my chains are gone i have been set free\n17.0 my god my saviour has ransomed me\n21.0 and like a flood his mercy reigns\n",
    );
    let mut s = PilotSurface(h.clone());
    let r = press(&mut s, "follow_load", slides());
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(follow(&r)["loaded"], true);
    press(&mut s, "slides_action", json!({"type":"goto","index":0}));
    h.lock().unwrap().tick(10_000_000); // the manual pause ends
    let r = press(&mut s, "follow_arm", json!(true));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(follow(&r)["state"], "armed");
    assert_eq!(follow(&r)["listening"], true);
    listen(&h, 30.0);
    let r = dispatch(&mut s, 0, &json!({"op":"state"}));
    assert_eq!(
        follow(&r)["shown"],
        1,
        "the chorus is on air: {}",
        follow(&r)
    );
    assert!(follow(&r)["heardWords"].as_u64().unwrap() > 10);
    // Disarm: the recogniser stops, and nothing moves any more.
    let r = press(&mut s, "follow_arm", json!(false));
    assert_eq!(follow(&r)["state"], "off");
    assert_eq!(follow(&r)["listening"], false);
}

#[test]
fn arming_without_a_model_or_slides_is_refused_with_a_reason() {
    let h = Arc::new(Mutex::new(PilotHost::default()));
    let mut s = PilotSurface(h.clone());
    let r = press(&mut s, "follow_arm", json!(true));
    assert_eq!(r["ok"], false);
    assert!(
        r["error"].as_str().unwrap().contains("Load the slides"),
        "{r}"
    );
    press(&mut s, "follow_load", slides());
    let r = press(&mut s, "follow_arm", json!(true));
    assert!(r["error"].as_str().unwrap().contains("speech model"), "{r}");
    let r = dispatch(&mut s, 0, &json!({"op":"state"}));
    assert_eq!(follow(&r)["listening"], false);
}

#[test]
fn nothing_is_heard_while_disarmed() {
    let h = host_with("1.0 my chains are gone i have been set free\n");
    let mut s = PilotSurface(h.clone());
    press(&mut s, "follow_load", slides());
    listen(&h, 10.0);
    assert_eq!(h.lock().unwrap().pilot().unwrap().show.index(), None);
    assert_eq!(h.lock().unwrap().heard_words, 0);
}

#[test]
fn sensitivity_undo_and_bad_requests() {
    let h = host_with("");
    let mut s = PilotSurface(h);
    press(&mut s, "follow_load", slides());
    let r = dispatch(
        &mut s,
        0,
        &json!({"op":"set_option","id":"follow_sensitivity","value":0.8}),
    );
    assert_eq!(r["ok"], true);
    assert!((follow(&r)["sensitivity"].as_f64().unwrap() - 0.8).abs() < 1e-6);
    let r = press(&mut s, "follow_undo", Value::Null);
    assert_eq!(r["ok"], false, "nothing to undo says so");
    assert_eq!(
        press(&mut s, "follow_load", json!({"mode":"x","slides":[]}))["ok"],
        false
    );
    assert!(
        s.press(0, "mixer_gain", None).is_err(),
        "other surfaces' ids are not ours"
    );
}

#[test]
fn an_operator_slide_change_through_the_protocol_pauses_autopilot() {
    let h = host_with("");
    let mut s = PilotSurface(h);
    press(&mut s, "follow_load", slides());
    press(&mut s, "slides_next", Value::Null);
    let r = press(&mut s, "follow_arm", json!(true));
    assert_eq!(follow(&r)["state"], "armed");
    let r = press(&mut s, "slides_next", Value::Null);
    assert_eq!(follow(&r)["state"], "paused");
    assert_eq!(follow(&r)["shown"], 1);
}

#[test]
fn words_from_the_host_drive_the_slides_without_a_model_or_a_microphone() {
    let h = Arc::new(Mutex::new(PilotHost::default()));
    let mut s = PilotSurface(h.clone());
    press(&mut s, "follow_load", slides());
    // Words are refused until the host says it does the recognising.
    let r = press(&mut s, "follow_words", json!({"words":[{"text":"grace"}]}));
    assert_eq!(r["ok"], false);
    let r = press(&mut s, "follow_external_speech", json!({"on": true}));
    let f = follow(&r);
    assert_eq!(f["speech"], "external");
    assert_eq!(f["hasModel"], true);
    assert_eq!(f["canInstall"], false);
    press(&mut s, "slides_action", json!({"type":"goto","index":0}));
    h.lock().unwrap().tick(10_000_000);
    let r = press(&mut s, "follow_arm", json!(true));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(follow(&r)["listening"], false, "no PCM microphone to open");
    assert_eq!(follow(&r)["state"], "armed");
    let say = |s: &mut PilotSurface, text: &str, t0: f64, fin: bool| {
        let words: Vec<Value> = text
            .split_whitespace()
            .enumerate()
            .map(|(i, w)| {
                json!({"text": w, "start_ms": 10_000.0 + (t0 + i as f64 * 0.4) * 1000.0,
                       "end_ms": 10_000.0 + (t0 + i as f64 * 0.4 + 0.3) * 1000.0,
                       "confidence": 0.9, "final": fin})
            })
            .collect();
        press(s, "follow_words", json!({"words": words}))
    };
    // A partial hypothesis grows, then the final result arrives (as Apple's recogniser does).
    say(&mut s, "that saved a wretch", 1.0, false);
    say(&mut s, "that saved a wretch like me", 1.0, true);
    say(&mut s, "i once was lost but now am found", 5.0, true);
    say(&mut s, "was blind but now i see", 9.0, true);
    say(
        &mut s,
        "my chains are gone i have been set free",
        13.0,
        true,
    );
    let r = say(&mut s, "my god my saviour has ransomed me", 17.0, true);
    let f = follow(&r);
    assert_eq!(f["shown"], 1, "the chorus is on air: {f}");
    assert!(f["heardWords"].as_u64().unwrap() > 15);
    // The install flow is not offered, and cannot be started.
    assert_eq!(press(&mut s, "follow_install", Value::Null)["ok"], false);
    // Turning it off puts the normal path back.
    let r = press(&mut s, "follow_external_speech", json!({"on": false}));
    assert_eq!(follow(&r)["speech"], "none");
}

fn external_host() -> (Arc<Mutex<PilotHost>>, PilotSurface) {
    let h = Arc::new(Mutex::new(PilotHost::default()));
    let mut s = PilotSurface(h.clone());
    press(&mut s, "follow_external_speech", json!({"on": true}));
    (h, s)
}

fn words_at(s: &mut PilotSurface, text: &str, t0_ms: f64, fin: bool) -> Value {
    let words: Vec<Value> = text
        .split_whitespace()
        .enumerate()
        .map(|(i, w)| {
            json!({"text": w, "start_ms": i as f64 * 400.0, "end_ms": i as f64 * 400.0 + 300.0,
                   "confidence": 0.9, "final": fin})
        })
        .collect();
    press(s, "follow_words", json!({"words": words, "at_ms": t0_ms}))
}

#[test]
fn a_spoken_scripture_reference_arriving_as_host_words_shows_the_verse_slide() {
    let (h, mut s) = external_host();
    let r = press(
        &mut s,
        "follow_load",
        json!({"mode":"speech","lead_ms":0,"slides":[
            {"id":"i","lines":["Hospitality","Opening our homes"]},
            {"id":"j","lines":["John 3:16","For God so loved the world"]},
            {"id":"k","lines":["Make room this week"]}]}),
    );
    assert_eq!(r["ok"], true, "{r}");
    press(&mut s, "slides_action", json!({"type":"goto","index":0}));
    h.lock().unwrap().tick(10_000_000);
    press(&mut s, "follow_arm", json!(true));
    words_at(
        &mut s,
        "turn with me to john chapter three verse sixteen",
        11_000.0,
        true,
    );
    // Time passes so the reference settles.
    h.lock().unwrap().tick(14_000_000);
    let r = dispatch(&mut s, 0, &json!({"op":"state"}));
    assert_eq!(follow(&r)["shown"], 1, "{}", follow(&r));
}

#[test]
fn undo_and_operator_overrides_still_win_over_host_words() {
    let (h, mut s) = external_host();
    press(&mut s, "follow_load", slides());
    press(&mut s, "slides_action", json!({"type":"goto","index":0}));
    h.lock().unwrap().tick(10_000_000);
    press(&mut s, "follow_arm", json!(true));
    for (i, l) in [
        "that saved a wretch like me",
        "i once was lost but now am found",
        "was blind but now i see",
        "my chains are gone i have been set free",
        "my god my saviour has ransomed me",
    ]
    .iter()
    .enumerate()
    {
        words_at(&mut s, l, 11_000.0 + i as f64 * 4_000.0, true);
    }
    let r = dispatch(&mut s, 0, &json!({"op":"state"}));
    assert_eq!(follow(&r)["shown"], 1, "the chorus came up: {}", follow(&r));
    // Undo takes it back at once.
    let r = press(&mut s, "follow_undo", Value::Null);
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(follow(&r)["shown"], 0);
    // An operator move pauses autopilot: more singing does not pull the show away.
    let r = press(&mut s, "slides_action", json!({"type":"goto","index":2}));
    assert_eq!(follow(&r)["state"], "paused");
    words_at(&mut s, "amazing grace how sweet the sound", 29_500.0, true);
    words_at(&mut s, "that saved a wretch like me", 31_000.0, true);
    let r = dispatch(&mut s, 0, &json!({"op":"state"}));
    assert_eq!(follow(&r)["shown"], 2, "the operator's choice stands");
}
