//! SnapEye accelerator names to X11 keysyms and to the names the desktop portal's
//! GlobalShortcuts interface uses. Pure data, so it is tested on every OS.

use snapeye_core::hotkey::Hotkey;

/// X11 keysym for a key name as stored in [`Hotkey::key`] (already upper-case).
pub fn keysym(key: &str) -> Option<u32> {
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_digit() {
            return Some(c as u32);
        }
        if c.is_ascii_uppercase() {
            return Some(c.to_ascii_lowercase() as u32);
        }
    }
    if let Some(n) = key.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0xffbd + n); // XK_F1 = 0xffbe
        }
    }
    Some(match key {
        "PRINTSCREEN" | "PRTSC" => 0xff61,
        "SPACE" => 0x20,
        "ENTER" | "RETURN" => 0xff0d,
        "ESC" | "ESCAPE" => 0xff1b,
        "TAB" => 0xff09,
        "INSERT" => 0xff63,
        "DELETE" => 0xffff,
        "HOME" => 0xff50,
        "END" => 0xff57,
        "PAGEUP" => 0xff55,
        "PAGEDOWN" => 0xff56,
        "LEFT" => 0xff51,
        "UP" => 0xff52,
        "RIGHT" => 0xff53,
        "DOWN" => 0xff54,
        _ => return None,
    })
}

/// The xkb key name the portal wants after the modifiers (`CTRL+SHIFT+4`, `CTRL+a`, `Print`).
fn portal_key(key: &str) -> Option<String> {
    keysym(key)?;
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Some(c.to_ascii_lowercase().to_string());
    }
    Some(
        match key {
            "PRINTSCREEN" | "PRTSC" => "Print",
            "SPACE" => "space",
            "ENTER" | "RETURN" => "Return",
            "ESC" | "ESCAPE" => "Escape",
            "TAB" => "Tab",
            "INSERT" => "Insert",
            "DELETE" => "Delete",
            "HOME" => "Home",
            "END" => "End",
            "PAGEUP" => "Page_Up",
            "PAGEDOWN" => "Page_Down",
            "LEFT" => "Left",
            "UP" => "Up",
            "RIGHT" => "Right",
            "DOWN" => "Down",
            f => f, // F1..F24 keep their names
        }
        .to_string(),
    )
}

/// The shortcut in the portal's `preferred_trigger` notation, for example `CTRL+SHIFT+4`.
pub fn portal_trigger(h: &Hotkey) -> Option<String> {
    let mut parts = Vec::new();
    for (on, name) in [
        (h.mods.ctrl, "CTRL"),
        (h.mods.alt, "ALT"),
        (h.mods.shift, "SHIFT"),
        (h.mods.meta, "LOGO"),
    ] {
        if on {
            parts.push(name.to_string());
        }
    }
    parts.push(portal_key(&h.key)?);
    Some(parts.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keysyms_match_xlib() {
        assert_eq!(keysym("4"), Some(0x34));
        assert_eq!(keysym("A"), Some(0x61));
        assert_eq!(keysym("F1"), Some(0xffbe));
        assert_eq!(keysym("F12"), Some(0xffc9));
        assert_eq!(keysym("F25"), None);
        assert_eq!(keysym("PRINTSCREEN"), Some(0xff61));
        assert_eq!(keysym("NOPE"), None);
    }

    #[test]
    fn portal_triggers() {
        let t = |s: &str| portal_trigger(&s.parse().unwrap());
        assert_eq!(t("ctrl+shift+4").as_deref(), Some("CTRL+SHIFT+4"));
        assert_eq!(t("super+alt+a").as_deref(), Some("ALT+LOGO+a"));
        assert_eq!(t("ctrl+printscreen").as_deref(), Some("CTRL+Print"));
        assert_eq!(t("F9").as_deref(), Some("F9"));
    }

    #[test]
    fn default_hotkeys_all_map() {
        let s = snapeye_core::Settings::default();
        for h in [
            &s.hotkeys.screen,
            &s.hotkeys.region,
            &s.hotkeys.window,
            &s.hotkeys.record,
        ] {
            assert!(keysym(&h.key).is_some());
            assert!(portal_trigger(h).is_some());
        }
    }
}
