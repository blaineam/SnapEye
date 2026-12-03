//! The virtual microphone on Windows and macOS: SnapEye does not ship an audio driver (a signed
//! kernel driver on Windows, an Audio Server plug-in on macOS), so it sends the program audio to a
//! virtual audio cable the user installs, and the meeting app picks that cable's other end as its
//! microphone. This finds a known cable among the output devices and says what to do next.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cable {
    /// The output (render) device SnapEye sends program audio to.
    pub send_to: String,
    /// What the meeting app should pick as its microphone.
    pub pick_as_microphone: String,
    pub product: &'static str,
}

struct Known {
    product: &'static str,
    /// Lower-case fragment of the render device name.
    render: &'static str,
    /// Replacement turning the render name into the capture name.
    capture: Option<(&'static str, &'static str)>,
    platform: Platform,
}

const KNOWN: &[Known] = &[
    Known {
        product: "VB-CABLE",
        render: "cable input",
        capture: Some(("Input", "Output")),
        platform: Platform::Windows,
    },
    Known {
        product: "Virtual Audio Driver",
        render: "virtual audio driver",
        capture: None,
        platform: Platform::Windows,
    },
    Known {
        product: "VoiceMeeter",
        render: "voicemeeter input",
        capture: Some(("Input", "Output")),
        platform: Platform::Windows,
    },
    Known {
        product: "BlackHole",
        render: "blackhole",
        capture: None,
        platform: Platform::MacOs,
    },
    Known {
        product: "Loopback",
        render: "loopback audio",
        capture: None,
        platform: Platform::MacOs,
    },
    Known {
        product: "Soundflower",
        render: "soundflower",
        capture: None,
        platform: Platform::MacOs,
    },
    Known {
        product: "VB-CABLE",
        render: "vb-cable",
        capture: None,
        platform: Platform::MacOs,
    },
];

/// The first known cable among `output_devices` (names as the system lists them).
pub fn find_cable(platform: Platform, output_devices: &[String]) -> Option<Cable> {
    for k in KNOWN.iter().filter(|k| k.platform == platform) {
        if let Some(dev) = output_devices
            .iter()
            .find(|d| d.to_lowercase().contains(k.render))
        {
            let capture = match k.capture {
                Some((from, to)) => dev.replacen(from, to, 1),
                None => dev.clone(),
            };
            return Some(Cable {
                send_to: dev.clone(),
                pick_as_microphone: capture,
                product: k.product,
            });
        }
    }
    None
}

/// What the status line and the setup page say.
pub fn guidance(platform: Platform, found: Option<&Cable>) -> String {
    match (platform, found) {
        (_, Some(c)) => format!(
            "Program audio goes to \"{}\". In your meeting app choose \"{}\" as the microphone.",
            c.send_to, c.pick_as_microphone
        ),
        (Platform::Windows, None) => "Windows needs a virtual audio cable for a virtual microphone, and SnapEye does not install a driver. Install one you trust (VB-CABLE, or the open-source Virtual Audio Driver), then pick it here.".into(),
        (Platform::MacOs, None) => "macOS needs a virtual audio device for a virtual microphone. Install one you trust (BlackHole is free and open source), then pick it here.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn finds_vb_cable_and_maps_to_its_microphone() {
        let c = find_cable(
            Platform::Windows,
            &names(&["Speakers (Realtek)", "CABLE Input (VB-Audio Virtual Cable)"]),
        )
        .unwrap();
        assert_eq!(c.product, "VB-CABLE");
        assert_eq!(c.send_to, "CABLE Input (VB-Audio Virtual Cable)");
        assert_eq!(
            c.pick_as_microphone,
            "CABLE Output (VB-Audio Virtual Cable)"
        );
        assert!(guidance(Platform::Windows, Some(&c)).contains("CABLE Output"));
    }

    #[test]
    fn mac_and_missing() {
        let c = find_cable(
            Platform::MacOs,
            &names(&["MacBook Pro Speakers", "BlackHole 2ch"]),
        )
        .unwrap();
        assert_eq!(c.send_to, "BlackHole 2ch");
        assert!(find_cable(Platform::MacOs, &names(&["CABLE Input"])).is_none());
        assert!(find_cable(Platform::Windows, &names(&["Speakers"])).is_none());
        assert!(guidance(Platform::Windows, None).contains("does not install a driver"));
    }
}
