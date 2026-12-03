//! Chroma key controls as the Studio page drives them (`design/STUDIO-UI.md`, "Chroma key
//! presses"): per layer of each scene a state (on, which keyer, the key parameters), the presses
//! that change it, and the JSON the page reads back.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::compositor::{ChromaKey, SceneFx};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyerKind {
    Builtin,
    Neural,
    External,
}

impl KeyerKind {
    pub fn name(self) -> &'static str {
        match self {
            KeyerKind::Builtin => "builtin",
            KeyerKind::Neural => "neural",
            KeyerKind::External => "external",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        match s {
            "builtin" => Some(KeyerKind::Builtin),
            "neural" => Some(KeyerKind::Neural),
            "external" => Some(KeyerKind::External),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerChroma {
    pub on: bool,
    pub keyer: KeyerKind,
    pub key: ChromaKey,
}

impl Default for LayerChroma {
    fn default() -> Self {
        LayerChroma {
            on: false,
            keyer: KeyerKind::Builtin,
            key: ChromaKey::GREEN,
        }
    }
}

/// What a press needs from the engine besides the controls: the colour under a point of a layer's
/// picture.
pub trait Picker {
    /// The screen colour around `(x, y)` (fractions of the layer's picture) of that layer.
    fn pick(&self, scene: &str, index: usize, x: f32, y: f32) -> Option<[u8; 3]>;
}

#[derive(Default)]
pub struct ChromaControls {
    layers: HashMap<(String, usize), LayerChroma>,
    /// The external keyer program, if one was set (the engine starts it).
    pub external_program: Option<String>,
    /// A new external program was set and the engine should (re)start it.
    pub external_dirty: bool,
}

fn num(v: &Value, lo: f32, hi: f32) -> Option<f32> {
    v.as_f64().map(|n| (n as f32).clamp(lo, hi))
}

fn quad(v: &Value, lo: f32, hi: f32) -> Option<[f32; 4]> {
    let a = v.as_array()?;
    if a.len() != 4 {
        return None;
    }
    let mut out = [0.0; 4];
    for (o, x) in out.iter_mut().zip(a) {
        *o = num(x, lo, hi)?;
    }
    Some(out)
}

impl ChromaControls {
    pub fn get(&self, scene: &str, index: usize) -> LayerChroma {
        self.layers
            .get(&(scene.to_string(), index))
            .copied()
            .unwrap_or_default()
    }

    fn entry(&mut self, scene: &str, index: usize) -> &mut LayerChroma {
        self.layers.entry((scene.to_string(), index)).or_default()
    }

    /// The `chroma` object of a layer's state.
    pub fn state_json(&self, scene: &str, index: usize) -> Value {
        let c = self.get(scene, index);
        json!({
            "on": c.on,
            "keyer": c.keyer.name(),
            "color": c.key.color,
            "similarity": c.key.similarity,
            "smoothness": c.key.smoothness,
            "despill": c.key.despill,
            "erode": c.key.erode,
            "feather": c.key.feather,
            "garbage": c.key.garbage,
            "holdout": c.key.holdout,
            "lightWrap": c.key.light_wrap,
            "wrapRadius": c.key.wrap_radius,
        })
    }

    /// The `keyers` map: which keyers can be used now.
    pub fn keyers_json(&self) -> Value {
        json!({
            "builtin": { "available": true },
            "neural": { "available": false, "why": "needs a downloaded matting model (not set up yet)" },
            "external": match &self.external_program {
                Some(c) => json!({ "available": true, "command": c }),
                None => json!({ "available": false, "why": "no external keyer program is set" }),
            },
        })
    }

    /// Apply a press (`chroma_on`, `chroma_set`, `chroma_preset`, `chroma_pick`, `chroma_keyer`,
    /// `chroma_external`) with its arguments `{scene, index, ...}`.
    pub fn press(&mut self, name: &str, args: &Value, picker: &dyn Picker) -> Result<(), String> {
        if name == "chroma_external" {
            let p = args
                .get("program")
                .and_then(Value::as_str)
                .ok_or("chroma_external needs a program path")?;
            self.external_program = (!p.is_empty()).then(|| p.to_string());
            self.external_dirty = true;
            return Ok(());
        }
        let scene = args
            .get("scene")
            .and_then(Value::as_str)
            .ok_or("a chroma press needs a scene")?
            .to_string();
        let index = args
            .get("index")
            .and_then(Value::as_u64)
            .ok_or("a chroma press needs a layer index")? as usize;
        match name {
            "chroma_on" => {
                let on = args.get("on").and_then(Value::as_bool).unwrap_or(true);
                self.entry(&scene, index).on = on;
            }
            "chroma_preset" => {
                let key = match args.get("preset").and_then(Value::as_str) {
                    Some("green") => ChromaKey::GREEN,
                    Some("blue") => ChromaKey::BLUE,
                    _ => return Err("preset is green or blue".into()),
                };
                let e = self.entry(&scene, index);
                e.key = key;
                e.on = true;
            }
            "chroma_keyer" => {
                let k = args
                    .get("keyer")
                    .and_then(Value::as_str)
                    .and_then(KeyerKind::parse)
                    .ok_or("keyer is builtin, neural or external")?;
                match k {
                    KeyerKind::Neural => return Err("the neural matter is not available".into()),
                    KeyerKind::External if self.external_program.is_none() => {
                        return Err("set an external keyer program first".into())
                    }
                    _ => {}
                }
                self.entry(&scene, index).keyer = k;
            }
            "chroma_pick" => {
                let x = args
                    .get("x")
                    .and_then(Value::as_f64)
                    .ok_or("pick needs x")? as f32;
                let y = args
                    .get("y")
                    .and_then(Value::as_f64)
                    .ok_or("pick needs y")? as f32;
                let c = picker
                    .pick(&scene, index, x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
                    .ok_or("that layer has no picture yet")?;
                self.entry(&scene, index).key.color = c;
            }
            "chroma_set" => {
                let patch = args.get("patch").ok_or("chroma_set needs a patch")?;
                let e = self.entry(&scene, index);
                if let Some(c) = patch.get("color").and_then(Value::as_array) {
                    if c.len() == 3 {
                        for (o, v) in e.key.color.iter_mut().zip(c) {
                            *o = v.as_f64().unwrap_or(0.0).clamp(0.0, 255.0) as u8;
                        }
                    }
                }
                if let Some(v) = patch.get("similarity").and_then(|v| num(v, 0.0, 0.6)) {
                    e.key.similarity = v;
                }
                if let Some(v) = patch.get("smoothness").and_then(|v| num(v, 0.0, 0.6)) {
                    e.key.smoothness = v;
                }
                if let Some(v) = patch.get("despill").and_then(|v| num(v, 0.0, 1.0)) {
                    e.key.despill = v;
                }
                if let Some(v) = patch.get("erode").and_then(|v| num(v, 0.0, 6.0)) {
                    e.key.erode = v.round() as u8;
                }
                if let Some(v) = patch.get("feather").and_then(|v| num(v, 0.0, 6.0)) {
                    e.key.feather = v.round() as u8;
                }
                if let Some(v) = patch.get("garbage").and_then(|v| quad(v, 0.0, 1.0)) {
                    e.key.garbage = v;
                }
                if let Some(v) = patch.get("holdout").and_then(|v| quad(v, -1.0, 1.0)) {
                    e.key.holdout = v;
                }
                if let Some(v) = patch.get("lightWrap").and_then(|v| num(v, 0.0, 1.0)) {
                    e.key.light_wrap = v;
                }
                if let Some(v) = patch.get("wrapRadius").and_then(|v| num(v, 1.0, 6.0)) {
                    e.key.wrap_radius = v.round() as u8;
                }
            }
            other => return Err(format!("unknown chroma press {other}")),
        }
        Ok(())
    }

    /// The effects for the compositor: every layer that is on and uses the built-in keyer.
    pub fn fx(&self) -> SceneFx {
        let mut fx = SceneFx::default();
        for ((scene, i), c) in &self.layers {
            if c.on && c.keyer == KeyerKind::Builtin {
                fx.by_scene.insert((scene.clone(), *i), c.key);
            }
        }
        fx
    }

    /// Layers (scene, index) that are on and use the external keyer.
    pub fn external_layers(&self) -> Vec<(String, usize)> {
        self.layers
            .iter()
            .filter(|(_, c)| c.on && c.keyer == KeyerKind::External)
            .map(|(k, _)| k.clone())
            .collect()
    }
}
