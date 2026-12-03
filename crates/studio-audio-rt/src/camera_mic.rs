//! Cameras with a microphone of their own (USB webcams, capture devices, a Mac's built-in camera):
//! the operating system lists the camera and the microphone as separate devices, so a camera's
//! microphone is found by name. The host then adds it as a mixer input with the same id as the
//! camera source, so the source's recording file carries its sound.

/// Words that say what a device is, not which device it is.
const GENERIC: &[&str] = &[
    "microphone",
    "mic",
    "mics",
    "camera",
    "cam",
    "webcam",
    "usb",
    "audio",
    "input",
    "array",
    "digital",
    "integrated",
    "built",
    "in",
    "builtin",
    "internal",
    "the",
    "and",
    "with",
    "hd",
    "fhd",
    "pro",
    "video",
    "device",
    "default",
    "line",
    "capture",
    "stereo",
    "mono",
];

fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty() && !GENERIC.contains(t))
        .map(str::to_string)
        .collect()
}

/// The index in `inputs` of the microphone that belongs to the camera called `camera`, if one
/// shares a distinctive part of its name (a model number, a brand). `None` when nothing matches or
/// two microphones match equally well (better no sound than a guess).
pub fn match_camera_microphone(camera: &str, inputs: &[String]) -> Option<usize> {
    let cam = tokens(camera);
    if cam.is_empty() {
        return None;
    }
    let mut best: Option<(usize, usize)> = None;
    let mut tied = false;
    for (i, name) in inputs.iter().enumerate() {
        let t = tokens(name);
        let score = cam.iter().filter(|c| t.contains(c)).count();
        if score == 0 {
            continue;
        }
        match best {
            Some((_, s)) if score < s => {}
            Some((_, s)) if score == s => tied = true,
            _ => {
                best = Some((i, score));
                tied = false;
            }
        }
    }
    if tied {
        None
    } else {
        best.map(|(i, _)| i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_webcams_microphone_is_found_by_its_model() {
        let mics = names(&[
            "MacBook Pro Microphone",
            "Microphone (HD Pro Webcam C920)",
            "Scarlett 2i2 USB",
        ]);
        assert_eq!(
            match_camera_microphone("HD Pro Webcam C920", &mics),
            Some(1)
        );
        assert_eq!(
            match_camera_microphone("Logitech BRIO", &names(&["Microphone (BRIO)"])),
            Some(0)
        );
    }

    #[test]
    fn no_shared_name_means_no_microphone() {
        let mics = names(&["MacBook Pro Microphone", "External Microphone"]);
        assert_eq!(match_camera_microphone("FaceTime HD Camera", &mics), None);
        assert_eq!(match_camera_microphone("", &mics), None);
    }

    #[test]
    fn two_equally_good_matches_are_not_guessed() {
        let mics = names(&["USB Camera C270 Mic 1", "USB Camera C270 Mic 2"]);
        assert_eq!(match_camera_microphone("C270 USB Camera", &mics), None);
    }

    #[test]
    fn the_better_match_wins() {
        let mics = names(&["Elgato Cam Link 4K", "Elgato Wave 3"]);
        assert_eq!(
            match_camera_microphone("Elgato Cam Link 4K", &mics),
            Some(0)
        );
    }
}
