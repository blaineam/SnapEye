//! What each platform can and cannot do, in words the UI and docs show. Kept in code so the status
//! text and the docs cannot drift apart (a test pins the key claims).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Windows { build: u32 },
    MacOs,
    Linux { pipewire: bool, v4l2loopback: bool },
    Ios,
    Android,
    Browser,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capability {
    pub camera: bool,
    pub microphone: bool,
    /// One or two sentences for the status line.
    pub camera_text: String,
    pub microphone_text: String,
}

/// Windows 11 22H2 is build 22621; the Media Foundation virtual camera API needs it.
pub const WIN_MF_VCAM_MIN_BUILD: u32 = 22621;

pub fn capability(os: Os) -> Capability {
    let c = |camera, microphone, ct: &str, mt: &str| Capability {
        camera,
        microphone,
        camera_text: ct.into(),
        microphone_text: mt.into(),
    };
    match os {
        Os::Windows { build } if build >= WIN_MF_VCAM_MIN_BUILD => c(
            true,
            true,
            "Virtual camera works on this Windows 11 (no driver is installed). Apps that only list DirectShow cameras may not see it.",
            "Needs a virtual audio cable you install yourself (for example VB-CABLE or Virtual Audio Driver). SnapEye sends the program audio to its input; pick its output as the microphone in your meeting app.",
        ),
        Os::Windows { .. } => c(
            false,
            true,
            "The virtual camera needs Windows 11 22H2 or newer. On older Windows use OBS Virtual Camera next to SnapEye (SnapEye will not install an unsigned driver).",
            "Needs a virtual audio cable you install yourself (for example VB-CABLE or Virtual Audio Driver). SnapEye sends the program audio to its input; pick its output as the microphone in your meeting app.",
        ),
        Os::MacOs => c(
            true,
            true,
            "Virtual camera uses a macOS camera extension; macOS asks you to approve it once in System Settings.",
            "Needs a virtual audio device you install yourself (for example BlackHole). SnapEye sends the program audio to it; pick it as the microphone in your meeting app.",
        ),
        Os::Linux { pipewire, v4l2loopback } => c(
            pipewire || v4l2loopback,
            true,
            match (pipewire, v4l2loopback) {
                (true, true) => "Virtual camera uses PipeWire; browsers and apps that only read /dev/video get it through v4l2loopback too.",
                (true, false) => "Virtual camera uses PipeWire. Apps that only read /dev/video need the v4l2loopback module.",
                (false, true) => "Virtual camera uses the v4l2loopback module.",
                (false, false) => "Install PipeWire or the v4l2loopback module to get a virtual camera.",
            },
            "Virtual microphone is a PipeWire or PulseAudio virtual source that SnapEye creates and removes itself.",
        ),
        Os::Ios | Os::Android => c(
            false,
            false,
            "A virtual camera is not possible on phones and tablets: the system does not allow apps to add cameras.",
            "A virtual microphone is not possible on phones and tablets.",
        ),
        Os::Browser => c(
            false,
            false,
            "A virtual camera is not possible from a web page. Use the SnapEye desktop app.",
            "A virtual microphone is not possible from a web page. Use the SnapEye desktop app.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phones_and_browser_say_no() {
        for os in [Os::Ios, Os::Android, Os::Browser] {
            let c = capability(os);
            assert!(!c.camera && !c.microphone);
            assert!(c.camera_text.contains("not possible"));
        }
    }

    #[test]
    fn windows_gate_is_22h2() {
        assert!(capability(Os::Windows { build: 22621 }).camera);
        assert!(!capability(Os::Windows { build: 19045 }).camera);
        assert!(capability(Os::Windows { build: 19045 })
            .camera_text
            .contains("OBS"));
        assert!(capability(Os::Windows { build: 26100 }).camera);
    }

    #[test]
    fn linux_routes() {
        assert!(
            !capability(Os::Linux {
                pipewire: false,
                v4l2loopback: false
            })
            .camera
        );
        assert!(
            capability(Os::Linux {
                pipewire: false,
                v4l2loopback: true
            })
            .camera
        );
        assert!(
            capability(Os::Linux {
                pipewire: true,
                v4l2loopback: false
            })
            .microphone
        );
    }
}
