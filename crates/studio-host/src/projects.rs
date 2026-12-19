//! Studio projects: the set-up (scenes, sources, titles, overlays, cues, brand mark, media, sound
//! channels) saved under a name, opened again later, and the one that opens when Studio starts.
//!
//! The engine's own `Project` carries everything but the sound channels, which the mixer holds and
//! which are saved beside it. Opening a project starts the engine over with just the project's colour
//! sources, then adds its other sources, media and channels the way the person did (the same presses,
//! so each feed gets its picture engine), and finally applies the rest in one step (`project_apply`).
//!
//! The sample production is in a set-up only when the person asked for it: `project_samples
//! {on: true}` (sent by a shell as it loads the samples) writes that down, and a file saved from then
//! on says `"samples": "chosen"`. A saved set-up that holds samples without saying so (builds before
//! the choice existed loaded them by themselves) is cleaned as it is opened, together with what is
//! left of the colour rig those builds started on; see `studio_core::samples`.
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

fn file(dir: &std::path::Path, name: &str, project: Value, mixer: Vec<Value>) -> Value {
    let mut f = json!({"format": FORMAT, "version": 1, "name": name, "saved_at": now_secs(), "project": project, "mixer": mixer});
    if settings(dir)["samples"] == "chosen" {
        studio_core::samples::mark_chosen(&mut f);
    }
    f
}

/// A saved set-up made ready to open: without samples nobody chose and without the untouched
/// colour rig of older builds. The file is rewritten that way, so it is cleaned once and a later
/// Save cannot lose anything more. Where samples were taken out, the file as it was is kept first,
/// as a project of its own in the list ("<name> (with samples)", marked as chosen so it opens as it
/// was): a person who wanted them, or a channel's fader set on one, has them one tap away.
fn tidy(s: &StudioState, dir: &std::path::Path, id: &str, v: &mut Value) {
    let before = v.clone();
    let done = studio_core::samples::clean_saved(v, s.config.starter_rig);
    if v["samples"] == "chosen" {
        let mut st = settings(dir);
        if st["samples"] != "chosen" {
            st["samples"] = json!("chosen");
            write_settings(dir, &st);
        }
    }
    if !done.changed() {
        return;
    }
    let samples = done.removed.iter().any(|i| crate::demo::is_sample(i));
    let kept = if samples {
        keep_as_it_was(dir, id, before)
    } else {
        Some(String::new())
    };
    (s.config.log)(&format!(
        "studio: opening '{id}' without {} sample or placeholder items nobody chose ({} kept because they were changed or are in use){}",
        done.removed.len(),
        done.kept.len(),
        kept.as_deref()
            .filter(|k| !k.is_empty())
            .map(|k| format!("; as it was: project '{k}'"))
            .unwrap_or_default()
    ));
    // only rewritten once what it was is safe
    if kept.is_some() {
        let _ = std::fs::write(dir.join(format!("{id}.json")), v.to_string());
    }
}

/// Save a file as it was before its samples were taken out, as a project of its own. Its id, or
/// `None` when it could not be written.
fn keep_as_it_was(dir: &std::path::Path, id: &str, mut was: Value) -> Option<String> {
    let mut copy = format!("{id}-with-samples");
    let mut n = 2;
    while dir.join(format!("{copy}.json")).exists() {
        copy = format!("{id}-with-samples-{n}");
        n += 1;
    }
    let name = format!(
        "{} (with samples)",
        was["name"]
            .as_str()
            .filter(|n| !n.is_empty())
            .unwrap_or("Last session")
    );
    was["name"] = json!(name);
    if was["project"].is_object() {
        was["project"]["name"] = json!(name);
    }
    was["samples"] = json!("chosen");
    std::fs::write(dir.join(format!("{copy}.json")), was.to_string())
        .ok()
        .map(|_| copy)
}

/// `project_samples {on}`: the person asked for the sample production (`true`, sent by the shell
/// as it loads the samples, so they are kept from then on) or wants it gone (`false`: every sample
/// is taken out of the running set-up, and nothing else).
fn samples_press(s: &StudioState, arg: &Value) -> Result<Value, String> {
    let on = arg["on"]
        .as_bool()
        .ok_or("Say whether the samples are wanted")?;
    if !on && crate::demo::present(s) {
        if s.busy() {
            return Err("Stop recording and streaming first, then remove the samples".into());
        }
        // A step that finds its item already gone (a clip takes its scene with it) is no failure:
        // what counts is that no sample is left.
        let cleared = crate::demo::clear(s);
        if crate::demo::present(s) {
            return Err(cleared
                .err()
                .unwrap_or_else(|| "Some samples could not be removed".into()));
        }
    }
    note_samples(s, on);
    Ok(Value::Null)
}

