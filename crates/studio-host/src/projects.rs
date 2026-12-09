//! Studio projects: the set-up (scenes, sources, titles, overlays, cues, brand mark, media, sound
//! channels) saved under a name, opened again later, and the one that opens when Studio starts.
//!
//! The engine's own `Project` carries everything but the sound channels, which the mixer holds and
//! which are saved beside it. Opening a project starts the engine over with just the project's colour
//! sources, then adds its other sources, media and channels the way the person did (the same presses,
//! so each feed gets its picture engine), and finally applies the rest in one step (`project_apply`).
//!
//! What a project does not hold: what is on air right now, the live camera or microphone a source
//! is bound to on another computer (a channel keeps its device by name and says so when it is
//! missing), recordings and stream keys.
use serde_json::{json, Value};
use std::path::PathBuf;
use studio_core::project::Project;

use crate::{handle, StudioState};

const FORMAT: &str = "snapeye-studio-project";
const LAST: &str = "last-session";

/// The folder the projects live in, beside the key map; `None` where nothing is saved (tests).
pub(crate) fn dir(s: &StudioState) -> Option<PathBuf> {
    s.config
        .keys_file
        .as_ref()
        .and_then(|p| p.parent())
        .map(|d| d.join("Studio projects"))
}

fn slug(name: &str) -> String {
    let s: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let s = s
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if s.is_empty() {
        "project".into()
    } else {
        s.chars().take(40).collect()
    }
}

fn read(dir: &std::path::Path, id: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(dir.join(format!("{id}.json")))
        .map_err(|_| format!("There is no saved project called '{id}'"))?;
    let v: Value =
        serde_json::from_str(&text).map_err(|e| format!("That project file is damaged: {e}"))?;
    if v["format"] != FORMAT {
        return Err("That file is not a SnapEye Studio project".into());
    }
    Ok(v)
}

fn settings(dir: &std::path::Path) -> Value {
    std::fs::read_to_string(dir.join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| json!({}))
}

fn write_settings(dir: &std::path::Path, v: &Value) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join("settings.json"), v.to_string());
}

/// What the engine is now, as a saved file's content (without a name).
fn snapshot(s: &StudioState) -> Result<(Value, Vec<Value>), String> {
    let project = s
        .project_json()
        .ok_or("Studio isn't open yet, so there is nothing to save")?;
    let st = handle(s, &json!({"op": "state"}));
    let items = st["state"]["items"].as_array().cloned().unwrap_or_default();
    let opts = st["state"]["options"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let opt = |id: String| {
        opts.iter()
            .find(|o| o["id"] == id.as_str())
            .map(|o| o["value"].clone())
    };
    let channels = items
        .iter()
        .filter(|i| i["kind"] == "channel" && i["removable"] != false)
        .map(|c| {
            let id = c["id"].as_str().unwrap_or_default();
            let sample = c["device_state"] == "demo";
            json!({"id": id, "name": c["name"], "input": c["input"],
                "demo": sample.then(|| if id.contains("music") || c["name"].as_str().is_some_and(|n| n.to_lowercase().contains("music")) { "music" } else { "voice" }),
                "gain": opt(format!("gain:{id}")), "pan": opt(format!("pan:{id}")), "mute": c["mute"]})
        })
        .collect();
    Ok((
        serde_json::from_str(&project).map_err(|e| e.to_string())?,
        channels,
    ))
}

fn file(name: &str, project: Value, mixer: Vec<Value>) -> Value {
    json!({"format": FORMAT, "version": 1, "name": name, "saved_at": now_secs(), "project": project, "mixer": mixer})
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Write the running set-up as "last session" (what opens by default next time). Called by the
/// host after changes; never an error to the person.
pub(crate) fn autosave(s: &StudioState) {
    let Some(dir) = dir(s) else { return };
    let Ok((project, mixer)) = snapshot(s) else {
        return;
    };
    let name = s.current_name().unwrap_or_else(|| "Last session".into());
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(
        dir.join(format!("{LAST}.json")),
        file(&name, project, mixer).to_string(),
    );
}

/// The `projects` item of the state: the saved projects, the open one, what opens at launch.
pub(crate) fn item(s: &StudioState) -> Value {
    let Some(dir) = dir(s) else {
        return json!({"kind": "projects", "available": false});
    };
    let mut list: Vec<Value> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let id = p.file_stem()?.to_str()?.to_string();
            if p.extension()? != "json" || id == "settings" || id == LAST {
                return None;
            }
            let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).ok()?).ok()?;
            (v["format"] == FORMAT)
                .then(|| json!({"id": id, "name": v["name"], "saved_at": v["saved_at"]}))
        })
        .collect();
    list.sort_by(|a, b| b["saved_at"].as_u64().cmp(&a["saved_at"].as_u64()));
    let st = settings(&dir);
    json!({"kind": "projects", "available": true, "list": list,
        "current": s.current_project(), "launch": st["launch"].as_str().unwrap_or("last"),
        "has_last": dir.join(format!("{LAST}.json")).exists(),
        "first_run": st["first_run_done"] != true})
}

