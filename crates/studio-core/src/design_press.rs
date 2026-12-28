//! The `design_*` presses: create a designed title from a shipped or saved design, change it (the
//! box, the fields, the animations, each layer), save it as a preset, and put it on air. A designed
//! title is an overlay of kind `design`, so it is saved with the project, switched per output, shown,
//! hidden and cued like any overlay, and the edit list records it for the re-render.

use serde_json::{json, Map, Value};

use crate::design::{Design, DesignAnim, Layer, SavedDesign};
use crate::overlay::{Overlay, OverlayKind};
use crate::studio::{slug, Studio};
use crate::time::Micros;

/// `base` merged with `patch`: objects merge key by key, `null` removes a key, anything else
/// replaces.
fn merge(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(b), Value::Object(p)) => {
            for (k, v) in p {
                if v.is_null() {
                    b.remove(k);
                } else {
                    merge(b.entry(k.clone()).or_insert(Value::Null), v);
                }
            }
        }
        (b, p) => *b = p.clone(),
    }
}

/// An animation as a client writes it (`kind`, `duration_ms`, `easing`, `stagger_ms`) merged into
/// the current one.
fn anim_patch(cur: DesignAnim, v: &Value, key: &str) -> Result<DesignAnim, String> {
    let mut j = serde_json::to_value(cur).map_err(|e| e.to_string())?;
    let obj = j.as_object_mut().ok_or("animation")?;
    let src = v.as_object().ok_or_else(|| format!("{key} is an object"))?;
    for (k, val) in src {
        match k.as_str() {
            "kind" | "easing" => {
                obj.insert(k.clone(), val.clone());
            }
            "duration_ms" => {
                let ms = val.as_f64().ok_or("duration_ms is a number")?.max(0.0);
                obj.insert("duration_us".into(), json!((ms * 1000.0) as Micros));
            }
            "stagger_ms" => {
                let ms = val.as_f64().ok_or("stagger_ms is a number")?.max(0.0);
                obj.insert("stagger_us".into(), json!((ms * 1000.0) as Micros));
            }
            other => {
                return Err(format!(
                    "{key} has no '{other}' (kind, duration_ms, easing, stagger_ms)"
                ))
            }
        }
    }
    serde_json::from_value(j).map_err(|e| {
        let kinds: Vec<String> = crate::design::ANIM_KINDS
            .iter()
            .filter_map(|(k, _)| serde_json::to_value(k).ok()?.as_str().map(String::from))
            .collect();
        let easings: Vec<String> = crate::design::EASINGS
            .iter()
            .filter_map(|(k, _)| serde_json::to_value(k).ok()?.as_str().map(String::from))
            .collect();
        format!(
            "{key}: {e} (kinds: {}; easings: {})",
            kinds.join(", "),
            easings.join(", ")
        )
    })
}

impl Studio {
    fn design_index(&self, id: &str) -> Result<usize, String> {
        self.project
            .overlays
            .iter()
            .position(|o| o.id == id && o.kind == OverlayKind::Design)
            .ok_or_else(|| format!("no designed title called '{id}'"))
    }

    /// A shipped or saved design by id (the person's own first).
    fn design_source(&self, preset: &str) -> Option<SavedDesign> {
        if let Some(s) = self.project.design_presets.iter().find(|d| d.id == preset) {
            return Some(s.clone());
        }
        let p = crate::design_presets::preset(preset)?;
        Some(SavedDesign {
            id: p.id.into(),
            name: p.name.into(),
            group: p.group.into(),
            anchor: p.anchor,
            margin_pct: p.margin_pct,
            size_pct: p.size_pct,
            x: None,
            y: None,
            design: (p.design)(),
        })
    }

    fn commit_design(&mut self, now: Micros, i: usize, mut o: Overlay) -> Result<(), String> {
        o.sync_anims();
        if let Some(p) = o.problems().into_iter().next() {
            return Err(p);
        }
        let id = o.id.clone();
        self.project.overlays[i] = o.clone();
        self.note_overlay(now, &id, crate::edit::OverlayOp::Set { def: o });
        Ok(())
    }

