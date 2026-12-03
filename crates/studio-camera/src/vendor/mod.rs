//! Vendor HTTP APIs as data: a [`Profile`] (JSON) says which requests read and set each control
//! and drive PTZ for one brand; [`HttpCamera`] runs any profile against a camera and implements
//! [`CameraControl`]. Adding a brand is a profile file plus a test (see `sim`).
//!
//! The built-in profiles (Axis VAPIX, Reolink, Dahua/Amcrest CGI, Hikvision ISAPI, PTZOptics) were
//! written from each vendor's public documentation as we understood it, never from SDK code, and
//! have only been tried against the simulators in this crate, not against real cameras. Camera
//! models and firmware differ; capability discovery reads each control from the camera first and
//! hides what it does not answer.

pub mod sim;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::control::*;
use crate::http::{Client, Http, HttpRequest, HttpResponse};
use crate::onvif::xml;

fn get() -> String {
    "GET".into()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Req {
    #[serde(default = "get")]
    pub method: String,
    /// Path and query, with `{name}` placeholders.
    pub path: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub content_type: Option<String>,
}

/// How to pull a value out of a reply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Parse {
    /// A `key=value` line whose key is exactly `key`.
    Kv { key: String },
    /// A dotted path into JSON; numbers index arrays (`0.value.Image.bright`).
    Json { path: String },
    /// The text of the first element with this local name.
    Xml { element: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Action {
    pub req: Req,
    pub parse: Parse,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControlDef {
    /// One of [`Control::id`].
    pub control: String,
    pub min: f32,
    pub max: f32,
    #[serde(default = "one")]
    pub step: f32,
    pub default: f32,
    /// Reading the current value (also how a camera shows it has the control).
    pub get: Action,
    pub set: Req,
}

fn one() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VelocityMode {
    /// One or two requests carrying numeric `{pan}`, `{tilt}`, `{zoom}` in `-max..max`.
    Vector,
    /// A request per direction.
    Direction,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PtzDef {
    /// Answers if the camera really has PTZ; absent means "assume it does".
    #[serde(default)]
    pub probe: Option<Action>,
    pub mode: VelocityMode,
    /// Largest value of `{pan}` / `{tilt}` / `{zoom}` (vector) or the speed (direction).
    pub speed_max: f32,
    /// Vector mode: requests sent for a move (all of them, in order).
    #[serde(default)]
    pub vector: Vec<Req>,
    /// Direction mode: `up down left right up-left up-right down-left down-right zoom-in zoom-out`.
    #[serde(default)]
    pub directions: BTreeMap<String, Req>,
    pub stop: Vec<Req>,
    #[serde(default)]
    pub absolute: Option<Req>,
    /// Native ranges the normalised pan, tilt (-1..1) and zoom (0..1) map onto.
    #[serde(default)]
    pub pan_range: Option<[f32; 2]>,
    #[serde(default)]
    pub tilt_range: Option<[f32; 2]>,
    #[serde(default)]
    pub zoom_range: Option<[f32; 2]>,
    #[serde(default)]
    pub position: Option<PositionDef>,
    #[serde(default)]
    pub preset_store: Option<Req>,
    #[serde(default)]
    pub preset_recall: Option<Req>,
    #[serde(default)]
    pub presets: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PositionDef {
    pub req: Req,
    pub pan: Parse,
    pub tilt: Parse,
    pub zoom: Parse,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Login {
    pub req: Req,
    pub token: Parse,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Detect {
    pub req: Req,
    /// A substring the reply has when this is the brand.
    pub expect: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub detect: Option<Detect>,
    /// Token sign-in (Reolink). Basic and Digest are negotiated from the camera's challenge.
    #[serde(default)]
    pub login: Option<Login>,
    /// A reply containing this means success (e.g. Dahua's `OK`).
    #[serde(default)]
    pub ok_contains: Option<String>,
    /// A reply containing this means the camera refused.
    #[serde(default)]
    pub error_contains: Option<String>,
    #[serde(default)]
    pub controls: Vec<ControlDef>,
    #[serde(default)]
    pub ptz: Option<PtzDef>,
    /// The camera's own dashboard, relative to its address.
    #[serde(default = "root")]
    pub dashboard: String,
    /// Where public documentation for this API is (for people checking the profile).
    #[serde(default)]
    pub docs: String,
}

fn root() -> String {
    "/".into()
}

impl Profile {
    pub fn from_json(s: &str) -> std::result::Result<Profile, String> {
        let p: Profile = serde_json::from_str(s).map_err(|e| e.to_string())?;
        p.check()?;
        Ok(p)
    }

    /// Reject a profile that cannot work: unknown control ids, impossible ranges, a PTZ mode with
    /// nothing to send.
    pub fn check(&self) -> std::result::Result<(), String> {
        for c in &self.controls {
            Control::from_id(&c.control)
                .ok_or_else(|| format!("{}: unknown control '{}'", self.id, c.control))?;
            if c.min >= c.max || !(c.min..=c.max).contains(&c.default) {
                return Err(format!("{}: {} has a bad range", self.id, c.control));
            }
            if !c.set.path.contains("{value}")
                && !c.set.body.as_deref().unwrap_or("").contains("{value}")
            {
                return Err(format!(
                    "{}: {} set request never uses {{value}}",
                    self.id, c.control
                ));
            }
        }
        if let Some(p) = &self.ptz {
            match p.mode {
                VelocityMode::Vector if p.vector.is_empty() => {
                    return Err(format!("{}: vector PTZ with no requests", self.id))
                }
                VelocityMode::Direction if p.directions.is_empty() => {
                    return Err(format!("{}: direction PTZ with no directions", self.id))
                }
                _ => {}
            }
            if p.stop.is_empty() || p.speed_max <= 0.0 {
                return Err(format!("{}: PTZ needs a stop and a speed", self.id));
            }
        }
        Ok(())
    }
}

/// The profiles that ship with SnapEye.
pub fn builtin() -> Vec<Profile> {
    [
        include_str!("profiles/axis.json"),
        include_str!("profiles/reolink.json"),
        include_str!("profiles/dahua.json"),
        include_str!("profiles/hikvision.json"),
        include_str!("profiles/ptzoptics.json"),
    ]
    .iter()
    .map(|s| Profile::from_json(s).expect("a built-in profile is valid"))
    .collect()
}

// ---- running a profile ----

fn num(v: f32) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v:.3}")
    }
}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn render(t: &str, vars: &BTreeMap<&str, String>) -> Result<String> {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('}') else {
            out.push_str(&rest[i..]);
            rest = "";
            break;
        };
        let name = &rest[i + 1..i + j];
        // Braces that are not placeholders (JSON bodies) pass through.
        if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !name.is_empty() {
            match vars.get(name) {
                Some(v) => out.push_str(v),
                None => {
                    return Err(CamError::Protocol(format!(
                        "the profile uses {{{name}}} but nothing supplies it"
                    )))
                }
            }
            rest = &rest[i + j + 1..];
        } else {
            // Not a placeholder (a JSON or XML brace): keep it and look further on.
            out.push('{');
            rest = &rest[i + 1..];
        }
    }
    out.push_str(rest);
    Ok(out)
}

fn extract(p: &Parse, body: &str) -> Option<String> {
    match p {
        Parse::Kv { key } => body.lines().find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim() == key).then(|| v.trim().to_string())
        }),
        Parse::Json { path } => {
            let mut v: Value = serde_json::from_str(body).ok()?;
            for seg in path.split('.') {
                v = match seg.parse::<usize>() {
                    Ok(i) if v.is_array() => v.get_mut(i)?.take(),
                    _ => v.get_mut(seg)?.take(),
                };
            }
            Some(match v {
                Value::String(s) => s,
                Value::Null => return None,
                other => other.to_string(),
            })
        }
        Parse::Xml { element } => xml::parse(body)
            .ok()?
            .find(element)
            .map(|n| n.text.trim().to_string())
            .or_else(|| {
                let r = xml::parse(body).ok()?;
                (r.name == *element).then(|| r.text.trim().to_string())
            }),
    }
}

