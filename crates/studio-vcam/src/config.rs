//! What the camera is asked to be: size, rate and mirroring, with conservative defaults.

/// Pixel layout of ring frames. The ring always carries BGRA, which is what Media Foundation,
/// CoreMediaIO and v4l2 (via a cheap conversion) take most easily.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VcamFormat {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl VcamFormat {
    pub const DEFAULT: VcamFormat = VcamFormat {
        width: 1280,
        height: 720,
        fps: 30,
    };
    pub const MAX: VcamFormat = VcamFormat {
        width: 1920,
        height: 1080,
        fps: 60,
    };

    pub fn frame_bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    /// Frame interval in microseconds.
    pub fn interval_us(&self) -> u64 {
        1_000_000 / u64::from(self.fps.max(1))
    }

    /// The nearest legal format: even sizes (video encoders and V4L2 want them), at least 160x90,
    /// at most 1080p60.
    pub fn clamped(self) -> VcamFormat {
        let even = |v: u32, lo: u32, hi: u32| (v.clamp(lo, hi)) & !1;
        VcamFormat {
            width: even(self.width, 160, Self::MAX.width),
            height: even(self.height, 90, Self::MAX.height),
            fps: self.fps.clamp(1, Self::MAX.fps),
        }
    }

    /// Common sizes offered in the UI, up to the cap.
    pub fn presets() -> [VcamFormat; 5] {
        [
            VcamFormat {
                width: 640,
                height: 360,
                fps: 30,
            },
            VcamFormat {
                width: 1280,
                height: 720,
                fps: 30,
            },
            VcamFormat {
                width: 1280,
                height: 720,
                fps: 60,
            },
            VcamFormat {
                width: 1920,
                height: 1080,
                fps: 30,
            },
            VcamFormat {
                width: 1920,
                height: 1080,
                fps: 60,
            },
        ]
    }
}

/// Mirror and flip, for apps that mirror their own preview and for upside-down mounts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mirror {
    pub horizontal: bool,
    pub vertical: bool,
}

/// Which SnapEye output feeds the camera.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VcamSource {
    Program,
    Preview,
    /// A saved custom layout, by name.
    Layout(String),
    SlidesOnly,
    /// The Windows quick mode: screen plus webcam overlay.
    QuickOverlay,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VcamConfig {
    pub name: String,
    pub format: VcamFormat,
    pub mirror: Mirror,
    pub source: VcamSource,
}

impl Default for VcamConfig {
    fn default() -> Self {
        VcamConfig {
            name: "SnapEye Camera".into(),
            format: VcamFormat::DEFAULT,
            mirror: Mirror::default(),
            source: VcamSource::Program,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_conservative() {
        let d = VcamConfig::default();
        assert_eq!(
            (d.format.width, d.format.height, d.format.fps),
            (1280, 720, 30)
        );
    }

    #[test]
    fn clamp_caps_at_1080p60_and_evens() {
        let c = VcamFormat {
            width: 3841,
            height: 2161,
            fps: 144,
        }
        .clamped();
        assert_eq!(c, VcamFormat::MAX);
        let c = VcamFormat {
            width: 641,
            height: 361,
            fps: 0,
        }
        .clamped();
        assert_eq!((c.width, c.height, c.fps), (640, 360, 1));
        assert!(
            VcamFormat {
                width: 1,
                height: 1,
                fps: 30
            }
            .clamped()
            .width
                >= 160
        );
    }

    #[test]
    fn presets_are_legal() {
        for p in VcamFormat::presets() {
            assert_eq!(p, p.clamped());
        }
    }
}
