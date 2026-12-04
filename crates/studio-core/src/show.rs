//! Shows, presets and pre-flight: the planning side of Studio. A *show* is a planned broadcast
//! (title, time, where it goes, the preset it opens with); a *preset* is a saved set-up (scenes,
//! layouts, the bug, the rundown, and what the host says about audio and destinations); the
//! *pre-flight* is the list of checks before going live. All local: no accounts, no network.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bug::BugConfig;
use crate::layout::{Layout, LayoutUse};
use crate::rundown::Rundown;
use crate::scene::{Id, Scene};
use crate::transition::Transition;

/// A planned show.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Show {
    pub id: Id,
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// When it starts, in seconds since 1970 (UTC). Absent for a show with no date yet.
    #[serde(default)]
    pub starts_at: Option<i64>,
    #[serde(default)]
    pub duration_min: Option<u32>,
    /// Destination ids (the stream destinations the host knows) it goes to.
    #[serde(default)]
    pub destinations: Vec<Id>,
    /// A small picture (a path or a data URL).
    #[serde(default)]
    pub thumbnail: Option<String>,
    /// The preset it opens with.
    #[serde(default)]
    pub preset: Option<Id>,
    #[serde(default)]
    pub notes: String,
}

/// A saved set-up that can be brought back with one press.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub id: Id,
    pub name: String,
    pub scenes: Vec<Scene>,
    #[serde(default)]
    pub scene_layouts: BTreeMap<Id, LayoutUse>,
    #[serde(default)]
    pub layouts: Vec<Layout>,
    #[serde(default)]
    pub bug: BugConfig,
    #[serde(default)]
    pub output_formats: BTreeMap<String, crate::outformat::OutputFormat>,
    #[serde(default)]
    pub rundown: Rundown,
    pub default_transition: Transition,
    /// The audio state the host gave when it was saved (its own JSON; handed back on apply).
    #[serde(default)]
    pub audio: Value,
    /// The destinations that were on.
    #[serde(default)]
    pub destinations: Vec<Id>,
}

/// What to do with the recording while the program is paused.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseRecording {
    /// The recording stops advancing; nothing of the pause is in it.
    #[default]
    Pause,
    /// The recording goes on and shows the holding scene.
    Continue,
}

/// How the audio-only picture moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisualizerStyle {
    #[default]
    Bars,
    Wave,
}

impl VisualizerStyle {
    pub fn is_default(&self) -> bool {
        *self == VisualizerStyle::Bars
    }
}

/// The words and logo on the pause card (the countdown is of the running show, so not saved).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PauseCardConfig {
    #[serde(default)]
    pub message: String,
    /// A picture (png, svg, webp or jpg).
    #[serde(default)]
    pub logo: Option<String>,
}

/// Project settings for pausing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PauseConfig {
    #[serde(default)]
    pub card: PauseCardConfig,
    /// The scene to hold on (a scene that shows a clip works too).
    #[serde(default)]
    pub scene: Option<Id>,
    #[serde(default)]
    pub recording: PauseRecording,
}

impl PauseConfig {
    pub fn is_default(&self) -> bool {
        *self == PauseConfig::default()
    }
}

// ----- calendar export -----

/// Civil date and time (UTC) of `secs` since 1970.
fn civil(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (
        y,
        m,
        d,
        (rem / 3600) as u32,
        (rem % 3600 / 60) as u32,
        (rem % 60) as u32,
    )
}

fn stamp(secs: i64) -> String {
    let (y, m, d, h, mi, s) = civil(secs);
    format!("{y:04}{m:02}{d:02}T{h:02}{mi:02}{s:02}Z")
}