pub struct HttpCamera<T: Http> {
    client: Client<T>,
    base: String,
    pub profile: Profile,
    token: Option<String>,
    caps: Option<Caps>,
    last_dir: Option<String>,
}

impl<T: Http> HttpCamera<T> {
    /// `base` is `http://host[:port]` (no trailing slash).
    pub fn new(client: Client<T>, base: &str, profile: Profile) -> Self {
        HttpCamera {
            client,
            base: base.trim_end_matches('/').to_string(),
            profile,
            token: None,
            caps: None,
            last_dir: None,
        }
    }

    pub fn dashboard_url(&self) -> String {
        format!("{}{}", self.base, self.profile.dashboard)
    }

    fn vars(&self) -> BTreeMap<&'static str, String> {
        let mut v = BTreeMap::new();
        v.insert("channel", "0".to_string());
        if let Some(c) = self.client.credentials() {
            v.insert("user", json_escape(&c.user));
            v.insert("password", json_escape(&c.password));
        }
        if let Some(t) = &self.token {
            v.insert("token", t.clone());
        }
        v
    }

    fn check_reply(&self, r: &HttpResponse) -> Result<()> {
        if r.status == 401 || r.status == 403 {
            return Err(CamError::Unauthorized);
        }
        if !(200..300).contains(&r.status) {
            return Err(CamError::Rejected(format!(
                "the camera answered HTTP {}",
                r.status
            )));
        }
        if let Some(e) = &self.profile.error_contains {
            if r.body.contains(e.as_str()) {
                return Err(CamError::Rejected(
                    r.body.trim().chars().take(120).collect(),
                ));
            }
        }
        if let Some(ok) = &self.profile.ok_contains {
            if !r.body.contains(ok.as_str()) {
                return Err(CamError::Rejected(
                    r.body.trim().chars().take(120).collect(),
                ));
            }
        }
        Ok(())
    }

    fn call(
        &mut self,
        req: &Req,
        extra: &[(&'static str, String)],
        checked: bool,
    ) -> Result<HttpResponse> {
        self.ensure_login()?;
        let mut vars = self.vars();
        for (k, v) in extra {
            vars.insert(k, v.clone());
        }
        let path = render(&req.path, &vars)?;
        let r = HttpRequest {
            method: req.method.clone(),
            url: format!("{}{}", self.base, path),
            headers: vec![],
            body: match &req.body {
                Some(b) => Some((
                    req.content_type
                        .clone()
                        .unwrap_or_else(|| "application/json".into()),
                    render(b, &vars)?,
                )),
                None => None,
            },
        };
        let resp = self.client.request(&r)?;
        if checked {
            self.check_reply(&resp)?;
        } else if resp.status == 401 {
            return Err(CamError::Unauthorized);
        }
        Ok(resp)
    }

    fn ensure_login(&mut self) -> Result<()> {
        let Some(login) = self.profile.login.clone() else {
            return Ok(());
        };
        if self.token.is_some() {
            return Ok(());
        }
        let mut vars = self.vars();
        vars.remove("token");
        let r = HttpRequest {
            method: login.req.method.clone(),
            url: format!("{}{}", self.base, render(&login.req.path, &vars)?),
            headers: vec![],
            body: match &login.req.body {
                Some(b) => Some((
                    login
                        .req
                        .content_type
                        .clone()
                        .unwrap_or_else(|| "application/json".into()),
                    render(b, &vars)?,
                )),
                None => None,
            },
        };
        let resp = self.client.request(&r)?;
        if !(200..300).contains(&resp.status) {
            return Err(CamError::Rejected(format!(
                "the camera answered HTTP {} to sign-in",
                resp.status
            )));
        }
        match extract(&login.token, &resp.body) {
            Some(t) if !t.is_empty() => {
                self.token = Some(t);
                Ok(())
            }
            _ => Err(CamError::Unauthorized),
        }
    }

    fn read(&mut self, a: &Action) -> Result<f32> {
        let r = self.call(&a.req, &[], false)?;
        if !(200..300).contains(&r.status) {
            return Err(CamError::Rejected(format!("HTTP {}", r.status)));
        }
        extract(&a.parse, &r.body)
            .and_then(|s| s.trim().parse::<f32>().ok())
            .ok_or_else(|| CamError::Protocol("the reply has no such value".into()))
    }

    fn def(&self, c: Control) -> Option<ControlDef> {
        self.profile
            .controls
            .iter()
            .find(|d| d.control == c.id())
            .cloned()
    }

    /// Drop the sign-in token (after the camera forgot it).
    pub fn forget_login(&mut self) {
        self.token = None;
    }
}

fn lerp(t: f32, r: [f32; 2]) -> f32 {
    r[0] + t * (r[1] - r[0])
}

fn unlerp(v: f32, r: [f32; 2]) -> f32 {
    if r[1] > r[0] {
        (v - r[0]) / (r[1] - r[0])
    } else {
        0.0
    }
}

fn dir_name(pan: f32, tilt: f32) -> Option<&'static str> {
    let (dx, dy) = (
        (pan.abs() > 0.05) as i8 * pan.signum() as i8,
        (tilt.abs() > 0.05) as i8 * tilt.signum() as i8,
    );
    Some(match (dx, dy) {
        (0, 0) => return None,
        (0, 1) => "up",
        (0, -1) => "down",
        (-1, 0) => "left",
        (1, 0) => "right",
        (-1, 1) => "up-left",
        (1, 1) => "up-right",
        (-1, -1) => "down-left",
        _ => "down-right",
    })
}