    pub(crate) fn design_press(
        &mut self,
        now: Micros,
        id: &str,
        arg: Option<&Value>,
    ) -> Result<(), String> {
        let empty = Value::Null;
        let a = arg.unwrap_or(&empty);
        let text = |k: &str| a.get(k).and_then(Value::as_str);
        let main = text("id")
            .or(text("design"))
            .or(a.as_str())
            .filter(|i| !i.is_empty());
        match id {
            "design_add" => {
                let preset = text("preset").ok_or("'design_add' needs a preset")?;
                let src = self.design_source(preset).ok_or_else(|| {
                    let names: Vec<String> = self
                        .project
                        .design_presets
                        .iter()
                        .map(|d| d.id.clone())
                        .chain(
                            crate::design_presets::presets()
                                .iter()
                                .map(|p| p.id.to_string()),
                        )
                        .collect();
                    format!("no design called '{preset}' (try {})", names.join(", "))
                })?;
                let name = text("name")
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .unwrap_or(&src.name)
                    .to_string();
                let oid = match main {
                    Some(i) => {
                        if self.project.overlays.iter().any(|o| o.id == i) {
                            return Err(format!("a title called '{i}' already exists"));
                        }
                        i.to_string()
                    }
                    None => {
                        let base = slug(&name);
                        let base = if base.is_empty() {
                            "title".to_string()
                        } else {
                            base
                        };
                        let mut cand = base.clone();
                        let mut n = 2;
                        while self.project.overlays.iter().any(|o| o.id == cand) {
                            cand = format!("{base}-{n}");
                            n += 1;
                        }
                        cand
                    }
                };
                let mut o = Overlay::from_design_preset("title-card", &oid, &name)
                    .ok_or("the design engine is missing")?;
                o.preset = Some(src.id.clone());
                o.anchor = src.anchor;
                o.margin_pct = src.margin_pct;
                o.size_pct = src.size_pct;
                (o.x, o.y) = (src.x, src.y);
                o.fields = src
                    .design
                    .fields
                    .iter()
                    .map(|f| (f.id.clone(), f.default.clone()))
                    .collect();
                o.design = Some(src.design);
                // A new title belongs to the stage on air (to none when nothing is on air yet).
                o.scene = self.program().cloned();
                // The overlay-level settings (fields, place, outputs, hold...) can ride along.
                let mut rest = a.clone();
                if let Some(m) = rest.as_object_mut() {
                    for k in ["anim_in", "anim_out"] {
                        m.remove(k);
                    }
                }
                self.overlay_fields(&rest, &mut o)?;
                o.sync_anims();
                if let Some(p) = o.problems().into_iter().next() {
                    return Err(p);
                }
                self.project.overlays.push(o.clone());
                self.note_overlay(now, &oid, crate::edit::OverlayOp::Set { def: o });
                Ok(())
            }
            "design_edit" => {
                let oid = main.ok_or("name the title by 'id'")?;
                let i = self.design_index(oid)?;
                let mut o = self.project.overlays[i].clone();
                // The overlay's own settings (name, fields, place, outputs, hold).
                let mut rest = a.clone();
                if let Some(m) = rest.as_object_mut() {
                    for k in ["anim_in", "anim_out", "design"] {
                        m.remove(k);
                    }
                }
                self.overlay_fields(&rest, &mut o)?;
                let mut d = o.design.clone().ok_or("this title has no design")?;
                // Animations may be given at the top level or inside `design`.
                let patch = a.get("design").cloned().unwrap_or(Value::Null);
                for (key, slot) in [("anim_in", 0), ("anim_out", 1)] {
                    for src in [a.get(key), patch.get(key)].into_iter().flatten() {
                        let cur = if slot == 0 { d.anim_in } else { d.anim_out };
                        let next = anim_patch(cur, src, key)?;
                        if slot == 0 {
                            d.anim_in = next;
                        } else {
                            d.anim_out = next;
                        }
                    }
                }
                if let Some(obj) = patch.as_object() {
                    let mut j = serde_json::to_value(&d).map_err(|e| e.to_string())?;
                    let mut p = Map::new();
                    for (k, v) in obj {
                        if k != "anim_in" && k != "anim_out" {
                            p.insert(k.clone(), v.clone());
                        }
                    }
                    merge(&mut j, &Value::Object(p));
                    d = serde_json::from_value(j).map_err(|e| format!("the design: {e}"))?;
                }
                // New design fields get their defaults as values; removed ones lose theirs.
                for f in &d.fields {
                    o.fields
                        .entry(f.id.clone())
                        .or_insert_with(|| f.default.clone());
                }
                o.fields.retain(|k, _| {
                    d.fields.iter().any(|f| &f.id == k) || o.kind != OverlayKind::Design
                });
                o.design = Some(d);
                self.commit_design(now, i, o)
            }
            "design_layer_add" => {
                let oid = main.ok_or("name the title by 'id'")?;
                let i = self.design_index(oid)?;
                let mut o = self.project.overlays[i].clone();
                let mut lj = a.get("layer").cloned().ok_or("give the layer")?;
                let d = o.design.as_mut().ok_or("this title has no design")?;
                // A layer with no id (one of the `design_layer_kind` templates) is numbered here.
                if lj
                    .get("id")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    let base = lj
                        .get("shape")
                        .or_else(|| lj.get("type"))
                        .and_then(Value::as_str)
                        .unwrap_or("layer")
                        .to_string();
                    let id = (1..)
                        .map(|n| format!("{base}-{n}"))
                        .find(|c| !d.layers.iter().any(|l| &l.id == c))
                        .expect("an unused number");
                    lj["id"] = Value::String(id);
                }
                let layer: Layer =
                    serde_json::from_value(lj).map_err(|e| format!("the layer: {e}"))?;
                if d.layers.iter().any(|l| l.id == layer.id) {
                    return Err(format!("a layer called '{}' already exists", layer.id));
                }
                let at = a
                    .get("at")
                    .and_then(Value::as_u64)
                    .map_or(d.layers.len(), |n| (n as usize).min(d.layers.len()));
                d.layers.insert(at, layer);
                self.commit_design(now, i, o)
            }
            "design_layer_edit" => {
                let oid = main.ok_or("name the title by 'id'")?;
                let i = self.design_index(oid)?;
                let mut o = self.project.overlays[i].clone();
                let lid = text("layer").ok_or("name the layer by 'layer'")?;
                let patch = a.get("patch").ok_or("give a 'patch'")?;
                let d = o.design.as_mut().ok_or("this title has no design")?;
                let l = d
                    .layers
                    .iter_mut()
                    .find(|l| l.id == lid)
                    .ok_or_else(|| format!("no layer called '{lid}'"))?;
                let mut j = serde_json::to_value(&*l).map_err(|e| e.to_string())?;
                merge(&mut j, patch);
                let new: Layer =
                    serde_json::from_value(j).map_err(|e| format!("the layer: {e}"))?;
                if new.id != lid && d.layers.iter().any(|x| x.id == new.id) {
                    return Err(format!("a layer called '{}' already exists", new.id));
                }
                let pos = d.layers.iter().position(|l| l.id == lid).expect("found");
                d.layers[pos] = new;
                self.commit_design(now, i, o)
            }
            "design_layer_delete" => {
                let oid = main.ok_or("name the title by 'id'")?;
                let i = self.design_index(oid)?;
                let mut o = self.project.overlays[i].clone();
                let lid = text("layer").ok_or("name the layer by 'layer'")?;
                let d = o.design.as_mut().ok_or("this title has no design")?;
                let before = d.layers.len();
                d.layers.retain(|l| l.id != lid);
                if d.layers.len() == before {
                    return Err(format!("no layer called '{lid}'"));
                }
                self.commit_design(now, i, o)
            }
            "design_layer_move" => {
                let oid = main.ok_or("name the title by 'id'")?;
                let i = self.design_index(oid)?;
                let mut o = self.project.overlays[i].clone();
                let lid = text("layer").ok_or("name the layer by 'layer'")?;
                let to =
                    a.get("to")
                        .and_then(Value::as_u64)
                        .ok_or("'to' is a position, 0 is the bottom")? as usize;
                let d = o.design.as_mut().ok_or("this title has no design")?;
                let from = d
                    .layers
                    .iter()
                    .position(|l| l.id == lid)
                    .ok_or_else(|| format!("no layer called '{lid}'"))?;
                let l = d.layers.remove(from);
                d.layers.insert(to.min(d.layers.len()), l);
                self.commit_design(now, i, o)
            }
            "design_apply_preset" => {
                let oid = main.ok_or("name the title by 'id'")?;
                let i = self.design_index(oid)?;
                let preset = text("preset").ok_or("'design_apply_preset' needs a preset")?;
                let src = self
                    .design_source(preset)
                    .ok_or_else(|| format!("no design called '{preset}'"))?;
                let mut o = self.project.overlays[i].clone();
                // Words typed into fields the new design also has are kept.
                let old = o.fields.clone();
                o.fields = src
                    .design
                    .fields
                    .iter()
                    .map(|f| {
                        (
                            f.id.clone(),
                            old.get(&f.id).cloned().unwrap_or_else(|| f.default.clone()),
                        )
                    })
                    .collect();
                o.design = Some(src.design);
                o.preset = Some(src.id);
                if !a
                    .get("keep_place")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    o.anchor = src.anchor;
                    o.margin_pct = src.margin_pct;
                    o.size_pct = src.size_pct;
                    (o.x, o.y) = (src.x, src.y);
                }
                self.commit_design(now, i, o)
            }
            "design_save_preset" => {
                let oid = main.ok_or("name the title by 'id'")?;
                let i = self.design_index(oid)?;
                let o = &self.project.overlays[i];
                let name = text("name")
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .ok_or("give the preset a name")?
                    .to_string();
                let pid = match text("preset") {
                    Some(p) => p.to_string(),
                    None => {
                        let base = slug(&name);
                        let base = if base.is_empty() {
                            "preset".to_string()
                        } else {
                            base
                        };
                        let mut cand = base.clone();
                        let mut n = 2;
                        while self.project.design_presets.iter().any(|d| d.id == cand)
                            || crate::design_presets::preset(&cand).is_some()
                        {
                            cand = format!("{base}-{n}");
                            n += 1;
                        }
                        cand
                    }
                };
                if crate::design_presets::preset(&pid).is_some() {
                    return Err(format!(
                        "'{pid}' is a shipped design; save under another name"
                    ));
                }
                let mut design: Design = o.design.clone().ok_or("this title has no design")?;
                // The words typed become the new design's defaults.
                for f in &mut design.fields {
                    if let Some(v) = o.fields.get(&f.id) {
                        f.default = v.clone();
                    }
                }
                let saved = SavedDesign {
                    id: pid.clone(),
                    name,
                    group: crate::design_presets::preset(o.preset.as_deref().unwrap_or(""))
                        .map_or_else(|| "own".to_string(), |p| p.group.to_string()),
                    anchor: o.anchor,
                    margin_pct: o.margin_pct,
                    size_pct: o.size_pct,
                    x: o.x,
                    y: o.y,
                    design,
                };
                match self.project.design_presets.iter_mut().find(|d| d.id == pid) {
                    Some(slot) => *slot = saved,
                    None => self.project.design_presets.push(saved),
                }
                Ok(())
            }
            "design_delete_preset" => {
                let pid = text("preset")
                    .or(main)
                    .ok_or("name the preset by 'preset'")?;
                let before = self.project.design_presets.len();
                self.project.design_presets.retain(|d| d.id != pid);
                if self.project.design_presets.len() == before {
                    return Err(format!(
                        "no saved design called '{pid}' (shipped designs stay)"
                    ));
                }
                Ok(())
            }
            "design_delete" => {
                let oid = main.ok_or("name the title by 'id'")?;
                self.design_index(oid)?;
                self.overlay_press(now, "overlay_delete", Some(&json!({ "id": oid })))
            }
            "design_show" => {
                let oid = main.ok_or("name the title by 'id'")?;
                self.design_index(oid)?;
                self.overlay_press(now, "overlay_show", Some(a))
            }
            "design_hide" => {
                if let Some(oid) = main {
                    self.design_index(oid)?;
                }
                self.overlay_press(now, "overlay_hide", Some(a))
            }
            _ => Err(format!("unknown design press '{id}'")),
        }
    }
}
