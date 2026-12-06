//! The control surface for the clean-up: a `CleanRig` over the per-channel (and master)
//! [`plugin::Control`] handles, speaking the state/press shape of `design/STUDIO-PROTOCOL.md`.
//! Merge it into the composite surface like the mixer and the camera rig.
//!
//! State: one `cleanup` item per feed, read live (the `working` meters change every tick).
//! Presses: `cleanup_feature`, `cleanup_strength`, `cleanup_bypass`, `cleanup_learn`,
//! `cleanup_freeze`, `cleanup_loudness`; each `arg` is an object carrying the feed's `id`
//! (a mixer channel id, or `"master"`).

use serde_json::{json, Value};
use studio_core::time::Micros;
use studio_core::ui::{PressError, StateView, Surface};

use crate::plugin::Control;
use crate::{Feature, LearnState, LoudnessPreset, Settings, SourceKind, Status};

/// The master's feed id.
pub const MASTER: &str = "master";

/// Cloning shares the same feeds, so a host can add a clean-up to a channel made later.
#[derive(Clone, Default)]
pub struct CleanRig {
    feeds: std::sync::Arc<std::sync::Mutex<Vec<(String, Control)>>>,
}

fn feature_mut<'a>(s: &'a mut Settings, id: &str) -> Option<&'a mut Feature> {
    Some(match id {
        "tone" => &mut s.tone,
        "level" => &mut s.level,
        "noise" => &mut s.noise,
        "hum" => &mut s.hum,
        "gate" => &mut s.gate,
        "deess" => &mut s.deess,
        "room" => &mut s.room,
        "feedback" => &mut s.feedback,
        "ducking" => &mut s.ducking,
        "masking" => &mut s.masking,
        "limiter" => &mut s.limiter,
        "loudness" => &mut s.loudness,
        _ => return None,
    })
}

fn feature(s: &Settings, id: &str) -> Feature {
    let mut c = s.clone();
    *feature_mut(&mut c, id).expect("known feature")
}

const FEED_FEATURES: [&str; 10] = [
    "tone", "level", "noise", "hum", "gate", "deess", "room", "feedback", "ducking", "masking",
];

fn preset_id(p: LoudnessPreset) -> &'static str {
    match p {
        LoudnessPreset::Broadcast => "broadcast",
        LoudnessPreset::Web => "web",
        LoudnessPreset::WebLoud => "web_loud",
        LoudnessPreset::Podcast => "podcast",
        LoudnessPreset::Custom(_) => "custom",
    }
}

fn source_id(st: Option<&Status>, forced: SourceKind) -> &'static str {
    let k = match (forced, st) {
        (SourceKind::Auto, Some(s)) if s.silent => SourceKind::Auto,
        (SourceKind::Auto, Some(s)) => s.kind,
        (k, _) => k,
    };
    match k {
        SourceKind::Voice => "voice",
        SourceKind::Music => "music",
        SourceKind::Instrument => "instrument",
        SourceKind::Room => "room",
        SourceKind::Auto => "unknown",
    }
}

impl CleanRig {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a feed: a mixer channel id (or [`MASTER`]) and its control handle.
    pub fn add(&self, id: &str, control: Control) {
        let mut f = self.feeds.lock().unwrap_or_else(|e| e.into_inner());
        f.retain(|(i, _)| i != id);
        f.push((id.into(), control));
    }

    /// Drop a feed (its channel was removed).
    pub fn remove(&self, id: &str) {
        let mut f = self.feeds.lock().unwrap_or_else(|e| e.into_inner());
        f.retain(|(i, _)| i != id);
    }

    /// The control of one feed, if it has a clean-up.
    pub fn control(&self, id: &str) -> Option<Control> {
        let f = self.feeds.lock().unwrap_or_else(|e| e.into_inner());
        f.iter().find(|(i, _)| i == id).map(|(_, c)| c.clone())
    }

    fn feed(&self, arg: Option<&Value>) -> Result<Control, PressError> {
        let id = arg
            .and_then(|a| a.get("id"))
            .and_then(Value::as_str)
            .ok_or_else(|| PressError::Refused("needs an object with the feed's id".into()))?;
        self.control(id)
            .ok_or_else(|| PressError::Refused(format!("no clean-up on '{id}'")))
    }
}