/// A press about projects. `None` when it is not one.
pub(crate) fn press(s: &StudioState, id: &str, arg: &Value) -> Option<Result<Value, String>> {
    if !id.starts_with("project_") || id == "project_apply" {
        return None;
    }
    Some(run(s, id, arg))
}

fn run(s: &StudioState, id: &str, arg: &Value) -> Result<Value, String> {
    let dir = dir(s).ok_or("Projects can't be saved on this computer")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Can't use the projects folder: {e}"))?;
    match id {
        "project_save" => {
            let (project, mixer) = snapshot(s)?;
            let name = arg["name"]
                .as_str()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(String::from)
                .or_else(|| s.current_name())
                .unwrap_or_else(|| "My show".into());
            let pid = s
                .current_project()
                .filter(|(_, n)| arg["name"].is_null() || *n == name)
                .map(|(i, _)| i)
                .unwrap_or_else(|| slug(&name));
            let mut project = project;
            project["name"] = json!(name);
            std::fs::write(
                dir.join(format!("{pid}.json")),
                file(&name, project, mixer).to_string(),
            )
            .map_err(|e| format!("Couldn't save: {e}"))?;
            s.set_current(Some((pid, name)));
            let mut st = settings(&dir);
            st["first_run_done"] = json!(true);
            write_settings(&dir, &st);
            Ok(Value::Null)
        }
        // project_rename {id, name}: a saved project gets a new name (its file keeps its id).
        "project_rename" => {
            let pid = arg["id"].as_str().ok_or("Say which project")?;
            let name = arg["name"]
                .as_str()
                .map(str::trim)
                .filter(|n| !n.is_empty() && n.chars().count() <= 60)
                .ok_or("Give the project a name of 1 to 60 characters")?;
            let mut v = read(&dir, pid)?;
            v["name"] = json!(name);
            v["project"]["name"] = json!(name);
            std::fs::write(dir.join(format!("{pid}.json")), v.to_string())
                .map_err(|e| format!("Couldn't rename: {e}"))?;
            if s.current_project().is_some_and(|(i, _)| i == pid) {
                s.set_current(Some((pid.to_string(), name.to_string())));
            }
            Ok(Value::Null)
        }
        "project_delete" => {
            let pid = arg["id"].as_str().ok_or("Say which project")?;
            let _ = std::fs::remove_file(dir.join(format!("{pid}.json")));
            if s.current_project().is_some_and(|(i, _)| i == pid) {
                s.set_current(None);
            }
            let mut st = settings(&dir);
            if st["launch"] == pid {
                st["launch"] = json!("last");
                write_settings(&dir, &st);
            }
            Ok(Value::Null)
        }
        // project_launch {id}: "last" (the one you had open), "blank", or a saved project's id.
        "project_launch" => {
            let v = arg["id"]
                .as_str()
                .ok_or("Say which project opens at launch")?;
            if v != "last" && v != "blank" {
                read(&dir, v)?;
            }
            let mut st = settings(&dir);
            st["launch"] = json!(v);
            write_settings(&dir, &st);
            Ok(Value::Null)
        }
        // project_first_run {done}: the first-run choice was made (or later reset).
        "project_first_run" => {
            let mut st = settings(&dir);
            st["first_run_done"] = json!(arg["done"].as_bool().unwrap_or(true));
            write_settings(&dir, &st);
            Ok(Value::Null)
        }
        "project_open" | "project_new" => {
            if s.busy() {
                return Err("Stop recording and streaming first, then change project".into());
            }
            let saved = if id == "project_open" {
                let pid = arg["id"].as_str().ok_or("Say which project to open")?;
                Some((pid.to_string(), read(&dir, pid)?))
            } else {
                None
            };
            // keep what is running safe before replacing it
            autosave(s);
            let problems = restart_with(s, saved.as_ref().map(|(_, v)| v))?;
            s.set_current(
                saved.map(|(i, v)| (i, v["name"].as_str().unwrap_or("My show").to_string())),
            );
            let mut st = settings(&dir);
            st["first_run_done"] = json!(true);
            write_settings(&dir, &st);
            if problems.is_empty() {
                Ok(Value::Null)
            } else {
                Err(format!("Opened, but: {}", problems.join("; ")))
            }
        }
        other => Err(format!("unknown project press '{other}'")),
    }
}

