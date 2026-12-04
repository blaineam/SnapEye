//! CMX3600 EDL export, for Resolve, Premiere and most other editors.
//!
//! Video only: each ISO file is a reel whose timecode matches the show clock, so a cut at 4 s
//! reads from 00:00:04:00 of the reel. Fades and dips become dissolves, wipes become `W001`.
//! Layout changes are written as `* LAYOUT` comments (an EDL cannot say "two cameras in tiles");
//! the program recording or the re-render reproduces the real picture.

use std::collections::BTreeMap;

use crate::edit::{EditList, Segment};
use crate::scene::Id;
use crate::time::{Fps, Micros};
use crate::transition::Transition;

#[derive(Clone, Debug)]
pub struct EdlOptions {
    pub title: String,
    /// Record timecode starts at this hour (01 is the convention).
    pub start_hour: u32,
    pub drop_frame: bool,
    /// Reel names for sources; others are derived from the source id.
    pub reels: BTreeMap<Id, String>,
}

impl Default for EdlOptions {
    fn default() -> Self {
        EdlOptions {
            title: "SnapEye Studio".into(),
            start_hour: 1,
            drop_frame: false,
            reels: BTreeMap::new(),
        }
    }
}

fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect::<String>()
        .to_uppercase()
}

/// Unique eight-character reel names for every source in the list.
pub fn reel_names(list: &EditList, opts: &EdlOptions) -> BTreeMap<Id, String> {
    let mut out: BTreeMap<Id, String> = BTreeMap::new();
    let mut used: Vec<String> = vec!["BL".into()];
    let ids: Vec<&Id> = list
        .events
        .iter()
        .filter_map(|e| e.source.as_ref())
        .collect();
    for id in ids {
        if out.contains_key(id) {
            continue;
        }
        let base = opts
            .reels
            .get(id)
            .map(|r| clean(r))
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| {
                let c = clean(id);
                if c.is_empty() {
                    "SRC".into()
                } else {
                    c
                }
            });
        let mut name = base.clone();
        let mut n = 2;
        while used.contains(&name) {
            let suffix = n.to_string();
            let keep = 8usize.saturating_sub(suffix.len()).min(base.len());
            name = format!("{}{}", &base[..keep], suffix);
            n += 1;
        }
        used.push(name.clone());
        out.insert(id.clone(), name);
    }
    out
}

pub fn to_cmx3600(list: &EditList, end: Micros, opts: &EdlOptions) -> String {
    let fps = list.fps;
    let reels = reel_names(list, opts);
    let tc = |t: Micros, offset: bool| {
        let mut frames = fps.frame_at(t);
        if offset {
            // An hour holds 107 892 drop-frame frames at 29.97, not 108 000.
            let hour = if opts.drop_frame && fps.supports_drop_frame() {
                107_892
            } else {
                3600 * fps.nominal() as u64
            };
            frames += opts.start_hour as u64 * hour;
        }
        fps.timecode(frames, opts.drop_frame)
    };
    let mut out = format!(
        "TITLE: {}\nFCM: {}\n\n",
        opts.title,
        if opts.drop_frame && fps.supports_drop_frame() {
            "DROP FRAME"
        } else {
            "NON-DROP FRAME"
        }
    );
    let reel_of = |s: &Segment| {
        s.source
            .as_ref()
            .and_then(|i| reels.get(i))
            .cloned()
            .unwrap_or_else(|| "BL".into())
    };
    let mut n = 0;
    let mut prev_reel = String::from("BL");
    for s in list.segments(end) {
        let (a, b) = (fps.frame_at(s.start), fps.frame_at(s.end));
        if b <= a {
            continue;
        }
        n += 1;
        let reel = reel_of(&s);
        let (sin, sout) = (tc(s.start, false), tc(s.end, false));
        let (rin, rout) = (tc(s.start, true), tc(s.end, true));
        let (kind, dur_frames) = match (&s.transition_in, n) {
            (_, 1)
            | (Transition::Cut, _)
            | (Transition::Stinger { .. }, _)
            | (Transition::Slide { .. }, _) => ("C".to_string(), 0),
            (Transition::Wipe { duration_us, .. }, _) => {
                ("W001".into(), frames_for(fps, *duration_us))
            }
            (t, _) => ("D".into(), frames_for(fps, t.duration_us())),
        };
        if dur_frames > 0 {
            // The outgoing shot is held for zero frames at the cut, then the transition begins.
            out.push_str(&format!(
                "{n:03}  {prev_reel:<8} V     {:<9}{sin} {sin} {rin} {rin}\n",
                "C"
            ));
            out.push_str(&format!(
                "{n:03}  {reel:<8} V     {:<5}{dur_frames:03} {sin} {sout} {rin} {rout}\n",
                kind
            ));
        } else {
            out.push_str(&format!(
                "{n:03}  {reel:<8} V     {:<9}{sin} {sout} {rin} {rout}\n",
                "C"
            ));
        }
        prev_reel = reel;
        if let Some(src) = &s.source {
            out.push_str(&format!("* FROM CLIP NAME: {src}\n"));
        }
        // Layouts cannot be written in an EDL: the shot is credited to the scene's source and each
        // layout change inside it is noted, so the editor can see where the picture changed.
        for lc in list
            .layout_events
            .iter()
            .filter(|l| l.scene == s.scene && l.at >= s.start && l.at < s.end)
        {
            out.push_str(&format!(
                "* LAYOUT {} {}F AT {}\n",
                lc.layout,
                fps.frame_at(lc.duration_us),
                tc(lc.at, true)
            ));
        }
        // Titles are drawn by the re-render; an EDL can only say when they went up and down.
        for te in list
            .title_events
            .iter()
            .filter(|e| e.at >= s.start && e.at < s.end)
        {
            let what = match (te.shown, te.template.is_empty()) {
                (true, _) => format!("TITLE {} UP", te.template),
                (false, true) => "TITLE ALL DOWN".to_string(),
                (false, false) => format!("TITLE {} DOWN", te.template),
            };
            out.push_str(&format!("* {what} AT {}\n", tc(te.at, true)));
        }
        for oe in list
            .overlay_events
            .iter()
            .filter(|e| e.at >= s.start && e.at < s.end)
        {
            out.push_str(&format!("* {} AT {}\n", oe.describe(), tc(oe.at, true)));
        }
        for be in list
            .bug_events
            .iter()
            .filter(|e| e.at >= s.start && e.at < s.end)
        {
            out.push_str(&format!("* {} AT {}\n", be.describe(), tc(be.at, true)));
        }
        for me in list
            .media_events
            .iter()
            .filter(|e| e.at >= s.start && e.at < s.end)
        {
            out.push_str(&format!("* {} AT {}\n", me.describe(), tc(me.at, true)));
        }
        match &s.transition_in {
            Transition::Dip { color, .. } if n > 1 => out.push_str(&format!(
                "* DIP THROUGH #{:02X}{:02X}{:02X}\n",
                color[0], color[1], color[2]
            )),
            Transition::Slide { .. } if n > 1 => out.push_str("* SLIDE (as a cut)\n"),
            Transition::Stinger { .. } if n > 1 => out.push_str("* STINGER (as a cut)\n"),
            _ => {}
        }
    }
    out
}