impl<T: Http> CameraControl for HttpCamera<T> {
    fn name(&self) -> String {
        format!("{} at {}", self.profile.name, self.base)
    }

    fn capabilities(&mut self) -> Result<Caps> {
        if let Some(c) = &self.caps {
            return Ok(c.clone());
        }
        let mut caps = Caps::default();
        for d in self.profile.controls.clone() {
            let Some(c) = Control::from_id(&d.control) else {
                continue;
            };
            match self.read(&d.get) {
                Ok(_) => {
                    caps.controls.insert(
                        c,
                        Capability {
                            range: Range {
                                min: d.min,
                                max: d.max,
                                step: d.step,
                                default: d.default,
                            },
                            auto: false,
                        },
                    );
                }
                // This model does not have it: hide the control.
                Err(CamError::Rejected(_) | CamError::Protocol(_)) => {}
                Err(e) => return Err(e),
            }
        }
        if let Some(p) = self.profile.ptz.clone() {
            let has = match &p.probe {
                Some(a) => match self.read_any(a) {
                    Ok(()) => true,
                    Err(CamError::Rejected(_) | CamError::Protocol(_)) => false,
                    Err(e) => return Err(e),
                },
                None => true,
            };
            if has {
                caps.ptz = PtzCaps {
                    pan_tilt: true,
                    zoom: true,
                    velocity: true,
                    absolute: p.absolute.is_some(),
                    presets: if p.preset_recall.is_some() {
                        p.presets
                    } else {
                        0
                    },
                };
            }
        }
        self.caps = Some(caps.clone());
        Ok(caps)
    }

