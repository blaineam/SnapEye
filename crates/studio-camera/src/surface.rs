//! The Studio control surface for cameras: the state and presses `design/STUDIO-UI.md` ("Cameras
//! presses") describes, over any set of [`CameraControl`]s.
//!
//! Presses (`arg` is an object with the camera `id`): `cam_set {control, value | auto}`,
//! `cam_ptz {dir}` (held; auto-stops after [`CameraRig::ptz_timeout_us`] so a lost release cannot
//! leave a camera running), `cam_ptz_stop`, `cam_preset {action: save|recall|delete, name | preset}`,
//! `match_reference {id}`, `match_auto` (one click), `match_run`, `match_lock {on}`, `match_clear`.
//!
//! The host feeds the latest small picture of each camera with [`CameraRig::feed`] and calls
//! [`CameraRig::poll`] a few times a second; polling refreshes readings, stops held moves and steps
//! the colour matches.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use studio_color::matcher::mean_delta_e;
use studio_color::stats::Stats;
use studio_color::Picture;
use studio_core::time::Micros;
use studio_core::ui::{Control as UiControl, PressError, StateView, Surface};

use crate::control::*;
use crate::hwmatch::{HardwareMatch, HwConfig, Outcome, Stage};
use crate::presets::ShotList;

/// Builds a camera back end from a setup form (see `factory::standard`).
pub type Factory =
    Box<dyn FnMut(&Value) -> std::result::Result<crate::factory::NewCamera, String> + Send>;

/// A small picture of a camera, RGBA8. All cameras' pictures must be the same size (the video
/// engine should send something like 160x90) so they can be compared pixel for pixel.
#[derive(Clone)]
pub struct Thumb {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Thumb {
    fn pic(&self) -> Picture<'_> {
        Picture::new(self.width, self.height, &self.rgba)
    }
}

struct Entry {
    id: String,
    name: String,
    kind: &'static str,
    ctrl: Box<dyn CameraControl>,
    caps: Caps,
    readings: BTreeMap<Control, Reading>,
    online: bool,
    ptz_moving_since: Option<Micros>,
    pose: Pose,
    presets: BTreeMap<u8, (String, Option<Pose>)>,
    matcher: Option<HardwareMatch>,
    thumb: Option<Thumb>,
    delta: Option<f32>,
    on_air: bool,
    dashboard: Option<crate::vendor::DashboardPanel>,
}

pub struct CameraRig {
    cams: Vec<Entry>,
    factory: Option<Factory>,
    reference: Option<String>,
    locked: bool,
    running: bool,
    last_poll: Micros,
    pub ptz_timeout_us: Micros,
    pub shots: ShotList,
    cfg: HwConfig,
}

fn dir_vec(dir: &str) -> Option<(f32, f32)> {
    Some(match dir {
        "up" => (0.0, 1.0),
        "down" => (0.0, -1.0),
        "left" => (-1.0, 0.0),
        "right" => (1.0, 0.0),
        "up-left" => (-1.0, 1.0),
        "up-right" => (1.0, 1.0),
        "down-left" => (-1.0, -1.0),
        "down-right" => (1.0, -1.0),
        _ => return None,
    })
}

impl CameraRig {
    pub fn new() -> CameraRig {
        CameraRig {
            cams: vec![],
            factory: None,
            reference: None,
            locked: false,
            running: false,
            last_poll: 0,
            ptz_timeout_us: 4_000_000,
            shots: ShotList::default(),
            cfg: HwConfig::default(),
        }
    }

    /// Add a camera. `kind` is `uvc`, `ip` or `ndi`. Capabilities are probed now.
    pub fn add(
        &mut self,
        id: &str,
        name: &str,
        kind: &'static str,
        mut ctrl: Box<dyn CameraControl>,
    ) {
        let (caps, online) = match ctrl.capabilities() {
            Ok(c) => (c, true),
            Err(_) => (Caps::default(), false),
        };
        let mut e = Entry {
            id: id.into(),
            name: name.into(),
            kind,
            ctrl,
            caps,
            readings: BTreeMap::new(),
            online,
            ptz_moving_since: None,
            pose: Pose::default(),
            presets: BTreeMap::new(),
            matcher: None,
            thumb: None,
            delta: None,
            on_air: false,
            dashboard: None,
        };
        refresh(&mut e);
        self.cams.push(e);
    }