fn note_samples(s: &StudioState, on: bool) {
    if let Some(dir) = dir(s) {
        let mut st = settings(&dir);
        st["samples"] = json!(if on { "chosen" } else { "cleared" });
        write_settings(&dir, &st);
    }
}

/// The first-run choice "Start a blank studio": the samples nobody chose go from the running
/// set-up, by the same rules as a reopened session (`strip_unchosen`): a sample the person renamed,
/// bound to a real input or shows in a scene of their own stays. ("Remove the samples" is
/// `project_samples {on: false}`, which takes every one.)
fn blank_press(s: &StudioState) -> Result<(), String> {
    if crate::demo::present(s) {
        if s.busy() {
            return Err("Stop recording and streaming first, then start a blank studio".into());
        }
        let (project, mut mixer) = snapshot(s)?;
        let mut p = Project::from_json(&project.to_string()).map_err(|e| e.to_string())?;
        let done = studio_core::samples::strip_unchosen(&mut p, &mut mixer);
        let gone: std::collections::BTreeSet<String> = done.removed.into_iter().collect();
        let cleared = crate::demo::clear_where(s, &|id| gone.contains(id));
        let st = handle(s, &json!({"op": "state"}));
        let left = st["state"]["items"].as_array().is_some_and(|a| {
            a.iter()
                .filter_map(|i| i["id"].as_str())
                .any(|i| gone.contains(i) && crate::demo::is_sample(i))
        });
        if left {
            return Err(cleared
                .err()
                .unwrap_or_else(|| "Some samples could not be removed".into()));
        }
    }
    note_samples(s, false);
    Ok(())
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
        file(&dir, &name, project, mixer).to_string(),
    );
}

/// The `projects` item of the state: the saved projects, the open one, what opens at launch.
pub(crate) fn item(s: &StudioState) -> Value {
    let Some(dir) = dir(s) else {
        return json!({"kind": "projects", "available": false, "samples": Value::Null});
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
        "first_run": st["first_run_done"] != true,
        "samples": st["samples"]})
}