fn frames_for(fps: Fps, us: Micros) -> u64 {
    fps.frame_at(us).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::sample;
    use crate::time::secs;

    #[test]
    fn matches_the_golden_file() {
        let got = to_cmx3600(
            &sample(),
            secs(20),
            &EdlOptions {
                title: "Sunday".into(),
                ..Default::default()
            },
        );
        let want = include_str!("../tests/golden/sample.edl").replace("\r\n", "\n");
        assert_eq!(got, want, "\n--- got ---\n{got}");
    }

    #[test]
    fn layouts_are_comments_in_the_golden_file() {
        let got = to_cmx3600(
            &crate::edit::sample_with_layouts(),
            secs(20),
            &EdlOptions {
                title: "Sunday".into(),
                ..Default::default()
            },
        );
        let want = include_str!("../tests/golden/layouts.edl").replace("\r\n", "\n");
        assert_eq!(got, want, "\n--- got ---\n{got}");
        // the shot structure is the same as without layouts
        let plain = to_cmx3600(
            &sample(),
            secs(20),
            &EdlOptions {
                title: "Sunday".into(),
                ..Default::default()
            },
        );
        let strip = |s: &str| {
            s.lines()
                .filter(|l| !l.starts_with("* LAYOUT"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert_eq!(strip(&got), strip(&plain));
    }

    #[test]
    fn reel_names_are_short_and_unique() {
        let mut l = sample();
        for e in &mut l.events {
            e.source = Some("Camera-One-Long".into());
        }
        l.events[1].source = Some("camera one long 2".into());
        let names = reel_names(&l, &EdlOptions::default());
        assert_eq!(names.len(), 2);
        let v: Vec<_> = names.values().collect();
        assert!(v.iter().all(|n| n.len() <= 8));
        assert_ne!(v[0], v[1]);
    }

    #[test]
    fn explicit_reels_win() {
        let mut o = EdlOptions::default();
        o.reels.insert("cam1".into(), "Front!".into());
        assert_eq!(reel_names(&sample(), &o)["cam1"], "FRONT");
    }

    #[test]
    fn drop_frame_header_only_for_2997() {
        let mut l = sample();
        let o = EdlOptions {
            drop_frame: true,
            ..Default::default()
        };
        assert!(to_cmx3600(&l, secs(20), &o).contains("FCM: NON-DROP FRAME"));
        l.fps = Fps::F29_97;
        let edl = to_cmx3600(&l, secs(20), &o);
        assert!(edl.contains("FCM: DROP FRAME") && edl.contains("01:00:00;00"));
    }

    #[test]
    fn sub_frame_shots_are_dropped_and_numbers_stay_continuous() {
        let mut l = sample();
        l.events.insert(
            1,
            crate::edit::EditEvent {
                at: secs(4) - 1,
                scene: "blink".into(),
                source: Some("cam9".into()),
                transition: Transition::Cut,
                origin: crate::edit::Origin::Manual,
            },
        );
        let edl = to_cmx3600(&l, secs(20), &EdlOptions::default());
        assert!(!edl.contains("CAM9"), "{edl}");
        assert!(edl.contains("\n004  "), "{edl}");
        assert!(!edl.contains("\n005  "), "{edl}");
    }
}
