//! FCPXML 1.9 export for Final Cut Pro and DaVinci Resolve: one primary storyline of clips taken
//! from the ISO recordings, with cross dissolves where the show faded or dipped.

use std::collections::BTreeMap;

use crate::edit::EditList;
use crate::scene::Id;
use crate::time::{Fps, Micros};
use crate::transition::Transition;

#[derive(Clone, Debug)]
pub struct MediaFile {
    pub name: String,
    /// A `file://` URI.
    pub uri: String,
}

#[derive(Clone, Debug)]
pub struct FcpxmlOptions {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub media: BTreeMap<Id, MediaFile>,
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// A time as FCPXML writes it: whole frames as a fraction of a second.
fn t(fps: Fps, frames: u64) -> String {
    if frames == 0 {
        return "0s".into();
    }
    format!("{}/{}s", frames * fps.den as u64, fps.num)
}

pub fn to_fcpxml(list: &EditList, end: Micros, opts: &FcpxmlOptions) -> String {
    let fps = list.fps;
    let total = fps.frame_at(end);
    let mut o = String::new();
    o.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE fcpxml>\n<fcpxml version=\"1.9\">\n  <resources>\n");
    o.push_str(&format!(
        "    <format id=\"r1\" name=\"SnapEyeFormat\" frameDuration=\"{}/{}s\" width=\"{}\" height=\"{}\"/>\n",
        fps.den, fps.num, opts.width, opts.height
    ));
    // Assets, numbered in order of first use.
    let mut asset_ids: Vec<&Id> = Vec::new();
    for e in &list.events {
        if let Some(s) = &e.source {
            if opts.media.contains_key(s) && !asset_ids.contains(&s) {
                asset_ids.push(s);
            }
        }
    }
    for (i, id) in asset_ids.iter().enumerate() {
        let m = &opts.media[*id];
        o.push_str(&format!(
            "    <asset id=\"a{}\" name=\"{}\" src=\"{}\" start=\"0s\" duration=\"{}\" hasVideo=\"1\" format=\"r1\"/>\n",
            i + 1,
            esc(&m.name),
            esc(&m.uri),
            t(fps, total)
        ));
    }
    o.push_str("  </resources>\n  <library>\n");
    o.push_str(&format!(
        "    <event name=\"{}\">\n      <project name=\"{}\">\n",
        esc(&opts.name),
        esc(&opts.name)
    ));
    o.push_str(&format!(
        "        <sequence format=\"r1\" duration=\"{}\" tcStart=\"0s\" tcFormat=\"NDF\">\n          <spine>\n",
        t(fps, total)
    ));
    let mut first = true;
    for s in list.segments(end) {
        let (a, b) = (fps.frame_at(s.start), fps.frame_at(s.end));
        if b <= a {
            continue;
        }
        if !first {
            let d = match &s.transition_in {
                Transition::Fade { .. } | Transition::Dip { .. } | Transition::Wipe { .. } => {
                    fps.frame_at(s.transition_in.duration_us())
                }
                _ => 0,
            };
            if d > 0 {
                let name = if matches!(s.transition_in, Transition::Dip { .. }) {
                    "Dip to Color Dissolve"
                } else {
                    "Cross Dissolve"
                };
                o.push_str(&format!(
                    "            <transition name=\"{name}\" offset=\"{}\" duration=\"{}\"/>\n",
                    t(fps, a.saturating_sub(d / 2)),
                    t(fps, d)
                ));
            }
        }
        first = false;
        let asset = s
            .source
            .as_ref()
            .and_then(|id| asset_ids.iter().position(|x| *x == id));
        // A layout cannot be written as clips an editor would arrange the same way, so each
        // change inside the shot is a marker on it (the program recording shows the real picture).
        let mut notes: Vec<(Micros, String)> = list
            .layout_events
            .iter()
            .filter(|l| l.scene == s.scene && l.at >= s.start && l.at < s.end)
            .map(|l| (l.at, format!("Layout: {}", esc(&l.layout))))
            .collect();
        notes.extend(
            list.title_events
                .iter()
                .filter(|e| e.at >= s.start && e.at < s.end)
                .map(|e| {
                    let what = match (e.shown, e.template.is_empty()) {
                        (true, _) => format!("Title up: {}", esc(&e.template)),
                        (false, true) => "Titles down".to_string(),
                        (false, false) => format!("Title down: {}", esc(&e.template)),
                    };
                    (e.at, what)
                }),
        );
        notes.extend(
            list.media_events
                .iter()
                .filter(|e| e.at >= s.start && e.at < s.end)
                .map(|e| (e.at, esc(&e.describe()))),
        );
        notes.extend(
            list.overlay_events
                .iter()
                .filter(|e| e.at >= s.start && e.at < s.end)
                .map(|e| (e.at, esc(&e.describe()))),
        );
        notes.extend(
            list.bug_events
                .iter()
                .filter(|e| e.at >= s.start && e.at < s.end)
                .map(|e| (e.at, esc(&e.describe()))),
        );
        notes.sort_by_key(|n| n.0);
        let markers: String = notes
            .iter()
            .map(|(at, what)| {
                format!(
                    "              <marker start=\"{}\" duration=\"{}\" value=\"{what}\"/>\n",
                    t(fps, fps.frame_at(*at)),
                    t(fps, 1)
                )
            })
            .collect();
        match asset {
            Some(i) => {
                let name = esc(&opts.media[asset_ids[i]].name);
                let head = format!(
                    "            <asset-clip ref=\"a{}\" offset=\"{}\" name=\"{name}\" start=\"{}\" duration=\"{}\" format=\"r1\" tcFormat=\"NDF\"",
                    i + 1,
                    t(fps, a),
                    t(fps, a),
                    t(fps, b - a)
                );
                if markers.is_empty() {
                    o.push_str(&format!("{head}/>\n"));
                } else {
                    o.push_str(&format!("{head}>\n{markers}            </asset-clip>\n"));
                }
            }
            None => {
                let head = format!(
                    "            <gap name=\"Black\" offset=\"{}\" duration=\"{}\"",
                    t(fps, a),
                    t(fps, b - a)
                );
                if markers.is_empty() {
                    o.push_str(&format!("{head}/>\n"));
                } else {
                    o.push_str(&format!("{head}>\n{markers}            </gap>\n"));
                }
            }
        }
    }
    o.push_str("          </spine>\n        </sequence>\n      </project>\n    </event>\n  </library>\n</fcpxml>\n");
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::sample;
    use crate::time::secs;