impl Surface for CleanRig {
    fn state(&self) -> StateView {
        let feeds = self.feeds.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let items = feeds
            .iter()
            .map(|(id, c)| {
                let s = c.settings();
                let st = c.status();
                let master = id == MASTER;
                let mut ids: Vec<&str> = FEED_FEATURES.to_vec();
                if master {
                    ids.retain(|f| *f != "ducking" && *f != "masking");
                    ids.extend(["limiter", "loudness"]);
                }
                let mut features = serde_json::Map::new();
                for f in ids {
                    let fe = feature(&s, f);
                    let working = st.map_or(0.0, |st| st.working(f));
                    features.insert(
                        f.into(),
                        json!({"on": fe.on, "strength": fe.strength, "working": working}),
                    );
                }
                let mut item = json!({
                    "kind": "cleanup",
                    "channel": id,
                    "source": source_id(st.as_ref(), s.kind),
                    "bypass": s.bypass,
                    "frozen": st.is_some_and(|st| st.frozen),
                    "learn": st.map_or(json!("idle"), |st| json!(st.learn)),
                    "features": features,
                });
                if master {
                    item["loudness"] = json!({
                        "preset": preset_id(s.master.preset),
                        "lufs": s.master.preset.lufs(),
                        "truePeak": s.master.ceiling_dbtp,
                    });
                }
                item
            })
            .collect();
        StateView {
            title: "Clean-up".into(),
            status: format!("{} feeds", feeds.len()),
            live: false,
            controls: vec![],
            options: vec![],
            items,
            preview: None,
        }
    }

    fn press(&mut self, _now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        let known = [
            "cleanup_feature",
            "cleanup_strength",
            "cleanup_bypass",
            "cleanup_learn",
            "cleanup_freeze",
            "cleanup_loudness",
        ];
        if !known.contains(&id) {
            return Err(PressError::Unknown(id.into()));
        }
        let c = self.feed(arg)?;
        let a = arg.expect("feed() checked the arg");
        let master = a.get("id").and_then(Value::as_str) == Some(MASTER);
        // a feed only has the check boxes the panel shows for it
        let has = |f: &str| {
            if master {
                matches!(f, "tone" | "level" | "loudness" | "limiter")
            } else {
                matches!(
                    f,
                    "tone"
                        | "level"
                        | "noise"
                        | "hum"
                        | "gate"
                        | "deess"
                        | "room"
                        | "feedback"
                        | "masking"
                )
            }
        };
        let mut s = c.settings();
        let feature_name = || {
            let f = a.get("feature").and_then(Value::as_str).unwrap_or("");
            if f.is_empty() {
                Err(PressError::Refused("needs a feature".into()))
            } else {
                Ok(f.to_string())
            }
        };
        match id {
            "cleanup_feature" => {
                let f = feature_name()?;
                let fe = feature_mut(&mut s, &f).filter(|_| has(&f)).ok_or_else(|| {
                    PressError::Refused("This feed doesn't have that clean-up".into())
                })?;
                fe.on = a.get("on").and_then(Value::as_bool).unwrap_or(!fe.on);
            }
            "cleanup_strength" => {
                let f = feature_name()?;
                let v = a
                    .get("value")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| PressError::Refused("needs a value from 0 to 1".into()))?;
                let fe = feature_mut(&mut s, &f).filter(|_| has(&f)).ok_or_else(|| {
                    PressError::Refused("This feed doesn't have that clean-up".into())
                })?;
                fe.strength = v.clamp(0.0, 1.0) as f32;
            }
            "cleanup_bypass" => {
                s.bypass = a.get("on").and_then(Value::as_bool).unwrap_or(!s.bypass);
            }
            "cleanup_learn" => {
                c.learn();
                return Ok(());
            }
            "cleanup_freeze" => {
                let now = c.status().is_some_and(|st| st.frozen);
                if !now && c.learn_state() == LearnState::Idle {
                    return Err(PressError::Refused(
                        "Learn first, then freeze what was learned".into(),
                    ));
                }
                c.set_frozen(a.get("on").and_then(Value::as_bool).unwrap_or(!now));
                return Ok(());
            }
            "cleanup_loudness" => {
                s.master.preset = match a.get("preset").and_then(Value::as_str) {
                    Some("broadcast") => LoudnessPreset::Broadcast,
                    Some("web") => LoudnessPreset::Web,
                    Some("web_loud" | "webloud") => LoudnessPreset::WebLoud,
                    Some("podcast") => LoudnessPreset::Podcast,
                    Some("custom") => match a.get("lufs").and_then(Value::as_f64) {
                        Some(v) => LoudnessPreset::Custom(v as f32),
                        None => return Err(PressError::Refused("custom needs lufs".into())),
                    },
                    _ => {
                        return Err(PressError::Refused(
                            "preset is broadcast, web, web_loud, podcast or custom".into(),
                        ))
                    }
                };
                if let Some(tp) = a.get("truePeak").and_then(Value::as_f64) {
                    s.master.ceiling_dbtp = tp as f32;
                }
            }
            _ => unreachable!(),
        }
        c.set_settings(s);
        Ok(())
    }

    fn set_option(&mut self, _now: Micros, id: &str, _value: &Value) -> Result<(), PressError> {
        Err(PressError::Unknown(id.into()))
    }
}
