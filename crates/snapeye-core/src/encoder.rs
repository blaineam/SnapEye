//! Choosing a video encoder: a GPU encoder when one works, the software encoder when none does.
//!
//! A free CI machine has no GPU encoder, so the real hardware path cannot be run there. What can
//! be tested is the decision: which candidate is tried first, what happens when one fails to
//! start, and that the recording is never refused just because a GPU encoder is broken. The
//! backend supplies an [`EncoderProbe`] (the real one asks the operating system; the tests use a
//! fake list).

use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncoderInfo {
    /// What the system calls it, for example "NVIDIA H.264 Encoder MFT".
    pub name: String,
    pub hardware: bool,
}

impl EncoderInfo {
    pub fn hardware(name: &str) -> Self {
        Self {
            name: name.into(),
            hardware: true,
        }
    }

    pub fn software(name: &str) -> Self {
        Self {
            name: name.into(),
            hardware: false,
        }
    }
}

/// What the backend can tell us about encoders and try out.
pub trait EncoderProbe {
    /// Every H.264 encoder the system offers, in any order.
    fn encoders(&mut self) -> Vec<EncoderInfo>;
    /// Try to start `encoder` at this size and frame rate. `Err` says why not.
    fn try_start(&mut self, encoder: &EncoderInfo) -> std::result::Result<(), String>;
}

/// The decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub chosen: EncoderInfo,
    /// Encoders tried first that did not start, with the reason.
    pub skipped: Vec<(String, String)>,
}

impl Selection {
    /// A note for the user when a GPU encoder was wanted and found, but did not work.
    pub fn warning(&self) -> Option<String> {
        if self.chosen.hardware || self.skipped.is_empty() {
            return None;
        }
        let first = &self.skipped[0];
        Some(format!(
            "the GPU encoder {} did not start ({}); recording with the software encoder instead",
            first.0, first.1
        ))
    }

    /// How to describe it in a summary.
    pub fn label(&self) -> String {
        if self.chosen.hardware {
            format!("H.264 (hardware: {})", self.chosen.name)
        } else {
            format!("H.264 (software: {})", self.chosen.name)
        }
    }
}

/// Lower is tried first among GPU encoders: the dedicated GPU vendors before integrated or
/// unknown ones. Only a preference; any that starts will do.
fn rank(name: &str) -> u8 {
    let n = name.to_ascii_lowercase();
    if n.contains("nvidia") || n.contains("nvenc") {
        0
    } else if n.contains("amd") || n.contains("radeon") {
        1
    } else if n.contains("intel") || n.contains("quick sync") {
        2
    } else {
        3
    }
}

/// Order the candidates: GPU encoders by preference (when wanted), then software ones.
pub fn order(mut all: Vec<EncoderInfo>, prefer_hardware: bool) -> Vec<EncoderInfo> {
    all.sort_by_key(|e| {
        (
            // GPU first when preferred, software first when not.
            e.hardware != prefer_hardware,
            if e.hardware { rank(&e.name) } else { 0 },
        )
    });
    // When software is asked for, a GPU encoder stays in the list as a last resort.
    all
}