    /// Enable the `cam_add` press.
    pub fn set_factory(
        &mut self,
        f: impl FnMut(&Value) -> std::result::Result<crate::factory::NewCamera, String> + Send + 'static,
    ) {
        self.factory = Some(Box::new(f));
    }

    pub fn remove(&mut self, id: &str) {
        self.cams.retain(|c| c.id != id);
        if self.reference.as_deref() == Some(id) {
            self.reference = None;
        }
    }

    pub fn feed(&mut self, id: &str, t: Thumb) {
        if let Some(c) = self.cams.iter_mut().find(|c| c.id == id) {
            c.thumb = Some(t);
        }
    }

    pub fn set_on_air(&mut self, id: &str, on_air: bool) {
        if let Some(c) = self.cams.iter_mut().find(|c| c.id == id) {
            c.on_air = on_air;
            if let Some(m) = &mut c.matcher {
                m.set_on_air(on_air);
            }
        }
    }

    /// The software grade for each matched camera (identity where there is none yet).
    pub fn grade(&self, id: &str) -> studio_color::Grade {
        self.cams
            .iter()
            .find(|c| c.id == id)
            .and_then(|c| c.matcher.as_ref().map(HardwareMatch::grade))
            .unwrap_or_default()
    }

    /// Recall the shots of a scene (cues bring their scene's camera positions with them).
    /// Returns the cameras that could not be moved, with reasons.
    pub fn recall_scene(&mut self, scene: &str) -> Vec<(String, String)> {
        let list = self.shots.clone();
        let mut cams: Vec<(&str, &mut dyn CameraControl)> = self
            .cams
            .iter_mut()
            .map(|c| (c.id.as_str(), c.ctrl.as_mut() as &mut dyn CameraControl))
            .collect();
        let (rep, _moves) = list.recall_scene(scene, &mut cams);
        rep.failed
    }

    fn entry(&mut self, id: &str) -> std::result::Result<&mut Entry, PressError> {
        self.cams
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or_else(|| PressError::Refused(format!("no camera '{id}'")))
    }

    /// Housekeeping: stop moves whose release was lost, refresh readings, step the matches.
    pub fn poll(&mut self, now: Micros) {
        let dt = if self.last_poll == 0 {
            0.1
        } else {
            (now.saturating_sub(self.last_poll)) as f32 / 1e6
        };
        self.last_poll = now;
        for c in &mut self.cams {
            if let Some(t0) = c.ptz_moving_since {
                if now.saturating_sub(t0) >= self.ptz_timeout_us {
                    let _ = c.ctrl.ptz_stop();
                    c.ptz_moving_since = None;
                }
            }
            if c.ptz_moving_since.is_none() && c.caps.ptz.absolute {
                if let Ok(p) = c.ctrl.ptz_position() {
                    c.pose = p;
                }
            }
        }
        if !self.running {
            return;
        }
        let Some(ref_id) = self.reference.clone() else {
            return;
        };
        let Some(rt) = self
            .cams
            .iter()
            .find(|c| c.id == ref_id)
            .and_then(|c| c.thumb.clone())
        else {
            return;
        };
        let cfg = self.cfg;
        for c in &mut self.cams {
            if c.id == ref_id {
                continue;
            }
            let Some(t) = c.thumb.clone() else { continue };
            let m = c.matcher.get_or_insert_with(|| HardwareMatch::new(cfg));
            if self.locked && !m.is_locked() {
                m.lock();
            }
            if (t.width, t.height) != (rt.width, rt.height) {
                continue;
            }
            let step = m.step(c.ctrl.as_mut(), rt.pic(), t.pic(), now as f32 / 1e6, dt);
            let mut g = t.rgba.clone();
            m.grade().apply_buffer(&mut g);
            match step {
                Ok(Outcome::Adjusted(_)) => refresh_readings(c),
                Ok(_) => {}
                Err(_) => c.online = false,
            }
            c.delta = Some(mean_delta_e(
                rt.pic(),
                Picture::new(t.width, t.height, &g),
                2,
            ));
        }
    }
}

impl Default for CameraRig {
    fn default() -> Self {
        CameraRig::new()
    }
}

fn refresh_readings(e: &mut Entry) {
    let ids: Vec<Control> = e.caps.controls.keys().copied().collect();
    for c in ids {
        match e.ctrl.get(c) {
            Ok(r) => {
                e.readings.insert(c, r);
            }
            Err(CamError::Unsupported(_)) => {}
            Err(CamError::Timeout | CamError::Io(_)) => e.online = false,
            Err(_) => {}
        }
    }
}

