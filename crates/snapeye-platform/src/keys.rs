//! Mapping from SnapEye's accelerator names to Windows virtual-key codes and
//! `RegisterHotKey` modifier flags. Pure data, so it is tested on every OS.

use snapeye_core::hotkey::{Hotkey, Modifiers};

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
/// Don't fire repeatedly while the keys are held.
pub const MOD_NOREPEAT: u32 = 0x4000;

pub fn modifier_flags(m: &Modifiers) -> u32 {
    let mut f = MOD_NOREPEAT;
    if m.ctrl {
        f |= MOD_CONTROL;
    }
    if m.shift {
        f |= MOD_SHIFT;
    }
    if m.alt {
        f |= MOD_ALT;
    }
    if m.meta {
        f |= MOD_WIN;
    }
    f
}

/// Windows virtual-key code for a key name as stored in [`Hotkey::key`]
/// (already upper-case).
pub fn virtual_key(key: &str) -> Option<u32> {
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        // VK_0..VK_9 and VK_A..VK_Z equal their ASCII codes.
        if c.is_ascii_digit() || c.is_ascii_uppercase() {
            return Some(c as u32);
        }
    }
    if let Some(n) = key.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x6F + n); // VK_F1 = 0x70
        }
    }
    Some(match key {
        "PRINTSCREEN" | "PRTSC" => 0x2C,
        "SPACE" => 0x20,
        "ENTER" | "RETURN" => 0x0D,
        "ESC" | "ESCAPE" => 0x1B,
        "TAB" => 0x09,
        "INSERT" => 0x2D,
        "DELETE" => 0x2E,
        "HOME" => 0x24,
        "END" => 0x23,
        "PAGEUP" => 0x21,
        "PAGEDOWN" => 0x22,
        "LEFT" => 0x25,
        "UP" => 0x26,
        "RIGHT" => 0x27,
        "DOWN" => 0x28,
        _ => return None,
    })
}

pub fn registration(h: &Hotkey) -> Option<(u32, u32)> {
    Some((modifier_flags(&h.mods), virtual_key(&h.key)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_letters_and_function_keys() {
        assert_eq!(virtual_key("3"), Some(0x33));
        assert_eq!(virtual_key("A"), Some(0x41));
        assert_eq!(virtual_key("F1"), Some(0x70));
        assert_eq!(virtual_key("F12"), Some(0x7B));
        assert_eq!(virtual_key("F24"), Some(0x87));
        assert_eq!(virtual_key("F25"), None);
        assert_eq!(virtual_key("PRINTSCREEN"), Some(0x2C));
        assert_eq!(virtual_key("NOPE"), None);
    }

    #[test]
    fn default_hotkeys_all_register() {
        let s = snapeye_core::Settings::default();
        for h in [
            &s.hotkeys.screen,
            &s.hotkeys.region,
            &s.hotkeys.window,
            &s.hotkeys.record,
        ] {
            let (mods, vk) = registration(h).expect("mapped");
            assert_eq!(mods, MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT);
            assert!((0x33..=0x36).contains(&vk));
        }
    }
}