fn ics_text(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str(r"\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// One content line, folded at 75 octets as the format asks.
fn fold(line: &str, out: &mut String) {
    let mut count = 0;
    for c in line.chars() {
        let n = c.len_utf8();
        if count + n > 75 {
            out.push_str("\r\n ");
            count = 1;
        }
        out.push(c);
        count += n;
    }
    out.push_str("\r\n");
}

/// The shows that have a date, as an iCalendar file (`.ics`). `now_secs` stamps the file.
pub fn to_ics(shows: &[Show], now_secs: i64) -> String {
    let mut out = String::new();
    fold("BEGIN:VCALENDAR", &mut out);
    fold("VERSION:2.0", &mut out);
    fold("PRODID:-//SnapEye//Studio//EN", &mut out);
    fold("CALSCALE:GREGORIAN", &mut out);
    for s in shows {
        let Some(start) = s.starts_at else { continue };
        fold("BEGIN:VEVENT", &mut out);
        fold(&format!("UID:{}@snapeye.local", ics_text(&s.id)), &mut out);
        fold(&format!("DTSTAMP:{}", stamp(now_secs)), &mut out);
        fold(&format!("DTSTART:{}", stamp(start)), &mut out);
        let mins = s.duration_min.unwrap_or(60).max(1);
        fold(
            &format!("DTEND:{}", stamp(start + i64::from(mins) * 60)),
            &mut out,
        );
        fold(&format!("SUMMARY:{}", ics_text(&s.title)), &mut out);
        let mut desc = s.description.clone();
        if !s.notes.is_empty() {
            if !desc.is_empty() {
                desc.push('\n');
            }
            desc.push_str(&s.notes);
        }
        if !desc.is_empty() {
            fold(&format!("DESCRIPTION:{}", ics_text(&desc)), &mut out);
        }
        fold("END:VEVENT", &mut out);
    }
    fold("END:VCALENDAR", &mut out);
    out
}

// ----- pre-flight -----

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub status: CheckStatus,
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputMode {
    Stream,
    Record,
    #[default]
    Both,
}

impl OutputMode {
    fn streams(self) -> bool {
        self != OutputMode::Record
    }
    fn records(self) -> bool {
        self != OutputMode::Stream
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DestinationInfo {
    pub id: Id,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub key_present: bool,
}

/// What only the host can know, handed over before going live.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PreflightInputs {
    #[serde(default)]
    pub mode: OutputMode,
    #[serde(default)]
    pub destinations: Vec<DestinationInfo>,
    #[serde(default)]
    pub disk_free_bytes: Option<u64>,
    /// How fast the recording writes (kilobits per second).
    #[serde(default)]
    pub record_kbps: Option<u32>,
    /// How long the show is expected to run, for the disk estimate.
    #[serde(default)]
    pub expected_minutes: Option<u32>,
    /// The loudest recent level of the mix, in dB (full scale is 0).
    #[serde(default)]
    pub audio_peak_db: Option<f32>,
    /// Which camera-like sources are delivering pictures now.
    #[serde(default)]
    pub sources_live: BTreeMap<Id, bool>,
    /// The measured upload speed and what the stream needs (kilobits per second).
    #[serde(default)]
    pub upload_kbps: Option<u32>,
    #[serde(default)]
    pub stream_kbps: Option<u32>,
}

/// The facts the engine itself has.
pub struct PreflightFacts<'a> {
    pub program: Option<&'a Id>,
    pub preview: Option<&'a Id>,
    /// Camera-like sources (camera, phone, NDI, screen, window) by id, and the scenes using each.
    pub live_sources: Vec<(Id, String, Vec<Id>)>,
    pub problems: Vec<String>,
    pub show_minutes: Option<u32>,
}

fn c(id: &'static str, status: CheckStatus, title: &str, detail: String) -> Check {
    Check {
        id,
        status,
        title: title.into(),
        detail,
    }
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// The pre-flight list: each check passes, warns or fails, in plain words.
pub fn preflight(inputs: Option<&PreflightInputs>, f: &PreflightFacts) -> Vec<Check> {
    use CheckStatus::*;
    let none = PreflightInputs::default();
    let known = inputs.is_some();
    let i = inputs.unwrap_or(&none);
    let mut out = Vec::new();
    let mode = i.mode;

    // 1. something on the program
    out.push(match f.program {
        Some(p) => c(
            "program",
            Pass,
            "Picture on the program",
            format!("'{p}' is on the program."),
        ),
        None => c(
            "program",
            Fail,
            "Picture on the program",
            "Nothing is on the program yet. Take a scene first.".into(),
        ),
    });

    // 2. destinations and keys
    if mode.streams() {
        let on: Vec<&DestinationInfo> = i.destinations.iter().filter(|d| d.enabled).collect();
        out.push(if !known || i.destinations.is_empty() {
            c(
                "destinations",
                Fail,
                "Where it goes",
                "No destination is set up. Add one in Destinations.".into(),
            )
        } else if on.is_empty() {
            c(
                "destinations",
                Fail,
                "Where it goes",
                "Every destination is turned off. Turn one on.".into(),
            )
        } else {
            let names: Vec<String> = on
                .iter()
                .map(|d| {
                    if d.name.is_empty() {
                        d.id.clone()
                    } else {
                        d.name.clone()
                    }
                })
                .collect();
            c(
                "destinations",
                Pass,
                "Where it goes",
                format!("Going to {}.", names.join(", ")),
            )
        });
        let missing: Vec<String> = on
            .iter()
            .filter(|d| !d.key_present)
            .map(|d| {
                if d.name.is_empty() {
                    d.id.clone()
                } else {
                    d.name.clone()
                }
            })
            .collect();
        if !on.is_empty() {
            out.push(if missing.is_empty() {
                c(
                    "keys",
                    Pass,
                    "Stream keys",
                    "Every destination that is on has its key.".into(),
                )
            } else {
                c(
                    "keys",
                    Fail,
                    "Stream keys",
                    format!(
                        "{} has no stream key. Paste it in Destinations.",
                        missing.join(", ")
                    ),
                )
            });
        }
    } else {
        out.push(c(
            "destinations",
            Pass,
            "Where it goes",
            "Recording only: no stream destination is needed.".into(),
        ));
    }

    // 3. disk
    if mode.records() {
        out.push(match (i.disk_free_bytes, i.record_kbps) {
            (Some(free), Some(kbps)) => {
                let minutes = i.expected_minutes.or(f.show_minutes).unwrap_or(60);
                let need = (u64::from(kbps) * 7_500 * u64::from(minutes)).max(1);
                if free < need {
                    c(
                        "disk",
                        Fail,
                        "Space for the recording",
                        format!(
                            "{} is free but about {} is needed for {minutes} minutes.",
                            gb(free),
                            gb(need)
                        ),
                    )
                } else if free < need * 2 {
                    c(
                        "disk",
                        Warn,
                        "Space for the recording",
                        format!(
                            "{} is free; about {} is needed for {minutes} minutes, so it is tight.",
                            gb(free),
                            gb(need)
                        ),
                    )
                } else {
                    c(
                        "disk",
                        Pass,
                        "Space for the recording",
                        format!(
                            "{} is free; about {} is needed for {minutes} minutes.",
                            gb(free),
                            gb(need)
                        ),
                    )
                }
            }
            _ => c(
                "disk",
                Warn,
                "Space for the recording",
                "Free space is not known yet.".into(),
            ),
        });
    }

    // 4. sound
    out.push(match i.audio_peak_db {
        Some(db) if db < -60.0 => c(
            "audio",
            Fail,
            "Sound in the mix",
            "No sound is reaching the mix. Check the microphone and that it is not muted.".into(),
        ),
        Some(db) if db < -40.0 => c(
            "audio",
            Warn,
            "Sound in the mix",
            format!("The mix is very quiet (peak {db:.0} dB). Raise a level or speak up."),
        ),
        Some(db) => c(
            "audio",
            Pass,
            "Sound in the mix",
            format!("Sound is reaching the mix (peak {db:.0} dB)."),
        ),
        None => c(
            "audio",
            Warn,
            "Sound in the mix",
            "The sound level is not known yet.".into(),
        ),
    });

    // 5. cameras
    let on_air = |scenes: &Vec<Id>| {
        scenes
            .iter()
            .any(|s| Some(s) == f.program || Some(s) == f.preview)
    };
    let mut down: Vec<String> = Vec::new();
    let mut down_air: Vec<String> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    for (id, name, scenes) in &f.live_sources {
        match i.sources_live.get(id) {
            Some(true) => {}
            Some(false) => {
                if on_air(scenes) {
                    down_air.push(name.clone());
                } else {
                    down.push(name.clone());
                }
            }
            None => unknown.push(name.clone()),
        }
    }
    out.push(if f.live_sources.is_empty() {
        c(
            "cameras",
            Pass,
            "Cameras",
            "No camera or capture source is used.".into(),
        )
    } else if !down_air.is_empty() {
        c(
            "cameras",
            Fail,
            "Cameras",
            format!(
                "{} on the program or preview is not sending a picture.",
                down_air.join(", ")
            ),
        )
    } else if !down.is_empty() {
        c(
            "cameras",
            Warn,
            "Cameras",
            format!(
                "{} is not sending a picture (not on air now).",
                down.join(", ")
            ),
        )
    } else if !unknown.is_empty() {
        c(
            "cameras",
            Warn,
            "Cameras",
            format!("Not checked yet: {}.", unknown.join(", ")),
        )
    } else {
        c(
            "cameras",
            Pass,
            "Cameras",
            "Every camera is sending a picture.".into(),
        )
    });

    // 6. network
    if mode.streams() {
        out.push(match (i.upload_kbps, i.stream_kbps) {
            (Some(up), Some(need)) if up < need => c("network", Fail, "Upload speed", format!("Upload is {} Mbps but the stream needs {} Mbps. Lower the quality or use a faster connection.", mbps(up), mbps(need))),
            (Some(up), Some(need)) if u64::from(up) < u64::from(need) * 3 / 2 => c("network", Warn, "Upload speed", format!("Upload is {} Mbps for a {} Mbps stream: it works only if nothing else uses the connection.", mbps(up), mbps(need))),
            (Some(up), Some(need)) => c("network", Pass, "Upload speed", format!("Upload is {} Mbps for a {} Mbps stream.", mbps(up), mbps(need))),
            _ => c("network", Warn, "Upload speed", "The upload speed has not been measured.".into()),
        });
    }

    // 7. the project itself
    out.push(match f.problems.first() {
        None => c(
            "project",
            Pass,
            "Show set-up",
            "Scenes, cues and titles line up.".into(),
        ),
        Some(p) => c(
            "project",
            Warn,
            "Show set-up",
            format!(
                "{p}{}",
                if f.problems.len() > 1 {
                    format!(" (and {} more)", f.problems.len() - 1)
                } else {
                    String::new()
                }
            ),
        ),
    });
    out
}

fn mbps(kbps: u32) -> String {
    format!("{:.1}", f64::from(kbps) / 1000.0)
}