fn refresh(e: &mut Entry) {
    if e.online {
        refresh_readings(e);
        if e.caps.ptz.absolute {
            if let Ok(p) = e.ctrl.ptz_position() {
                e.pose = p;
            }
        }
    }
}

fn unit(c: Control) -> &'static str {
    match c {
        Control::WhiteBalance => "K",
        _ => "",
    }
}

fn camera_item(e: &Entry, reference: Option<&str>, locked: bool, running: bool) -> Value {
    let mut controls = serde_json::Map::new();
    for (c, cap) in &e.caps.controls {
        let r = e.readings.get(c).copied().unwrap_or(Reading {
            value: cap.range.default,
            auto: false,
        });
        controls.insert(
            c.id().into(),
            json!({
                "label": c.label(), "min": cap.range.min, "max": cap.range.max,
                "step": if cap.range.step > 0.0 { json!(cap.range.step) } else { json!((cap.range.max - cap.range.min) / 100.0) },
                "value": r.value, "auto": if cap.auto { json!(r.auto) } else { Value::Null }, "unit": unit(*c),
            }),
        );
    }
    let ptz = if e.caps.ptz.pan_tilt || e.caps.ptz.zoom {
        json!({"pan": e.pose.pan, "tilt": e.pose.tilt, "moving": e.ptz_moving_since.is_some()})
    } else {
        Value::Null
    };
    let presets: Vec<Value> = e
        .presets
        .iter()
        .map(|(k, (n, _))| json!({"id": k.to_string(), "name": n}))
        .collect();
    let (shown, scope) = match &e.thumb {
        Some(t) => {
            let mut px = t.rgba.clone();
            if let Some(m) = &e.matcher {
                m.grade().apply_buffer(&mut px);
            }
            let s = Stats::of(Picture::new(t.width, t.height, &px), 2);
            let l = s.mean_luma();
            let m = s.mean_lin;
            let mut bins = [0u32; 16];
            for (i, c) in s.luma_hist.iter().enumerate() {
                bins[i / 16] += c;
            }
            let total: u32 = bins.iter().sum::<u32>().max(1);
            let rgb = |k: usize| (studio_color::space::linear_to_srgb(m[k]) * 255.0).round();
            (
                json!({"luma": (studio_color::space::linear_to_srgb(l) * 100.0).round(), "warm": ((m[0] - m[2]) * 100.0).round(), "sat": (s.mean_chroma * 400.0).round().min(100.0)}),
                json!({"luma": bins.iter().map(|b| (*b as f32 / total as f32 * 100.0).round()).collect::<Vec<_>>(), "rgb": [rgb(0), rgb(1), rgb(2)]}),
            )
        }
        None => (Value::Null, Value::Null),
    };
    let match_state = if reference == Some(e.id.as_str()) {
        "reference"
    } else {
        match (&e.matcher, e.delta) {
            (Some(m), Some(d)) if running || locked => {
                let _ = m;
                if d < 2.5 {
                    "matched"
                } else {
                    "drifted"
                }
            }
            (Some(_), Some(d)) if d < 2.5 => "matched",
            (Some(_), Some(_)) => "drifted",
            _ => "unmatched",
        }
    };
    json!({
        "kind": "camera", "id": e.id, "name": e.name, "type": e.kind, "online": e.online,
        "health": {"latencyMs": 0, "fps": 0, "level": if e.online { "good" } else { "offline" }},
        "controls": controls, "ptz": ptz, "presets": presets, "shown": shown, "scope": scope,
        "matchState": match_state, "delta": e.delta,
        "dashboard": e.dashboard.as_ref().map(|d| json!({"url": d.url, "title": d.title, "embeddable": d.embeddable})),
    })
}

fn obj(arg: Option<&Value>) -> std::result::Result<&Value, PressError> {
    arg.ok_or_else(|| PressError::Refused("this press needs an argument".into()))
}

fn cam_id(a: &Value) -> std::result::Result<&str, PressError> {
    a.get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| PressError::Refused("which camera? (id)".into()))
}

fn err(e: CamError) -> PressError {
    PressError::Refused(e.to_string())
}