/// A press about projects. `None` when it is not one.
pub(crate) fn press(s: &StudioState, id: &str, arg: &Value) -> Option<Result<Value, String>> {
    if !id.starts_with("project_") || id == "project_apply" {
        return None;
    }
    if id == "project_samples" {
        return Some(samples_press(s, arg));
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
                file(&dir, &name, project, mixer).to_string(),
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
        // project_first_run {done, samples?}: the first-run choice was made (or later reset).
        // `samples: false` is the blank studio: any sample that is in the set-up goes.
        "project_first_run" => {
            let mut st = settings(&dir);
            st["first_run_done"] = json!(arg["done"].as_bool().unwrap_or(true));
            write_settings(&dir, &st);
            if arg["samples"] == false {
                blank_press(s)?;
            }
            Ok(Value::Null)
        }
        "project_open" | "project_new" => {
            if s.busy() {
                return Err("Stop recording and streaming first, then change project".into());
            }
            let saved = if id == "project_open" {
                let pid = arg["id"].as_str().ok_or("Say which project to open")?;
                let mut v = read(&dir, pid)?;
                tidy(s, &dir, pid, &mut v);
                Some((pid.to_string(), v))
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
    let (id, mut v) = match pick {
        "blank" => None,
        "last" => read(&dir, LAST).ok().map(|v| (LAST.to_string(), v)),
        id => read(&dir, id).ok().map(|v| (id.to_string(), v)),
    }?;
    tidy(s, &dir, &id, &mut v);
    Some((id, v))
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

    /// A person's Studio: it saves beside `dir` and does not start on the colour test rig.
    fn persons_studio(dir: &std::path::Path) -> StudioState {
        StudioState::new(HostConfig {
            keys_file: Some(dir.join("studio-keys.json")),
            starter_rig: false,
            ..HostConfig::default()
        })
    }
    fn fresh_dir(what: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "snapeye-{what}-{}",
            now_secs() ^ std::process::id() as u64
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn all_ids(v: &Value, kind: &str) -> Vec<String> {
        items(v, kind)
            .iter()
            .filter_map(|i| i["id"].as_str().map(String::from))
            .collect()
    }
    /// Every sample id the state lists, of any kind.
    fn samples_in(v: &Value) -> Vec<String> {
        ["scene", "source", "channel", "overlay", "cue", "media_item"]
            .iter()
            .flat_map(|k| all_ids(v, k))
            .filter(|i| crate::demo::is_sample(i))
            .collect()
    }
    fn pack() -> crate::demo::Pack {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../design/demo-studio");
        crate::demo::Pack::load(&dir).expect("the pack in the repository loads")
    }

    #[test]
    fn a_studio_nobody_set_up_is_blank() {
        let dir = fresh_dir("blank");
        let s = persons_studio(&dir);
        let first = handle(&s, &json!({"op": "state"}));
        if first["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        assert_eq!(
            all_ids(&first, "channel"),
            Vec::<String>::new(),
            "no channel that the person did not add"
        );
        let scenes: Vec<String> = all_ids(&first, "scene")
            .into_iter()
            .filter(|i| i != "pause-card" && i != "audio-only")
            .collect();
        assert_eq!(scenes, ["scene-1"], "one empty scene to start in");
        assert_eq!(first["state"]["preview"]["program"], "scene-1");
        for kind in ["cue", "overlay", "media_item"] {
            assert_eq!(all_ids(&first, kind), Vec::<String>::new(), "{kind}");
        }
        assert_eq!(samples_in(&first), Vec::<String>::new());
        assert!(items(&first, "projects")[0]["samples"].is_null());
        // and it is blank again after leaving Studio and coming back with nothing made
        s.stop();
        let again = handle(&s, &json!({"op": "state"}));
        assert_eq!(all_ids(&again, "channel"), Vec::<String>::new());
        assert_eq!(samples_in(&again), Vec::<String>::new());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn samples_are_only_in_a_studio_whose_owner_chose_them() {
        let dir = fresh_dir("samples");
        let s = persons_studio(&dir);
        let first = handle(&s, &json!({"op": "state"}));
        if first["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        // The person's own: a camera with its scene, and a channel they called "Host mic".
        for (id, arg) in [
            (
                "source_add",
                json!({"id": "my-cam", "name": "Back camera", "kind": {"type": "phone", "peer": "my-cam"}}),
            ),
            (
                "channel_add",
                json!({"id": "host-mic", "name": "Host mic", "channels": 1}),
            ),
        ] {
            let r = press(&s, id, arg);
            assert_eq!(r["ok"], true, "{r}");
        }
        handle(
            &s,
            &json!({"op": "set_option", "id": "gain:host-mic", "value": -9}),
        );
        // What a build that loaded the samples by itself left behind: the whole pack in the
        // set-up, saved as the last session by this build's own code, with no word that anybody
        // chose it.
        crate::demo::load(&s, &pack(), &Default::default()).unwrap();
        let with = handle(&s, &json!({"op": "state"}));
        assert!(samples_in(&with).len() > 15, "{:?}", samples_in(&with));
        s.save_last();
        drop(s);
        let last = dir.join("Studio projects").join("last-session.json");
        let saved = std::fs::read_to_string(&last).unwrap();
        assert!(saved.contains("demo-mic-host") && saved.contains("demo-two-up"));
        assert!(
            !saved.contains("\"samples\":\"chosen\""),
            "nobody chose them"
        );

        // The next launch opens the session without them, and with everything of the person's.
        let s = persons_studio(&dir);
        let st = handle(&s, &json!({"op": "state"}));
        assert_eq!(samples_in(&st), Vec::<String>::new());
        assert!(all_ids(&st, "scene").contains(&"my-cam".to_string()));
        assert_eq!(all_ids(&st, "channel"), ["host-mic"]);
        let mine = items(&st, "channel").remove(0);
        assert_eq!(mine["name"], "Host mic");
        let gain = |v: &Value| {
            v["state"]["options"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["id"] == "gain:host-mic")
                .and_then(|o| o["value"].as_f64())
        };
        assert_eq!(gain(&st), Some(-9.0));
        assert!(
            !items(&st, "layout")
                .iter()
                .any(|l| l["name"].as_str().is_some_and(|n| n.starts_with("Sample "))),
            "the loader's layouts went with their scenes"
        );
        let cleaned: Value =
            serde_json::from_str(&std::fs::read_to_string(&last).unwrap()).unwrap();
        let project = Project::from_json(&cleaned["project"].to_string()).unwrap();
        assert!(
            !studio_core::samples::holds_samples(&project, cleaned["mixer"].as_array().unwrap()),
            "the saved session is clean too"
        );
        // what it was is a project of its own, one tap away, that opens with its samples
        let was = dir
            .join("Studio projects")
            .join("last-session-with-samples.json");
        let was: Value = serde_json::from_str(&std::fs::read_to_string(&was).unwrap()).unwrap();
        assert!(was.to_string().contains("demo-mic-host"));
        assert_eq!(was["samples"], "chosen");
        let list = items(&st, "projects")[0]["list"].clone();
        assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
        assert_eq!(list[0]["id"], "last-session-with-samples");
        assert_eq!(list[0]["name"], "Last session (with samples)");

        // Choosing the samples puts them in, and now they come back at the next launch.
        let chose = press(&s, "project_samples", json!({"on": true}));
        assert_eq!(chose["ok"], true, "{chose}");
        assert_eq!(items(&chose, "projects")[0]["samples"], "chosen");
        crate::demo::load(&s, &pack(), &Default::default()).unwrap();
        s.save_last();
        drop(s);
        let s = persons_studio(&dir);
        let st = handle(&s, &json!({"op": "state"}));
        let back = samples_in(&st);
        for want in [
            "demo-two-up",
            "demo-single",
            "demo-mic-host",
            "demo-music",
            "demo-cue-1",
        ] {
            assert!(back.iter().any(|i| i == want), "{want} in {back:?}");
        }
        assert!(all_ids(&st, "channel").contains(&"host-mic".to_string()));

        // "Remove the samples" takes out exactly the samples.
        let gone = press(&s, "project_samples", json!({"on": false}));
        assert_eq!(gone["ok"], true, "{gone}");
        assert_eq!(samples_in(&gone), Vec::<String>::new());
        assert_eq!(items(&gone, "projects")[0]["samples"], "cleared");
        assert!(all_ids(&gone, "scene").contains(&"my-cam".to_string()));
        assert_eq!(all_ids(&gone, "channel"), ["host-mic"]);
        assert_eq!(gain(&gone), Some(-9.0));

        // The first-run choice "Start a blank studio" leaves a blank studio whatever was there.
        crate::demo::load(&s, &pack(), &Default::default()).unwrap();
        assert!(!samples_in(&handle(&s, &json!({"op": "state"}))).is_empty());
        let blank = press(
            &s,
            "project_first_run",
            json!({"done": true, "samples": false}),
        );
        assert_eq!(blank["ok"], true, "{blank}");
        assert_eq!(samples_in(&blank), Vec::<String>::new());
        assert_eq!(items(&blank, "projects")[0]["first_run"], false);
        assert_eq!(all_ids(&blank, "channel"), ["host-mic"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The welcome's "Start a blank studio" takes out the samples nobody made their own, by the same
    /// rules as a reopened session; a named project is cleaned once, its old self kept as a project.
    #[test]
    fn a_blank_start_and_a_named_project_keep_what_the_person_made_their_own() {
        let dir = fresh_dir("blank-kept");
        let s = persons_studio(&dir);
        let first = handle(&s, &json!({"op": "state"}));
        if first["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        let r = press(
            &s,
            "source_add",
            json!({"id": "my-cam", "name": "Back camera", "kind": {"type": "phone", "peer": "my-cam"}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        crate::demo::load(&s, &pack(), &Default::default()).unwrap();
        s.save_last();
        drop(s);
        // An upgrader made some samples their own on an old build: a renamed scene, the host mic
        // bound to their USB microphone, a scene of their own that shows a sample camera.
        let projects = dir.join("Studio projects");
        let last = projects.join("last-session.json");
        let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&last).unwrap()).unwrap();
        for sc in v["project"]["scenes"].as_array_mut().unwrap() {
            if sc["id"] == "demo-wide-s" {
                sc["name"] = json!("Whole room");
            }
        }
        let mut mine = v["project"]["scenes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|sc| sc["id"] == "my-cam")
            .unwrap()
            .clone();
        mine["id"] = json!("mine");
        mine["name"] = json!("Mine");
        let mut guest = mine["layers"][0].clone();
        guest["source"] = json!("demo-guest");
        mine["layers"].as_array_mut().unwrap().push(guest);
        v["project"]["scenes"].as_array_mut().unwrap().push(mine);
        for c in v["mixer"].as_array_mut().unwrap() {
            if c["id"] == "demo-mic-host" {
                c["demo"] = Value::Null;
                c["input"] = json!({"device": "usb-mic", "channels": [1]});
            }
        }
        // kept as they are while opening (a session whose samples were chosen), then the welcome
        v["samples"] = json!("chosen");
        std::fs::write(&last, v.to_string()).unwrap();
        // the same set-up as a named project nobody marked
        let mut named = v.clone();
        named["name"] = json!("Tuesday show");
        named["samples"] = Value::Null;
        std::fs::write(projects.join("tuesday-show.json"), named.to_string()).unwrap();
        let s = persons_studio(&dir);
        let st = handle(&s, &json!({"op": "state"}));
        assert!(all_ids(&st, "scene").contains(&"demo-two-up".to_string()));
        let blank = press(
            &s,
            "project_first_run",
            json!({"done": true, "samples": false}),
        );
        assert_eq!(blank["ok"], true, "{blank}");
        let scenes = all_ids(&blank, "scene");
        for want in ["demo-wide-s", "mine", "my-cam"] {
            assert!(scenes.contains(&want.to_string()), "{want} in {scenes:?}");
        }
        for gone in ["demo-two-up", "demo-single", "demo-pip"] {
            assert!(!scenes.contains(&gone.to_string()), "{gone} in {scenes:?}");
        }
        let layers = items(&blank, "layer")
            .iter()
            .filter(|l| l["scene"] == "mine")
            .count();
        assert_eq!(layers, 2, "their scene keeps its sample camera");
        assert_eq!(
            all_ids(&blank, "channel"),
            ["demo-mic-host"],
            "the bound microphone stays"
        );
        assert!(all_ids(&blank, "cue").is_empty() && all_ids(&blank, "overlay").is_empty());
        assert_eq!(items(&blank, "projects")[0]["samples"], "cleared");

        // Opening the named project cleans it once, in its own file, after keeping it as it was.
        let open = press(&s, "project_open", json!({"id": "tuesday-show"}));
        assert!(
            open["ok"] == true
                || open["error"]
                    .as_str()
                    .is_some_and(|e| e.starts_with("Opened")),
            "{open}"
        );
        assert!(!all_ids(&open, "scene").contains(&"demo-two-up".to_string()));
        assert!(all_ids(&open, "scene").contains(&"demo-wide-s".to_string()));
        let file: Value = serde_json::from_str(
            &std::fs::read_to_string(projects.join("tuesday-show.json")).unwrap(),
        )
        .unwrap();
        assert!(
            !file.to_string().contains("demo-two-up"),
            "cleaned once, in its file"
        );
        let was: Value = serde_json::from_str(
            &std::fs::read_to_string(projects.join("tuesday-show-with-samples.json")).unwrap(),
        )
        .unwrap();
        assert!(
            was.to_string().contains("demo-two-up"),
            "its old self is kept"
        );
        assert_eq!(was["name"], "Tuesday show (with samples)");
        let list: Vec<String> = items(&open, "projects")[0]["list"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["id"].as_str().map(String::from))
            .collect();
        assert!(
            list.contains(&"tuesday-show-with-samples".to_string()),
            "{list:?}"
        );
        // a second open finds nothing to clean, and makes no second copy
        let again = press(&s, "project_open", json!({"id": "tuesday-show"}));
        assert!(
            again["ok"] == true
                || again["error"]
                    .as_str()
                    .is_some_and(|e| e.starts_with("Opened")),
            "{again}"
        );
        assert!(!projects.join("tuesday-show-with-samples-2.json").exists());
        // and the copy opens with its samples
        let back = press(
            &s,
            "project_open",
            json!({"id": "tuesday-show-with-samples"}),
        );
        assert!(
            back["ok"] == true
                || back["error"]
                    .as_str()
                    .is_some_and(|e| e.starts_with("Opened")),
            "{back}"
        );
        assert!(all_ids(&back, "scene").contains(&"demo-two-up".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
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
