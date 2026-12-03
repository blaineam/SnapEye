//! The engine's clip sound following the show's clip clock (`Studio::clip_audio`): play, pause,
//! seek, stop, volume and loops reach the program at the right place, with no clicks.

mod common;

use serde_json::{json, Value};
use studio_audio::clip::ClipAudioSource;
use studio_audio::mixer::{Bus, Channel};
use studio_audio_rt::engine::{ClipFollow, Engine};
use studio_core::edit::Origin;
use studio_core::studio::Studio;
use studio_core::time::secs;
use studio_core::transition::Transition;
use studio_core::ui::dispatch;

const RATE: u32 = 48_000;
const BLOCK: usize = 480; // 10 ms

/// Left sample at frame `f` is `f / 1e6`: the program says where in the clip it is playing from.
struct Ramp(u64);

impl ClipAudioSource for Ramp {
    fn read(&mut self, start: u64, out: &mut [f32]) -> usize {
        let n = (out.len() / 2).min(self.0.saturating_sub(start) as usize);
        for i in 0..n {
            let v = (start + i as u64) as f32 / 1e6;
            out[i * 2] = v;
            out[i * 2 + 1] = v;
        }
        n
    }
    fn duration_frames(&self) -> u64 {
        self.0
    }
}

fn press(s: &mut Studio, now: u64, id: &str, arg: Value) -> Value {
    dispatch(s, now, &json!({"op":"press","id":id,"arg":arg}))
}

fn show(extra: Value) -> Studio {
    let mut p = common::project();
    p.default_transition = Transition::Cut;
    let mut s = Studio::new(p);
    s.switch(0, "wide", None, Origin::Manual).unwrap();
    let r = press(
        &mut s,
        0,
        "media_import",
        json!({"id":"intro","path":"/media/intro.mp4","duration_us":secs(10),"has_audio":true,"clip":false}),
    );
    assert_eq!(r["ok"], true, "{r}");
    let mut arg = json!({"id":"bumper","media":"intro","name":"Bumper"});
    for (k, v) in extra.as_object().cloned().unwrap_or_default() {
        arg[k] = v;
    }
    let r = press(&mut s, 0, "media_clip_add", arg);
    assert_eq!(r["ok"], true, "{r}");
    s
}

fn engine() -> Engine {
    let mut e = Engine::new(
        RATE,
        vec![Channel::new("mic1", "Host", "program")],
        vec![Bus::new("program", "Program")],
        "program",
    );
    e.mixer().bus_mut("program").unwrap().soft_clip_knee = None;
    e.add_clip("bumper", "Bumper", Box::new(Ramp(RATE as u64 * 10)))
        .unwrap();
    e
}

/// One 10 ms step of the host: the show's clock, then the mixer block.
fn step(s: &mut Studio, e: &mut Engine, now: u64) -> Vec<f32> {
    s.tick(now).unwrap();
    let wanted: Vec<ClipFollow> = s
        .clip_audio(now)
        .into_iter()
        .map(|a| ClipFollow {
            id: a.clip,
            playing: a.playing,
            position_us: a.position_us,
            volume: a.volume,
        })
        .collect();
    e.follow_clips(&wanted);
    e.process(&[("mic1", &[0.0f32; BLOCK][..])], BLOCK)
        .program
        .l
}

fn frame_of(v: f32) -> i64 {
    (v * 1e6).round() as i64
}

/// The host: the show, the engine, and the show's clock.
struct Rig {
    s: Studio,
    e: Engine,
    now: u64,
}

impl Rig {
    fn new(extra: Value) -> Rig {
        Rig {
            s: show(extra),
            e: engine(),
            now: 0,
        }
    }
    fn run(&mut self, ms: u64) -> Vec<f32> {
        let mut out = vec![];
        for _ in 0..ms / 10 {
            self.now += 10_000;
            out.extend(step(&mut self.s, &mut self.e, self.now));
        }
        out
    }
    fn press(&mut self, id: &str, arg: Value) {
        let r = press(&mut self.s, self.now, id, arg);
        assert_eq!(r["ok"], true, "{id}: {r}");
    }
}

fn max_step(l: &[f32]) -> f32 {
    (1..l.len())
        .map(|i| (l[i] - l[i - 1]).abs())
        .fold(0.0f32, f32::max)
}