    fn get(&mut self, c: Control) -> Result<Reading> {
        let d = self.def(c).ok_or(CamError::Unsupported(c.label()))?;
        Ok(Reading {
            value: self.read(&d.get)?,
            auto: false,
        })
    }

    fn set(&mut self, c: Control, value: f32) -> Result<()> {
        let d = self.def(c).ok_or(CamError::Unsupported(c.label()))?;
        if !(d.min..=d.max).contains(&value) {
            return Err(CamError::OutOfRange {
                what: c.label(),
                min: d.min,
                max: d.max,
                got: value,
            });
        }
        let r = Range {
            min: d.min,
            max: d.max,
            step: d.step,
            default: d.default,
        };
        self.call(&d.set, &[("value", num(r.snap(value)))], true)
            .map(|_| ())
    }

    fn ptz_velocity(&mut self, pan: f32, tilt: f32, zoom: f32) -> Result<()> {
        let p = self
            .profile
            .ptz
            .clone()
            .ok_or(CamError::Unsupported("pan/tilt/zoom speed"))?;
        let (pan, tilt, zoom) = (
            pan.clamp(-1.0, 1.0),
            tilt.clamp(-1.0, 1.0),
            zoom.clamp(-1.0, 1.0),
        );
        if pan == 0.0 && tilt == 0.0 && zoom == 0.0 {
            return self.ptz_stop_all(&p);
        }
        match p.mode {
            VelocityMode::Vector => {
                let extra = [
                    ("pan", num((pan * p.speed_max).round())),
                    ("tilt", num((tilt * p.speed_max).round())),
                    ("zoom", num((zoom * p.speed_max).round())),
                ];
                for r in &p.vector {
                    self.call(r, &extra, true)?;
                }
                Ok(())
            }
            VelocityMode::Direction => {
                let sp = |v: f32| num((v.abs() * p.speed_max).round().max(1.0));
                if let Some(d) = dir_name(pan, tilt) {
                    let r = p
                        .directions
                        .get(d)
                        .ok_or(CamError::Unsupported("that direction"))?;
                    let extra = [
                        ("pan_speed", sp(pan)),
                        ("tilt_speed", sp(tilt)),
                        ("speed", sp(pan.abs().max(tilt.abs()))),
                    ];
                    self.call(r, &extra, true)?;
                    self.last_dir = Some(d.to_string());
                }
                if zoom.abs() > 0.05 {
                    let r = p
                        .directions
                        .get(if zoom > 0.0 { "zoom-in" } else { "zoom-out" })
                        .ok_or(CamError::Unsupported("zoom speed"))?;
                    self.call(
                        r,
                        &[
                            ("speed", sp(zoom)),
                            ("pan_speed", sp(zoom)),
                            ("tilt_speed", sp(zoom)),
                        ],
                        true,
                    )?;
                }
                Ok(())
            }
        }
    }

