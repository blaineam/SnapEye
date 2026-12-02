use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// Win / Super / Cmd.
    pub meta: bool,
}

/// A parsed accelerator such as `Ctrl+Shift+4`. In JSON it is just that string.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub mods: Modifiers,
    pub key: String,
}

impl Serialize for Hotkey {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Hotkey {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

impl FromStr for Hotkey {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        let mut mods = Modifiers {
            ctrl: false,
            shift: false,
            alt: false,
            meta: false,
        };
        let mut key: Option<String> = None;
        for part in s.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => mods.ctrl = true,
                "shift" => mods.shift = true,
                "alt" | "option" => mods.alt = true,
                "win" | "super" | "meta" | "cmd" => mods.meta = true,
                "" => return Err(Error::InvalidHotkey(s.into())),
                k => {
                    if key.replace(k.to_ascii_uppercase()).is_some() {
                        return Err(Error::InvalidHotkey(s.into()));
                    }
                }
            }
        }
        match key {
            Some(key) if mods.ctrl || mods.alt || mods.meta || key.starts_with('F') => {
                Ok(Hotkey { mods, key })
            }
            _ => Err(Error::InvalidHotkey(s.into())),
        }
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let m = &self.mods;
        for (on, name) in [
            (m.ctrl, "Ctrl"),
            (m.shift, "Shift"),
            (m.alt, "Alt"),
            (m.meta, "Super"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        write!(f, "{}", self.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_roundtrips() {
        let h: Hotkey = "ctrl+shift+4".parse().unwrap();
        assert_eq!(h.to_string(), "Ctrl+Shift+4");
    }

    #[test]
    fn is_a_plain_string_in_json() {
        let h: Hotkey = "ctrl+shift+4".parse().unwrap();
        assert_eq!(serde_json::to_string(&h).unwrap(), "\"Ctrl+Shift+4\"");
        let back: Hotkey = serde_json::from_str("\"Alt+F9\"").unwrap();
        assert_eq!(back.to_string(), "Alt+F9");
        assert!(serde_json::from_str::<Hotkey>("\"A\"").is_err());
    }

    #[test]
    fn rejects_bare_letter_and_double_key() {
        assert!("A".parse::<Hotkey>().is_err());
        assert!("Shift+A".parse::<Hotkey>().is_err());
        assert!("Ctrl+A+B".parse::<Hotkey>().is_err());
        assert!("F9".parse::<Hotkey>().is_ok());
    }
}