impl Surface for CameraRig {
    fn state(&self) -> StateView {
        let mut items: Vec<Value> = self
            .cams
            .iter()
            .map(|c| camera_item(c, self.reference.as_deref(), self.locked, self.running))
            .collect();
        items.push(json!({"kind": "match", "reference": self.reference, "locked": self.locked}));
        let matching = self.cams.iter().filter(|c| c.matcher.is_some()).count();
        StateView {
            title: "Cameras".into(),
            status: match (&self.reference, self.running) {
                (None, _) => "No reference camera".into(),
                (Some(r), false) => format!("Reference: {r}"),
                (Some(r), true) => format!("Matching {matching} to {r}"),
            },
            live: false,
            controls: vec![
                UiControl::new("match_auto", "Match cameras")
                    .primary()
                    .disabled(self.cams.len() < 2),
                UiControl::new("match_run", "Match to reference")
                    .disabled(self.reference.is_none()),
                UiControl::new("match_lock", "Lock").active(self.locked),
                UiControl::new("match_clear", "Clear"),
            ],
            options: vec![],
            items,
            preview: None,
        }
    }

    fn press(
        &mut self,
        now: Micros,
        id: &str,
        arg: Option<&Value>,
    ) -> std::result::Result<(), PressError> {
        match id {
            "cam_set" => {
                let a = obj(arg)?;
                let e = self.entry(cam_id(a)?)?;
                let c = a
                    .get("control")
                    .and_then(Value::as_str)
                    .and_then(Control::from_id)
                    .ok_or_else(|| PressError::Refused("which control?".into()))?;
                if !e.caps.supports(c) {
                    return Err(PressError::Refused(format!(
                        "{} has no {} control",
                        e.name,
                        c.label().to_lowercase()
                    )));
                }
                if let Some(auto) = a.get("auto").and_then(Value::as_bool) {
                    e.ctrl.set_auto(c, auto).map_err(err)?;
                } else if let Some(v) = a.get("value").and_then(Value::as_f64) {
                    e.ctrl.set(c, v as f32).map_err(err)?;
                } else {
                    return Err(PressError::Refused("give a value or auto".into()));
                }
                if let Ok(r) = e.ctrl.get(c) {
                    e.readings.insert(c, r);
                }
                Ok(())
            }
            "cam_add" => {
                let a = obj(arg)?;
                let make = self
                    .factory
                    .as_mut()
                    .ok_or_else(|| PressError::Refused("adding cameras is not set up".into()))?;
                let nc = make(a).map_err(PressError::Refused)?;
                let id = a
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map_or_else(
                        || {
                            let base = a
                                .get("address")
                                .or_else(|| a.get("device"))
                                .and_then(Value::as_str)
                                .unwrap_or("camera");
                            format!(
                                "{}:{base}",
                                a.get("type").and_then(Value::as_str).unwrap_or("cam")
                            )
                        },
                        str::to_string,
                    );
                if self.cams.iter().any(|c| c.id == id) {
                    return Err(PressError::Refused(format!("'{id}' is already added")));
                }
                self.add(&id, &nc.name, nc.kind, nc.ctrl);
                if let Some(e) = self.cams.iter_mut().find(|c| c.id == id) {
                    e.dashboard = nc.dashboard;
                }
                Ok(())
            }
            "cam_remove" => {
                let id = cam_id(obj(arg)?)?.to_string();
                self.entry(&id)?;
                self.remove(&id);
                Ok(())
            }
            "cam_ptz" => {
                let a = obj(arg)?;
                let e = self.entry(cam_id(a)?)?;
                let dir = a.get("dir").and_then(Value::as_str).unwrap_or("");
                if dir == "home" {
                    e.ctrl
                        .ptz_goto(Pose {
                            pan: 0.0,
                            tilt: 0.0,
                            zoom: e.pose.zoom,
                        })
                        .map_err(err)?;
                    return Ok(());
                }
                if let Some(z) = a.get("zoom").and_then(Value::as_f64) {
                    e.ctrl
                        .ptz_velocity(0.0, 0.0, (z as f32).clamp(-1.0, 1.0))
                        .map_err(err)?;
                } else {
                    let (p, t) = dir_vec(dir).ok_or_else(|| {
                        PressError::Refused(format!("'{dir}' is not a direction"))
                    })?;
                    // Held moves go at a gentle speed; the pad's own speed (0..1) scales it.
                    let sp = a.get("speed").and_then(Value::as_f64).unwrap_or(0.5) as f32;
                    e.ctrl.ptz_velocity(p * sp, t * sp, 0.0).map_err(err)?;
                }
                e.ptz_moving_since = Some(now);
                Ok(())
            }
            "cam_ptz_stop" => {
                let e = self.entry(cam_id(obj(arg)?)?)?;
                e.ctrl.ptz_stop().map_err(err)?;
                e.ptz_moving_since = None;
                Ok(())
            }
            "cam_preset" => {
                let a = obj(arg)?;
                let e = self.entry(cam_id(a)?)?;
                let action = a.get("action").and_then(Value::as_str).unwrap_or("");
                match action {
                    "save" => {
                        let slot = (0..=255u8)
                            .find(|s| !e.presets.contains_key(s))
                            .ok_or_else(|| PressError::Refused("no free preset".into()))?;
                        let name = a
                            .get("name")
                            .and_then(Value::as_str)
                            .map_or_else(|| format!("Preset {}", slot + 1), str::to_string);
                        let pose = e.ctrl.ptz_position().ok();
                        if e.caps.ptz.presets > 0 && slot < e.caps.ptz.presets {
                            e.ctrl.preset_store(slot).map_err(err)?;
                        } else if pose.is_none() {
                            return Err(PressError::Refused(format!(
                                "{} cannot remember positions",
                                e.name
                            )));
                        }
                        e.presets.insert(slot, (name, pose));
                        Ok(())
                    }
                    "recall" | "delete" => {
                        let slot: u8 = a
                            .get("preset")
                            .and_then(|v| {
                                v.as_str()
                                    .and_then(|s| s.parse().ok())
                                    .or_else(|| v.as_u64().map(|n| n as u8))
                            })
                            .ok_or_else(|| PressError::Refused("which preset?".into()))?;
                        if action == "delete" {
                            e.presets.remove(&slot);
                            return Ok(());
                        }
                        let (_, pose) = e
                            .presets
                            .get(&slot)
                            .cloned()
                            .ok_or_else(|| PressError::Refused("no such preset".into()))?;
                        if e.caps.ptz.presets > 0 && slot < e.caps.ptz.presets {
                            e.ctrl.preset_recall(slot).map_err(err)?;
                        } else if let Some(p) = pose {
                            e.ctrl.ptz_goto(p).map_err(err)?;
                        }
                        Ok(())
                    }
                    other => Err(PressError::Refused(format!(
                        "'{other}' is not a preset action"
                    ))),
                }
            }
            "match_reference" => {
                let a = obj(arg)?;
                let id = cam_id(a)?.to_string();
                self.entry(&id)?;
                self.reference = Some(id);
                // Existing matches start over against the new reference.
                for c in &mut self.cams {
                    c.matcher = None;
                    c.delta = None;
                }
                Ok(())
            }
            "match_auto" => {
                // One click: keep the chosen reference, else the camera on air, else the first one.
                if self.cams.len() < 2 {
                    return Err(PressError::Refused("add a second camera to match".into()));
                }
                if self.reference.is_none() {
                    let pick = self
                        .cams
                        .iter()
                        .find(|c| c.on_air)
                        .unwrap_or(&self.cams[0])
                        .id
                        .clone();
                    self.reference = Some(pick);
                }
                self.running = true;
                Ok(())
            }
            "match_run" => {
                if self.reference.is_none() {
                    return Err(PressError::Refused("pick a reference camera first".into()));
                }
                self.running = true;
                Ok(())
            }
            "match_lock" => {
                let on = arg
                    .and_then(|a| a.get("on"))
                    .and_then(Value::as_bool)
                    .unwrap_or(!self.locked);
                self.locked = on;
                for c in &mut self.cams {
                    if let Some(m) = &mut c.matcher {
                        if on {
                            m.lock();
                        } else {
                            m.unlock();
                        }
                    }
                }
                Ok(())
            }
            "match_clear" => {
                self.running = false;
                self.locked = false;
                for c in &mut self.cams {
                    if let Some(m) = &mut c.matcher {
                        let _ = m.release(c.ctrl.as_mut());
                    }
                    c.matcher = None;
                    c.delta = None;
                }
                Ok(())
            }
            other => Err(PressError::Unknown(other.into())),
        }
    }

    fn set_option(
        &mut self,
        _now: Micros,
        id: &str,
        _value: &Value,
    ) -> std::result::Result<(), PressError> {
        Err(PressError::Unknown(id.into()))
    }
}

/// Is the camera's match finished (software stage) or held?
pub fn match_stage(rig: &CameraRig, id: &str) -> Option<Stage> {
    rig.cams
        .iter()
        .find(|c| c.id == id)
        .and_then(|c| c.matcher.as_ref().map(HardwareMatch::stage))
}