#[test]
fn the_sound_follows_play_pause_seek_and_stop_of_the_show() {
    let mut r = Rig::new(json!({}));
    let silent = r.run(500);
    assert!(
        silent.iter().all(|v| v.abs() < 1e-6),
        "idle clips are silent"
    );
    r.press("media_play", json!({"clip":"bumper"}));
    let out = r.run(2_000);
    // 1.5 s after the press the program carries the clip's 1.5 s (within the follow tolerance)
    let at_us = frame_of(out[72_000]) * 1_000_000 / RATE as i64;
    assert!(
        (at_us - 1_500_000).abs() <= 50_000,
        "{at_us} us into the clip at 1.5 s"
    );
    assert!(r.e.clip_state("bumper").unwrap().playing);
    // pause: silence, and the position holds
    r.press("media_pause", json!({"clip":"bumper"}));
    let out = r.run(500);
    assert!(out[1_000..].iter().all(|v| v.abs() < 1e-6));
    let held = r.e.clip_state("bumper").unwrap().position_us;
    assert!((held as i64 - 2_000_000).abs() <= 60_000, "held at {held}");
    r.run(1_000);
    assert_eq!(
        r.e.clip_state("bumper").unwrap().position_us,
        held,
        "still held"
    );
    // seek while paused, then play: the sound comes from the new place
    r.press("media_seek", json!({"clip":"bumper","position_us":secs(6)}));
    r.press("media_play", json!({"clip":"bumper"}));
    let out = r.run(1_000);
    let at_us = frame_of(out[40_000]) * 1_000_000 / RATE as i64;
    let want = secs(6) as i64 + (40_000 * 1_000_000 / RATE as i64);
    assert!((at_us - want).abs() <= 60_000, "{at_us} vs {want}");
    // seek while playing: no click, and the sound is from the new place
    r.press("media_seek", json!({"clip":"bumper","position_us":secs(2)}));
    let out = r.run(500);
    assert!(
        max_step(&out) < 0.01,
        "a click of {} at the seek",
        max_step(&out)
    );
    let at_us = frame_of(out[20_000]) * 1_000_000 / RATE as i64;
    assert!(
        (at_us - (secs(2) as i64 + 416_000)).abs() <= 60_000,
        "{at_us}"
    );
    // stop: the sound is taken off the mixer
    r.press("media_stop", json!(null));
    let out = r.run(500);
    assert!(out[2_000..].iter().all(|v| v.abs() < 1e-6));
    assert!(!r.e.clip_state("bumper").unwrap().playing);
}

#[test]
fn the_clips_own_volume_is_applied_smoothly() {
    let mut r = Rig::new(json!({}));
    r.run(200);
    r.press("media_play", json!({"clip":"bumper"}));
    r.run(1_500);
    r.press("media_set_volume", json!({"clip":"bumper","volume":0.4}));
    let quiet = r.run(500);
    // the ramp's value at the playhead (frame / 1e6), times the clip's own volume
    let frame = r.e.clip_state("bumper").unwrap().position_us as f32 * 0.048;
    let expect = frame / 1e6 * 0.4;
    let got = quiet[quiet.len() - 1];
    assert!((got / expect - 1.0).abs() < 0.1, "{got} vs {expect}");
    // the ramp itself moves 1e-6 per frame: anything bigger is the volume change
    assert!(max_step(&quiet) < 0.002, "volume step {}", max_step(&quiet));
}

#[test]
fn a_looping_clip_wraps_inside_its_range_without_a_click() {
    let mut r = Rig::new(json!({"loop": true, "start_at_us": secs(1), "end_at_us": secs(2)}));
    r.run(200);
    r.press("media_play", json!({"clip":"bumper"}));
    let out = r.run(3_800); // nearly four laps of a one-second range
    let played = &out[2_000..];
    for v in played {
        let f = frame_of(*v);
        assert!(
            (RATE as i64 - 2_000..=2 * RATE as i64 + 2_000).contains(&f),
            "frame {f} is outside the loop range"
        );
    }
    assert!(
        max_step(played) < 0.01,
        "a click of {} at a loop point",
        max_step(played)
    );
    assert!(r.e.clip_state("bumper").unwrap().playing);
}