    fn opts() -> FcpxmlOptions {
        let mut media = BTreeMap::new();
        for (id, name) in [
            ("cam1", "Camera 1"),
            ("cam2", "Camera 2 & Co"),
            ("cam3", "Camera 3"),
            ("screen", "Slides"),
        ] {
            media.insert(
                id.to_string(),
                MediaFile {
                    name: name.into(),
                    uri: format!("file:///shows/{id}.mp4"),
                },
            );
        }
        FcpxmlOptions {
            name: "Sunday".into(),
            width: 1920,
            height: 1080,
            media,
        }
    }

    #[test]
    fn matches_the_golden_file() {
        let got = to_fcpxml(&sample(), secs(20), &opts());
        let want = include_str!("../tests/golden/sample.fcpxml").replace("\r\n", "\n");
        assert_eq!(got, want, "\n--- got ---\n{got}");
    }

    #[test]
    fn layouts_are_markers_in_the_golden_file() {
        let got = to_fcpxml(&crate::edit::sample_with_layouts(), secs(20), &opts());
        let want = include_str!("../tests/golden/layouts.fcpxml").replace("\r\n", "\n");
        assert_eq!(got, want, "\n--- got ---\n{got}");
    }

    #[test]
    fn names_are_escaped_and_unknown_media_becomes_black() {
        let mut o = opts();
        o.media.remove("cam1");
        let x = to_fcpxml(&sample(), secs(20), &o);
        assert!(x.contains("Camera 2 &amp; Co"));
        assert!(
            x.contains("<gap name=\"Black\" offset=\"0s\" duration=\"100/25s\""),
            "{x}"
        );
    }

    #[test]
    fn ntsc_times_use_the_exact_fraction() {
        let mut l = sample();
        l.fps = Fps::F29_97;
        let x = to_fcpxml(&l, secs(20), &opts());
        assert!(x.contains("frameDuration=\"1001/30000s\""));
        assert!(x.contains("duration=\"599599/30000s\""), "{x}"); // 599 frames
    }
}
