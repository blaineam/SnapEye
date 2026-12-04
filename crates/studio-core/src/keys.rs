//! Keyboard cue input: a map from key chords to control ids of the protocol. The host reports a
//! chord ("Ctrl+Shift+F5", " " for space); the map turns it into a press on any [`Surface`]. The
//! map is JSON, so an operator can rebind it, and it refuses two bindings for one chord.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::time::Micros;
use crate::ui::{PressError, Surface};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyBinding {
    /// A chord as written by a person: `Space`, `Enter`, `F5`, `Ctrl+1`, `shift + a`.
    pub chord: String,
    /// The control id to press (see `design/STUDIO-PROTOCOL.md`).
    pub press: String,
    #[serde(default)]
    pub arg: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyMap {
    pub bindings: Vec<KeyBinding>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum KeyError {
    #[error("'{0}' is not a key chord")]
    BadChord(String),
    #[error("'{0}' is bound twice")]
    Duplicate(String),
    #[error("the key map is not valid JSON: {0}")]
    Json(String),
}

/// Put a chord in one canonical spelling: modifiers in the order Ctrl, Alt, Shift, Meta, then the
/// key (single letters upper case, names with a leading capital). `None` when it is not a chord.
pub fn normalise(chord: &str) -> Option<String> {
    if chord == " " {
        return Some("Space".into());
    }
    let parts: Vec<&str> = chord.split('+').map(str::trim).collect();
    let (key, mods) = parts.split_last()?;
    if key.is_empty() {
        return None;
    }
    let mut flags = [false; 4];
    for m in mods {
        match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => flags[0] = true,
            "alt" | "option" => flags[1] = true,
            "shift" => flags[2] = true,
            "meta" | "cmd" | "command" | "win" | "super" => flags[3] = true,
            _ => return None,
        }
    }
    let key = if key.chars().count() == 1 {
        key.to_uppercase()
    } else {
        let mut c = key.chars();
        let first = c.next()?.to_uppercase().collect::<String>();
        format!("{first}{}", c.as_str().to_lowercase())
    };
    let mut out = String::new();
    for (on, name) in flags.iter().zip(["Ctrl", "Alt", "Shift", "Meta"]) {
        if *on {
            out.push_str(name);
            out.push('+');
        }
    }
    out.push_str(&key);
    Some(out)
}

impl KeyMap {
    /// Build a map, refusing unreadable chords and a chord bound twice.
    pub fn new(bindings: Vec<KeyBinding>) -> Result<Self, KeyError> {
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        for b in bindings {
            let chord = normalise(&b.chord).ok_or_else(|| KeyError::BadChord(b.chord.clone()))?;
            if !seen.insert(chord.clone()) {
                return Err(KeyError::Duplicate(chord));
            }
            out.push(KeyBinding { chord, ..b });
        }
        Ok(Self { bindings: out })
    }

    pub fn from_json(s: &str) -> Result<Self, KeyError> {
        let raw: Self = serde_json::from_str(s).map_err(|e| KeyError::Json(e.to_string()))?;
        Self::new(raw.bindings)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// What a studio operator expects with no setup: Space takes, Enter goes to the next cue,
    /// Backspace goes back, `1`-`9` put the Nth scene in preview.
    pub fn defaults(scene_ids: &[String]) -> Self {
        let mut b = vec![
            ("Space", "take"),
            ("Enter", "go"),
            ("Backspace", "back"),
            ("Escape", "hide_titles"),
            ("Ctrl+R", "record"),
            ("Ctrl+P", "media_toggle"),
            ("Ctrl+B", "bug_enable"),
            ("Ctrl+H", "pause"),
            ("Ctrl+Shift+P", "media_restart"),
            ("Ctrl+.", "media_stop"),
        ]
        .into_iter()
        .map(|(c, p)| KeyBinding {
            chord: c.into(),
            press: p.into(),
            arg: None,
        })
        .collect::<Vec<_>>();
        for (i, id) in scene_ids.iter().take(9).enumerate() {
            b.push(KeyBinding {
                chord: (i + 1).to_string(),
                press: format!("preview:{id}"),
                arg: None,
            });
        }
        Self::new(b).unwrap_or(Self {
            bindings: Vec::new(),
        })
    }

    pub fn lookup(&self, chord: &str) -> Option<&KeyBinding> {
        let c = normalise(chord)?;
        self.bindings.iter().find(|b| b.chord == c)
    }

    /// Press the control bound to `chord`. `Ok(false)` when the chord is not bound (the host may
    /// keep it for something else); a bound control the surface refuses is an error.
    pub fn handle(
        &self,
        surface: &mut dyn Surface,
        now: Micros,
        chord: &str,
    ) -> Result<bool, PressError> {
        match self.lookup(chord) {
            None => Ok(false),
            Some(b) => surface.press(now, &b.press, b.arg.as_ref()).map(|()| true),
        }
    }

    /// The bound presses a surface does not offer as controls (a map that points at nothing).
    pub fn unknown_in(&self, surface: &dyn Surface) -> Vec<String> {
        let offered: std::collections::BTreeSet<String> =
            surface.state().controls.into_iter().map(|c| c.id).collect();
        self.bindings
            .iter()
            .filter(|b| !offered.contains(&b.press))
            .map(|b| b.press.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bind(c: &str, p: &str) -> KeyBinding {
        KeyBinding {
            chord: c.into(),
            press: p.into(),
            arg: None,
        }
    }

    #[test]
    fn chords_have_one_spelling() {
        assert_eq!(normalise(" ").as_deref(), Some("Space"));
        assert_eq!(
            normalise("shift + ctrl + a").as_deref(),
            Some("Ctrl+Shift+A")
        );
        assert_eq!(normalise("f5").as_deref(), Some("F5"));
        assert_eq!(normalise("Cmd+1").as_deref(), Some("Meta+1"));
        assert_eq!(normalise("Hyper+1"), None);
        assert_eq!(normalise("Ctrl+"), None);
        assert_eq!(normalise(""), None);
    }

    #[test]
    fn a_chord_bound_twice_or_unreadable_is_refused() {
        assert_eq!(
            KeyMap::new(vec![bind("ctrl+a", "x"), bind("Ctrl+A", "y")]),
            Err(KeyError::Duplicate("Ctrl+A".into()))
        );
        assert!(matches!(
            KeyMap::new(vec![bind("Hyper+q", "x")]),
            Err(KeyError::BadChord(_))
        ));
        assert!(KeyMap::from_json("{").is_err());
    }

    #[test]
    fn json_round_trips_and_rebinding_works() {
        let m = KeyMap::new(vec![bind("f1", "take"), bind("Shift+f1", "cut")]).unwrap();
        assert_eq!(KeyMap::from_json(&m.to_json()).unwrap(), m);
        assert_eq!(m.lookup("F1").unwrap().press, "take");
        assert_eq!(m.lookup("shift+F1").unwrap().press, "cut");
        assert!(m.lookup("F2").is_none());
    }
}
