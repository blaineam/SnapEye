//! Going live: the window's Stream card over `studio-io`'s [`Broadcaster`]. Destinations (RTMP(S),
//! SRT, WHIP) are kept in a small settings file next to the key map (addresses and sizes only: the
//! keys go to the operating system's credential store and are never read back into state), each is
//! started and stopped on its own, and the show is marked live while any of them is on the air.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use studio_core::time::Micros;
use studio_core::ui::{PressError, StateView, Surface};
use studio_io::broadcast::{is_redacted, secret_address, Broadcaster, DestKind, DestSpec};

pub type SharedBroadcaster = Arc<Mutex<Broadcaster>>;

pub struct StreamSurface {
    bc: SharedBroadcaster,
    /// Where the destinations (without keys) are saved; `None` keeps them in memory.
    file: Option<PathBuf>,
    /// A message from the last press that went wrong at start (shown in the card).
    notice: Mutex<String>,
}

impl StreamSurface {
    pub fn new(bc: SharedBroadcaster, file: Option<PathBuf>) -> Self {
        let me = Self {
            bc,
            file,
            notice: Mutex::new(String::new()),
        };
        me.load();
        me
    }

    fn load(&self) {
        let Some(f) = &self.file else { return };
        let Ok(text) = std::fs::read_to_string(f) else {
            return;
        };
        let Ok(specs) = serde_json::from_str::<Vec<DestSpec>>(&text) else {
            return;
        };
        let mut moved = false;
        {
            let mut bc = self.bc.lock().unwrap();
            for s in specs {
                let before = s.url.clone();
                let kind = s.kind;
                match bc.upsert(s.clone()) {
                    // An address that is itself a credential (from a file saved before these were kept in the
                    // credential store) moves there now.
                    Ok(()) => moved |= bc.spec(&s.id).is_some_and(|d| d.url != before),
                    // (Also a redacted address whose secret is gone, a new run with session-only keys: the
                    // destination stays so the person only pastes the address again.)
                    Err(_) if is_redacted(&before) || secret_address(kind, &before).is_some() => {
                        bc.adopt(s)
                    }
                    Err(_) => {}
                }
            }
        }
        if moved {
            self.save();
        }
    }

    fn save(&self) {
        let Some(f) = &self.file else { return };
        let specs = self.bc.lock().unwrap().specs();
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(t) = serde_json::to_string_pretty(&specs) {
            let _ = std::fs::write(f, t);
        }
    }

    fn spec_from(&self, a: &Value, existing: Option<&DestSpec>) -> Result<DestSpec, String> {
        let s = |k: &str| a.get(k).and_then(Value::as_str).map(str::to_owned);
        let n = |k: &str| a.get(k).and_then(Value::as_u64).map(|v| v as u32);
        let base = existing.cloned();
        let preset = s("preset").and_then(|p| studio_io::presets::find(&p));
        let kind = match s("kind").as_deref() {
            Some("rtmp") => DestKind::Rtmp,
            Some("srt") => DestKind::Srt,
            Some("whip") => DestKind::Whip,
            Some(other) => return Err(format!("'{other}' is not a kind of destination.")),
            None => base
                .as_ref()
                .map(|b| b.kind)
                .or(preset.map(|p| p.kind))
                .ok_or("Choose a kind of destination or a service.")?,
        };
        let id = match (&base, s("id")) {
            (Some(b), _) => b.id.clone(),
            (None, Some(i)) if !i.is_empty() => i,
            _ => {
                let name = s("name")
                    .or_else(|| preset.map(|p| p.name.to_owned()))
                    .unwrap_or_default();
                let slug: String = name
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() {
                            c.to_ascii_lowercase()
                        } else {
                            '-'
                        }
                    })
                    .collect();
                let bc = self.bc.lock().unwrap();
                let mut id = if slug.trim_matches('-').is_empty() {
                    "stream".to_owned()
                } else {
                    slug
                };
                let mut k = 2;
                while bc.spec(&id).is_some() {
                    id = format!("{id}-{k}");
                    k += 1;
                }
                id
            }
        };
        let mut spec = match (base, s("preset").and_then(|p| studio_io::presets::find(&p))) {
            (Some(b), _) => b,
            (None, Some(p)) => p.spec(&id, None, Some(p.url_for(s("region").as_deref()))),
            (None, None) => DestSpec::new(&id, "", kind, ""),
        };
        spec.kind = kind;
        if let Some(v) = s("name") {
            spec.name = v;
        }
        if let Some(v) = s("url") {
            spec.url = v;
        }
        if let Some(v) = n("width") {
            spec.width = v;
        }
        if let Some(v) = n("height") {
            spec.height = v;
        }
        if let Some(v) = n("fps") {
            spec.fps = v;
        }
        if let Some(v) = n("video_kbps") {
            spec.video_kbps = v;
        }
        if let Some(v) = n("audio_kbps") {
            spec.audio_kbps = v;
        }
        Ok(spec)
    }
}

