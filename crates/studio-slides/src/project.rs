//! The presentation project file: versioned JSON holding decks, songs, playlists, looks and the
//! song usage log. Older versions are migrated on load; newer ones are refused with a clear error.

use serde::{Deserialize, Serialize};

use crate::model::*;

pub const CURRENT_VERSION: u32 = 2;

#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("not a presentation project: {0}")]
    Parse(String),
    #[error(
        "this project was saved by a newer SnapEye (format {found}, this build reads up to {max})"
    )]
    TooNew { found: u32, max: u32 },
}

/// One use of a song, for the usage report the church sends to its licensing body.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageEntry {
    pub song: String,
    pub title: String,
    pub ccli_number: Option<String>,
    /// Seconds since the Unix epoch, supplied by the caller (this crate reads no clock).
    pub at: u64,
}

/// A Bible file the user added (`BOOK chapter:verse text`, one verse per line), kept in their project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UserBible {
    pub id: String,
    pub name: String,
    pub rights: String,
    pub text: String,
}

impl UserBible {
    pub fn parse(&self) -> Result<crate::scripture::Translation, crate::scripture::ImportError> {
        crate::scripture::Translation::from_vpl(&self.id, &self.name, &self.rights, &self.text)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Library {
    #[serde(default)]
    pub bibles: Vec<UserBible>,
    #[serde(default)]
    pub decks: Vec<Deck>,
    #[serde(default)]
    pub songs: Vec<Song>,
    #[serde(default)]
    pub playlists: Vec<Playlist>,
    #[serde(default)]
    pub looks: Vec<Look>,
    #[serde(default)]
    pub usage: Vec<UsageEntry>,
}

#[derive(Serialize)]
struct FileOut<'a> {
    version: u32,
    #[serde(flatten)]
    library: &'a Library,
}

pub fn to_json(lib: &Library) -> String {
    serde_json::to_string_pretty(&FileOut {
        version: CURRENT_VERSION,
        library: lib,
    })
    .expect("serialise")
}

pub fn from_json(s: &str) -> Result<Library, ProjectError> {
    let mut v: serde_json::Value =
        serde_json::from_str(s).map_err(|e| ProjectError::Parse(e.to_string()))?;
    let version = v.get("version").and_then(|x| x.as_u64()).unwrap_or(1) as u32;
    if version > CURRENT_VERSION {
        return Err(ProjectError::TooNew {
            found: version,
            max: CURRENT_VERSION,
        });
    }
    migrate(&mut v, version);
    let lib: Library = serde_json::from_value(v).map_err(|e| ProjectError::Parse(e.to_string()))?;
    // fonts a deck carried are made available to the renderer as soon as the project is open
    for d in &lib.decks {
        crate::render::register_fonts(&d.embedded_fonts);
    }
    Ok(lib)
}

/// v1 kept songs as `lyrics` (one string with blank-line separated parts) and had no usage log or
/// looks; v2 has sections.
fn migrate(v: &mut serde_json::Value, from: u32) {
    if from < 2 {
        if let Some(songs) = v.get_mut("songs").and_then(|s| s.as_array_mut()) {
            for s in songs {
                if let Some(lyrics) = s.get("lyrics").and_then(|l| l.as_str()).map(str::to_owned) {
                    let parts: Vec<Vec<String>> = lyrics
                        .split("\n\n")
                        .map(|p| p.lines().map(str::to_owned).collect::<Vec<_>>())
                        .filter(|p| !p.is_empty())
                        .collect();
                    s["sections"] =
                        serde_json::json!([{ "key": "v1", "name": "Verse 1", "parts": parts }]);
                    s.as_object_mut().expect("song object").remove("lyrics");
                }
            }
        }
    }
}

impl Library {
    pub fn log_usage(&mut self, song: &Song, at: u64) {
        self.usage.push(UsageEntry {
            song: song.id.clone(),
            title: song.title.clone(),
            ccli_number: song.ccli_number.clone(),
            at,
        });
    }

    /// CSV for reporting: title, number, count. SnapEye holds no licence for the user; this is a
    /// convenience list to report from.
    pub fn usage_csv(&self) -> String {
        let mut counts: std::collections::BTreeMap<(String, String), u32> = Default::default();
        for u in &self.usage {
            *counts
                .entry((u.title.clone(), u.ccli_number.clone().unwrap_or_default()))
                .or_default() += 1;
        }
        let mut out = String::from("title,ccli_number,times_used\n");
        for ((t, n), c) in counts {
            out.push_str(&format!("{},{},{}\n", csv_field(&t), csv_field(&n), c));
        }
        out
    }
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

/// The wording the UI shows next to the usage log.
pub const LICENCE_NOTICE: &str = "SnapEye does not hold a licence for you. Your church needs its own licence (for example CCLI) to display song lyrics. This log only lists what was shown so you can report it.";