/// Pick the first candidate that starts. Fails only when none do.
pub fn select(probe: &mut dyn EncoderProbe, prefer_hardware: bool) -> Result<Selection> {
    let candidates = order(probe.encoders(), prefer_hardware);
    if candidates.is_empty() {
        return Err(Error::Backend(
            "this computer has no H.264 video encoder".into(),
        ));
    }
    let mut skipped = Vec::new();
    for c in candidates {
        match probe.try_start(&c) {
            Ok(()) => return Ok(Selection { chosen: c, skipped }),
            Err(why) => skipped.push((c.name, why)),
        }
    }
    Err(Error::Backend(format!(
        "no video encoder would start: {}",
        skipped
            .iter()
            .map(|(n, w)| format!("{n}: {w}"))
            .collect::<Vec<_>>()
            .join("; ")
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A fake machine: a list of encoders, and which of them fail to start.
    struct Fake {
        list: Vec<EncoderInfo>,
        broken: HashMap<String, String>,
        tried: Vec<String>,
    }

    impl Fake {
        fn new(list: Vec<EncoderInfo>, broken: &[(&str, &str)]) -> Self {
            Self {
                list,
                broken: broken
                    .iter()
                    .map(|(a, b)| (a.to_string(), b.to_string()))
                    .collect(),
                tried: Vec::new(),
            }
        }
    }

    impl EncoderProbe for Fake {
        fn encoders(&mut self) -> Vec<EncoderInfo> {
            self.list.clone()
        }
        fn try_start(&mut self, e: &EncoderInfo) -> std::result::Result<(), String> {
            self.tried.push(e.name.clone());
            match self.broken.get(&e.name) {
                Some(why) => Err(why.clone()),
                None => Ok(()),
            }
        }
    }

    fn pc() -> Vec<EncoderInfo> {
        vec![
            EncoderInfo::software("Microsoft H.264 Encoder MFT"),
            EncoderInfo::hardware("Intel Quick Sync Video H.264 Encoder MFT"),
            EncoderInfo::hardware("NVIDIA H.264 Encoder MFT"),
            EncoderInfo::hardware("AMDh264Encoder"),
        ]
    }

    #[test]
    fn a_gpu_encoder_is_preferred_and_the_dedicated_vendors_come_first() {
        let mut f = Fake::new(pc(), &[]);
        let s = select(&mut f, true).unwrap();
        assert_eq!(s.chosen.name, "NVIDIA H.264 Encoder MFT");
        assert!(s.skipped.is_empty());
        assert_eq!(
            f.tried,
            ["NVIDIA H.264 Encoder MFT"],
            "nothing else is started needlessly"
        );
        assert_eq!(s.label(), "H.264 (hardware: NVIDIA H.264 Encoder MFT)");
        assert!(s.warning().is_none());
    }

    #[test]
    fn the_next_gpu_encoder_is_tried_when_the_first_fails() {
        let mut f = Fake::new(pc(), &[("NVIDIA H.264 Encoder MFT", "driver too old")]);
        let s = select(&mut f, true).unwrap();
        assert_eq!(s.chosen.name, "AMDh264Encoder");
        assert_eq!(s.skipped.len(), 1);
        assert!(
            s.warning().is_none(),
            "a GPU encoder is still in use, so nothing to warn about"
        );
    }

    #[test]
    fn falls_back_to_software_when_every_gpu_encoder_fails() {
        let mut f = Fake::new(
            pc(),
            &[
                ("NVIDIA H.264 Encoder MFT", "driver too old"),
                ("AMDh264Encoder", "no device"),
                ("Intel Quick Sync Video H.264 Encoder MFT", "busy"),
            ],
        );
        let s = select(&mut f, true).unwrap();
        assert!(!s.chosen.hardware);
        assert_eq!(s.skipped.len(), 3);
        let w = s.warning().unwrap();
        assert!(
            w.contains("NVIDIA") && w.contains("driver too old") && w.contains("software"),
            "{w}"
        );
        assert_eq!(s.label(), "H.264 (software: Microsoft H.264 Encoder MFT)");
    }

    #[test]
    fn software_is_used_straight_away_when_a_gpu_encoder_is_not_wanted() {
        let mut f = Fake::new(pc(), &[]);
        let s = select(&mut f, false).unwrap();
        assert!(!s.chosen.hardware);
        assert_eq!(f.tried.len(), 1, "no GPU encoder is even started");
        assert!(s.warning().is_none());
    }

    #[test]
    fn a_machine_with_no_gpu_encoder_just_uses_software() {
        let mut f = Fake::new(
            vec![EncoderInfo::software("Microsoft H.264 Encoder MFT")],
            &[],
        );
        let s = select(&mut f, true).unwrap();
        assert!(!s.chosen.hardware);
        assert!(s.skipped.is_empty());
        assert!(
            s.warning().is_none(),
            "nothing failed: there was simply no GPU encoder"
        );
    }

    #[test]
    fn a_gpu_encoder_is_the_last_resort_when_software_is_asked_for_but_broken() {
        let mut f = Fake::new(
            pc(),
            &[("Microsoft H.264 Encoder MFT", "disabled by policy")],
        );
        let s = select(&mut f, false).unwrap();
        assert!(s.chosen.hardware);
        assert_eq!(s.skipped[0].0, "Microsoft H.264 Encoder MFT");
    }

    #[test]
    fn fails_with_every_reason_when_nothing_starts() {
        let mut f = Fake::new(
            vec![
                EncoderInfo::hardware("NVIDIA H.264 Encoder MFT"),
                EncoderInfo::software("Microsoft H.264 Encoder MFT"),
            ],
            &[
                ("NVIDIA H.264 Encoder MFT", "a"),
                ("Microsoft H.264 Encoder MFT", "b"),
            ],
        );
        let e = select(&mut f, true).unwrap_err().to_string();
        assert!(
            e.contains("NVIDIA H.264 Encoder MFT: a")
                && e.contains("Microsoft H.264 Encoder MFT: b"),
            "{e}"
        );
        assert!(select(&mut Fake::new(vec![], &[]), true).is_err());
    }

    #[test]
    fn ordering_is_stable_for_equal_candidates() {
        let l = vec![
            EncoderInfo::hardware("Vendor A"),
            EncoderInfo::hardware("Vendor B"),
            EncoderInfo::software("S"),
        ];
        let names: Vec<_> = order(l, true).into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["Vendor A", "Vendor B", "S"]);
    }
}