impl Surface for StreamSurface {
    fn state(&self) -> StateView {
        let mut bc = self.bc.lock().unwrap();
        let statuses = bc.statuses();
        let live = statuses.iter().any(|s| s.phase == "live");
        let dests: Vec<Value> = bc
            .specs()
            .into_iter()
            .map(|d| {
                let st = statuses.iter().find(|s| s.id == d.id);
                json!({
                    "id": d.id, "name": d.name, "kind": d.kind, "url": d.url,
                    "addressSecret": is_redacted(&d.url),
                    "width": d.width, "height": d.height, "fps": d.fps,
                    "video_kbps": d.video_kbps, "audio_kbps": d.audio_kbps,
                    "keySet": bc.has_key(&d.id),
                    "selected": bc.selected(&d.id),
                    "state": st.map_or("idle", |s| s.phase),
                    "message": st.map_or("", |s| s.message.as_str()),
                    "kbps": st.map_or(0, |s| s.kbps),
                    "dropped": st.map_or(0, |s| s.dropped),
                    "uptimeSecs": st.map_or(0, |s| s.uptime_secs),
                    "reconnects": st.map_or(0, |s| s.reconnects),
                    "targetKbps": st.map_or(0, |s| s.target_kbps),
                    "health": st.map_or("idle", |s| s.health),
                    "backupPath": st.and_then(|s| s.backup_path.clone()),
                })
            })
            .collect();
        StateView {
            live,
            items: vec![json!({
                "kind": "stream", "id": "stream", "live": live,
                "destinations": dests,
                "selection": {"limited": bc.selection_limited(), "pending": bc.selection_pending()},
                "keyStorage": bc.key_storage(),
                "presets": studio_io::presets::all(),
                "pasteAddress": studio_io::presets::PASTE_ADDRESS,
                "backup": {"on": bc.backup_on(), "dir": bc.backup_dir().map(|d| d.display().to_string())},
                "ndi": {"available": bc.ndi_available(), "on": bc.ndi_name().is_some(), "name": bc.ndi_name(), "note": bc.ndi_note()},
                "notice": self.notice.lock().unwrap().clone(),
            })],
            ..Default::default()
        }
    }

    fn press(&mut self, _now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        let refuse = |m: String| PressError::Refused(m);
        let empty = json!({});
        let a = arg.unwrap_or(&empty);
        let dest = a.get("id").and_then(Value::as_str);
        match id {
            "stream_dest_save" => {
                let existing = dest.and_then(|d| self.bc.lock().unwrap().spec(d).cloned());
                let mut spec = self.spec_from(a, existing.as_ref()).map_err(refuse)?;
                let sid = spec.id.clone();
                // A pasted full address that already ends in the key ("rtmps://host/app/KEY") is split, when no
                // key was given and none is stored yet.
                let mut split_key = None;
                let given = a.get("key").and_then(Value::as_str).unwrap_or("");
                if spec.kind == DestKind::Rtmp
                    && given.is_empty()
                    && !self.bc.lock().unwrap().has_key(&sid)
                {
                    if let Some((server, key)) = studio_io::presets::split_pasted_url(&spec.url) {
                        spec.url = server;
                        split_key = Some(key);
                    }
                }
                {
                    let mut bc = self.bc.lock().unwrap();
                    bc.upsert(spec).map_err(refuse)?;
                    if let Some(k) = a.get("key").and_then(Value::as_str) {
                        bc.set_key(&sid, k).map_err(refuse)?;
                    } else if let Some(k) = split_key {
                        bc.set_key(&sid, &k).map_err(refuse)?;
                    }
                }
                self.save();
                Ok(())
            }
            "stream_dest_remove" => {
                self.bc
                    .lock()
                    .unwrap()
                    .remove(dest.ok_or_else(|| refuse("Say which destination.".into()))?);
                self.save();
                Ok(())
            }
            "stream_key" => {
                let d = dest.ok_or_else(|| refuse("Say which destination.".into()))?;
                let key = a.get("key").and_then(Value::as_str).unwrap_or("");
                self.bc.lock().unwrap().set_key(d, key).map_err(refuse)
            }
            "stream_start" => {
                let mut bc = self.bc.lock().unwrap();
                *self.notice.lock().unwrap() = String::new();
                let errs = match dest {
                    Some(d) => bc
                        .start(d)
                        .err()
                        .map(|e| vec![(d.to_owned(), e)])
                        .unwrap_or_default(),
                    None => bc.start_all(),
                };
                if let Some((_, e)) = errs.first() {
                    *self.notice.lock().unwrap() = e.clone();
                    return Err(refuse(e.clone()));
                }
                Ok(())
            }
            // stream_select {ids?: [..]}: what Go Live sends to; no ids means everything.
            "stream_select" => {
                let ids = a.get("ids").and_then(Value::as_array).map(|v| {
                    v.iter()
                        .filter_map(|x| x.as_str().map(str::to_owned))
                        .collect()
                });
                self.bc.lock().unwrap().select(ids);
                Ok(())
            }
            "stream_stop" => {
                let mut bc = self.bc.lock().unwrap();
                match dest {
                    Some(d) => bc.stop(d),
                    None => bc.stop_all(),
                }
                *self.notice.lock().unwrap() = String::new();
                Ok(())
            }
            "stream_backup" => {
                let on = a.get("on").and_then(Value::as_bool).unwrap_or(true);
                self.bc.lock().unwrap().set_backup(on);
                Ok(())
            }
            "stream_ndi" => {
                let on = a.get("on").and_then(Value::as_bool).unwrap_or(true);
                let name = a
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("SnapEye Studio");
                self.bc
                    .lock()
                    .unwrap()
                    .set_ndi(on.then_some(name))
                    .map_err(refuse)
            }
            other => Err(PressError::Unknown(other.into())),
        }
    }

    fn set_option(&mut self, _now: Micros, id: &str, _v: &Value) -> Result<(), PressError> {
        Err(PressError::Unknown(id.into()))
    }
}