/// The start-up choice: the project to open on launch, if any (`None` is the fresh studio).
pub(crate) fn launch_choice(s: &StudioState) -> Option<(String, Value)> {
    let dir = dir(s)?;
    let st = settings(&dir);
    let pick = st["launch"].as_str().unwrap_or("last");
    match pick {
        "blank" => None,
        "last" => read(&dir, LAST).ok().map(|v| (LAST.to_string(), v)),
        id => read(&dir, id).ok().map(|v| (id.to_string(), v)),
    }
}

/// Start the engine over (empty, or with a saved project) and restore the saved project into it.
/// Returns what could not be restored, in words.
pub(crate) fn restart_with(s: &StudioState, saved: Option<&Value>) -> Result<Vec<String>, String> {
    struct Restoring<'a>(&'a StudioState);
    impl Drop for Restoring<'_> {
        fn drop(&mut self) {
            self.0
                .restoring
                .store(false, std::sync::atomic::Ordering::SeqCst);
        }
    }
    s.restoring.store(true, std::sync::atomic::Ordering::SeqCst);
    let _restoring = Restoring(s);
    let blank = {
        let mut p = Project::new("My show");
        p.add_builtin_scenes();
        p
    };
    let start = match saved {
        Some(v) => {
            let full = Project::from_json(&v["project"].to_string()).map_err(|e| e.to_string())?;
            // only the colour sources are alive at start (they have no feed to wait for)
            let mut p = blank.clone();
            p.name = full.name.clone();
            p.canvas = full.canvas;
            p.fps = full.fps;
            p.sources.extend(
                full.sources
                    .iter()
                    .filter(|x| matches!(x.kind, studio_core::scene::SourceKind::Color { .. }))
                    .cloned(),
            );
            p
        }
        None => blank.clone(),
    };
    s.stop_engine(start);
    // the engine starts on the next request
    let st = handle(s, &json!({"op": "state"}));
    if st["ok"] != true {
        return Err(st["error"]
            .as_str()
            .unwrap_or("Studio could not start")
            .into());
    }
    let Some(v) = saved else {
        // a blank studio: one empty scene to start in
        let r = handle(
            s,
            &json!({"op": "press", "id": "source_add", "arg": {"id": "scene-1", "name": "Scene 1", "scene": true, "kind": {"type": "phone", "peer": "scene-1"}}}),
        );
        for op in ["preview:scene-1", "cut"] {
            let _ = handle(s, &json!({"op": "press", "id": op}));
        }
        return if r["ok"] == true {
            Ok(vec![])
        } else {
            Err(r["error"].as_str().unwrap_or("refused").into())
        };
    };
    let press = |id: &str, arg: Value| -> Result<(), String> {
        let r = handle(s, &json!({"op": "press", "id": id, "arg": arg}));
        if r["ok"] == true {
            Ok(())
        } else {
            Err(r["error"].as_str().unwrap_or("refused").to_string())
        }
    };
    let mut problems = vec![];
    let full = Project::from_json(&v["project"].to_string()).map_err(|e| e.to_string())?;
    for src in &full.sources {
        use studio_core::scene::SourceKind as K;
        if matches!(
            src.kind,
            K::Color { .. } | K::Generated { .. } | K::Media { .. }
        ) {
            continue; // colours are alive; the built-ins exist; clips come back through the media pool
        }
        if matches!(src.kind, K::Phone { .. }) {
            if let Err(e) = press(
                "source_add",
                json!({"id": src.id, "name": src.name, "scene": false, "kind": src.kind}),
            ) {
                problems.push(format!("{}: {e}", src.name));
            }
        } else {
            problems.push(format!(
                "{} needs to be added again on this computer",
                src.name
            ));
        }
    }
    for m in &full.media {
        let a = json!({"path": m.path, "id": m.id, "name": m.name, "duration_us": m.duration_us, "has_audio": m.has_audio});
        if let Err(e) = press("media_import", a) {
            problems.push(format!("{}: {e}", m.name));
        }
    }
    for mic in ["mic1", "mic2"] {
        let _ = press("channel_remove", json!({"id": mic}));
    }
    for c in v["mixer"].as_array().cloned().unwrap_or_default() {
        let mut a = json!({"id": c["id"], "name": c["name"], "channels": 1});
        if let Some(d) = c["demo"].as_str() {
            a["demo"] = json!(d);
        }
        if let Err(e) = press("channel_add", a) {
            problems.push(format!("{}: {e}", c["name"]));
            continue;
        }
        if c["demo"].is_null() && c["input"].is_object() {
            let _ = press(
                "channel_input",
                json!({"id": c["id"], "device": c["input"]["device"], "channels": c["input"]["channels"]}),
            );
        }
        let id = c["id"].as_str().unwrap_or_default();
        for (key, val) in [("gain", &c["gain"]), ("pan", &c["pan"])] {
            if !val.is_null() {
                handle(
                    s,
                    &json!({"op": "set_option", "id": format!("{key}:{id}"), "value": val}),
                );
            }
        }
        if c["mute"] == true {
            let _ = press(&format!("mute:{id}"), Value::Null);
        }
    }
    if let Err(e) = press("project_apply", json!({"project": v["project"]})) {
        problems.push(e);
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HostConfig;

    fn state_in(dir: &std::path::Path) -> StudioState {
        StudioState::new(HostConfig {
            keys_file: Some(dir.join("studio-keys.json")),
            ..HostConfig::default()
        })
    }
    fn press(s: &StudioState, id: &str, arg: Value) -> Value {
        handle(s, &json!({"op": "press", "id": id, "arg": arg}))
    }
    fn items(v: &Value, kind: &str) -> Vec<Value> {
        v["state"]["items"]
            .as_array()
            .map(|a| a.iter().filter(|i| i["kind"] == kind).cloned().collect())
            .unwrap_or_default()
    }

    #[test]
    fn a_project_is_saved_opened_again_and_the_last_session_opens_at_launch() {
        let dir = std::env::temp_dir().join(format!(
            "snapeye-projects-{}",
            now_secs() ^ std::process::id() as u64
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let s = state_in(&dir);
        let first = handle(&s, &json!({"op": "state"}));
        if first["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        assert_eq!(items(&first, "projects")[0]["first_run"], true);
        // make a set-up
        assert_eq!(
            press(
                &s,
                "source_add",
                json!({"id": "host", "name": "Host", "kind": {"type": "phone", "peer": "host"}})
            )["ok"],
            true
        );
        assert_eq!(
            press(
                &s,
                "design_add",
                json!({"preset": "lower-third-bar", "id": "my-title", "name": "My title", "fields": {"name": "Robin"}})
            )["ok"],
            true
        );
        assert_eq!(
            press(
                &s,
                "overlay_add",
                json!({"preset": "banner-top", "id": "banner-1"})
            )["ok"],
            true
        );
        assert_eq!(
            press(
                &s,
                "channel_add",
                json!({"id": "host-mic", "name": "Host mic", "channels": 1, "demo": "voice"})
            )["ok"],
            true
        );
        handle(
            &s,
            &json!({"op": "set_option", "id": "gain:host-mic", "value": -9}),
        );
        let saved = press(&s, "project_save", json!({"name": "Show A"}));
        assert_eq!(saved["ok"], true, "{saved}");
        let list = items(&saved, "projects");
        assert_eq!(list[0]["list"][0]["name"], "Show A", "{saved}");
        assert_eq!(list[0]["current"][1], "Show A");
        // a blank studio has none of it
        let blank = press(&s, "project_new", Value::Null);
        assert_eq!(blank["ok"], true, "{blank}");
        let ids = |v: &Value, k: &str| {
            items(v, k)
                .iter()
                .filter_map(|i| i["id"].as_str().map(String::from))
                .collect::<Vec<_>>()
        };
        assert!(
            !ids(&blank, "overlay").contains(&"my-title".to_string()),
            "{blank}"
        );
        assert!(ids(&blank, "scene").contains(&"scene-1".to_string()));
        // opening it brings it back
        let back = press(&s, "project_open", json!({"id": "show-a"}));
        assert_eq!(back["ok"], true, "{back}");
        let overlays = ids(&back, "overlay");
        assert!(
            overlays.contains(&"my-title".to_string())
                && overlays.contains(&"banner-1".to_string()),
            "{overlays:?}"
        );
        let title = items(&back, "overlay")
            .into_iter()
            .find(|o| o["id"] == "my-title")
            .unwrap();
        assert_eq!(title["fields"]["name"], "Robin");
        assert!(ids(&back, "channel").contains(&"host-mic".to_string()));
        let gain = back["state"]["options"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == "gain:host-mic")
            .unwrap();
        assert_eq!(gain["value"].as_f64(), Some(-9.0));
        assert!(
            ids(&back, "scene").contains(&"host".to_string()),
            "{:?}",
            ids(&back, "scene")
        );
        // the last session comes back by itself in a fresh run of the app
        press(&s, "project_launch", json!({"id": "last"}));
        s.save_last();
        drop(s);
        let again = state_in(&dir);
        let st = handle(&again, &json!({"op": "state"}));
        assert!(
            ids(&st, "overlay").contains(&"my-title".to_string()),
            "{:?}",
            ids(&st, "overlay")
        );
        let ren = press(
            &again,
            "project_rename",
            json!({"id": "show-a", "name": "Show B"}),
        );
        assert_eq!(ren["ok"], true, "{ren}");
        assert_eq!(
            items(&ren, "projects")[0]["list"][0]["name"],
            "Show B",
            "{ren}"
        );
        assert_eq!(
            press(
                &again,
                "project_rename",
                json!({"id": "show-a", "name": " "})
            )["ok"],
            false
        );
        // and a project can be chosen for launch, or deleted
        assert_eq!(
            press(&again, "project_launch", json!({"id": "show-a"}))["ok"],
            true
        );
        let del = press(&again, "project_delete", json!({"id": "show-a"}));
        assert!(
            items(&del, "projects")[0]["list"]
                .as_array()
                .unwrap()
                .is_empty(),
            "{del}"
        );
        assert_eq!(items(&del, "projects")[0]["launch"], "last");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