    fn ptz_stop(&mut self) -> Result<()> {
        let p = self
            .profile
            .ptz
            .clone()
            .ok_or(CamError::Unsupported("pan/tilt/zoom speed"))?;
        self.ptz_stop_all(&p)
    }

    fn ptz_goto(&mut self, pose: Pose) -> Result<()> {
        let p = self
            .profile
            .ptz
            .clone()
            .ok_or(CamError::Unsupported("pan/tilt/zoom position"))?;
        let req = p
            .absolute
            .clone()
            .ok_or(CamError::Unsupported("pan/tilt/zoom position"))?;
        let (pr, tr, zr) = (
            p.pan_range.unwrap_or([-1.0, 1.0]),
            p.tilt_range.unwrap_or([-1.0, 1.0]),
            p.zoom_range.unwrap_or([0.0, 1.0]),
        );
        let extra = [
            (
                "pan",
                num(lerp((pose.pan.clamp(-1.0, 1.0) + 1.0) / 2.0, pr).round()),
            ),
            (
                "tilt",
                num(lerp((pose.tilt.clamp(-1.0, 1.0) + 1.0) / 2.0, tr).round()),
            ),
            ("zoom", num(lerp(pose.zoom.clamp(0.0, 1.0), zr).round())),
        ];
        self.call(&req, &extra, true).map(|_| ())
    }

    fn ptz_position(&mut self) -> Result<Pose> {
        let p = self
            .profile
            .ptz
            .clone()
            .ok_or(CamError::Unsupported("pan/tilt/zoom position"))?;
        let pos = p
            .position
            .clone()
            .ok_or(CamError::Unsupported("pan/tilt/zoom position"))?;
        let r = self.call(&pos.req, &[], false)?;
        if !(200..300).contains(&r.status) {
            return Err(CamError::Rejected(format!("HTTP {}", r.status)));
        }
        let v = |pr: &Parse| {
            extract(pr, &r.body)
                .and_then(|s| s.trim().parse::<f32>().ok())
                .ok_or_else(|| CamError::Protocol("the position reply is missing a value".into()))
        };
        let (pr, tr, zr) = (
            p.pan_range.unwrap_or([-1.0, 1.0]),
            p.tilt_range.unwrap_or([-1.0, 1.0]),
            p.zoom_range.unwrap_or([0.0, 1.0]),
        );
        Ok(Pose {
            pan: unlerp(v(&pos.pan)?, pr) * 2.0 - 1.0,
            tilt: unlerp(v(&pos.tilt)?, tr) * 2.0 - 1.0,
            zoom: unlerp(v(&pos.zoom)?, zr),
        })
    }

    fn preset_store(&mut self, slot: u8) -> Result<()> {
        let p = self
            .profile
            .ptz
            .clone()
            .ok_or(CamError::Unsupported("presets"))?;
        let r = p.preset_store.ok_or(CamError::Unsupported("presets"))?;
        if p.presets > 0 && slot >= p.presets {
            return Err(CamError::OutOfRange {
                what: "preset",
                min: 0.0,
                max: f32::from(p.presets - 1),
                got: f32::from(slot),
            });
        }
        self.call(
            &r,
            &[
                ("slot", slot.to_string()),
                ("slot1", (u16::from(slot) + 1).to_string()),
            ],
            true,
        )
        .map(|_| ())
    }

    fn preset_recall(&mut self, slot: u8) -> Result<()> {
        let p = self
            .profile
            .ptz
            .clone()
            .ok_or(CamError::Unsupported("presets"))?;
        let r = p.preset_recall.ok_or(CamError::Unsupported("presets"))?;
        if p.presets > 0 && slot >= p.presets {
            return Err(CamError::OutOfRange {
                what: "preset",
                min: 0.0,
                max: f32::from(p.presets - 1),
                got: f32::from(slot),
            });
        }
        self.call(
            &r,
            &[
                ("slot", slot.to_string()),
                ("slot1", (u16::from(slot) + 1).to_string()),
            ],
            true,
        )
        .map(|_| ())
    }
}

impl<T: Http> HttpCamera<T> {
    /// The probe answered and has the value it should (a 200 that says "not supported" does not).
    fn read_any(&mut self, a: &Action) -> Result<()> {
        let r = self.call(&a.req, &[], false)?;
        if !(200..300).contains(&r.status) {
            return Err(CamError::Rejected(format!("HTTP {}", r.status)));
        }
        extract(&a.parse, &r.body)
            .map(|_| ())
            .ok_or_else(|| CamError::Protocol("the camera does not answer that".into()))
    }

    fn ptz_stop_all(&mut self, p: &PtzDef) -> Result<()> {
        let extra = [
            ("pan", "0".to_string()),
            ("tilt", "0".to_string()),
            ("zoom", "0".to_string()),
            ("speed", "0".to_string()),
            ("pan_speed", "0".to_string()),
            ("tilt_speed", "0".to_string()),
        ];
        for r in &p.stop {
            self.call(r, &extra, true)?;
        }
        self.last_dir = None;
        Ok(())
    }
}

// ---- finding the brand, and the dashboard fallback ----

/// Which profile a camera at `base` answers to, by each profile's detect request. The first that
/// matches wins; `None` if none does (use ONVIF, or just the dashboard).
pub fn detect<T: Http>(
    client: &mut Client<T>,
    base: &str,
    profiles: &[Profile],
) -> Result<Option<Profile>> {
    let base = base.trim_end_matches('/');
    for p in profiles {
        let Some(d) = &p.detect else { continue };
        let mut vars = BTreeMap::new();
        vars.insert("channel", "0".to_string());
        let url = format!("{base}{}", render(&d.req.path, &vars)?);
        let req = HttpRequest {
            method: d.req.method.clone(),
            url,
            headers: vec![],
            body: None,
        };
        match client.request(&req) {
            Ok(r) if (200..300).contains(&r.status) && r.body.contains(d.expect.as_str()) => {
                return Ok(Some(p.clone()))
            }
            Ok(_)
            | Err(
                CamError::Rejected(_) | CamError::Protocol(_) | CamError::Timeout | CamError::Io(_),
            ) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

/// What the UI needs to open a camera's own dashboard when Studio does not model a setting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DashboardPanel {
    pub url: String,
    pub title: String,
    /// `Some(false)` when the camera forbids being shown inside another page (open it in a
    /// browser window instead); `None` when unknown.
    pub embeddable: Option<bool>,
    /// Name of the credential-store account to hand over, never the secret.
    pub credential_account: Option<String>,
}

/// Look at the dashboard's headers to see whether it may be embedded.
pub fn dashboard_panel<T: Http>(
    client: &mut Client<T>,
    base: &str,
    path: &str,
    title: &str,
    credential_account: Option<&str>,
) -> DashboardPanel {
    let url = format!("{}{}", base.trim_end_matches('/'), path);
    let embeddable = client.request(&HttpRequest::get(&url)).ok().map(|r| {
        let xfo = r
            .header("x-frame-options")
            .unwrap_or("")
            .to_ascii_lowercase();
        let csp = r
            .header("content-security-policy")
            .unwrap_or("")
            .to_ascii_lowercase();
        !(xfo.contains("deny")
            || xfo.contains("sameorigin")
            || csp.contains("frame-ancestors 'none'")
            || csp.contains("frame-ancestors 'self'"))
    });
    DashboardPanel {
        url,
        title: title.into(),
        embeddable,
        credential_account: credential_account.map(str::to_string),
    }
}
