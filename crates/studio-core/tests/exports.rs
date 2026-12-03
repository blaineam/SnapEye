//! Structural checks on the exports, over random edit lists: the EDL and the FCPXML must describe
//! one unbroken program from the first frame to the last, whatever the switches were. (Golden
//! files pin the exact text for one list; these catch gaps and overlaps for any list.)

use std::collections::BTreeMap;

use proptest::prelude::*;
use studio_core::edit::{EditEvent, EditList, Origin};
use studio_core::edl::{to_cmx3600, EdlOptions};
use studio_core::fcpxml::{to_fcpxml, FcpxmlOptions, MediaFile};
use studio_core::time::{ms, Fps, Micros};
use studio_core::transition::{Direction, Transition};

fn transition() -> impl Strategy<Value = Transition> {
    prop_oneof![
        Just(Transition::Cut),
        (100u64..2000).prop_map(|d| Transition::Fade { duration_us: ms(d) }),
        (100u64..2000).prop_map(|d| Transition::Dip {
            duration_us: ms(d),
            color: [0, 0, 0]
        }),
        (100u64..2000).prop_map(|d| Transition::Slide {
            duration_us: ms(d),
            direction: Direction::Left
        }),
        (100u64..2000).prop_map(|d| Transition::Wipe {
            duration_us: ms(d),
            direction: Direction::Right,
            softness: 0.1
        }),
        Just(Transition::Stinger {
            duration_us: ms(1000),
            cut_point_us: ms(400)
        }),
    ]
}

fn fps() -> impl Strategy<Value = Fps> {
    prop_oneof![
        Just(Fps::F24),
        Just(Fps::F25),
        Just(Fps::F30),
        Just(Fps::F29_97),
        Just(Fps::F60)
    ]
}

/// An edit list with up to twenty switches at random times, and the length of the recording.
fn list() -> impl Strategy<Value = (EditList, Micros)> {
    (
        fps(),
        proptest::collection::vec((1u64..30_000, 0usize..4, transition()), 0..20),
        100u64..40_000,
    )
        .prop_map(|(fps, switches, tail)| {
            let mut l = EditList::new(fps);
            let src = ["cam1", "cam2", "cam3", "screen"];
            let mut at = 0;
            let scene = |i: usize| format!("scene{i}");
            l.record(EditEvent {
                at: 0,
                scene: scene(0),
                source: Some(src[0].into()),
                transition: Transition::Cut,
                origin: Origin::Manual,
            })
            .unwrap();
            for (gap, i, t) in switches {
                at += ms(gap);
                let _ = l.record(EditEvent {
                    at,
                    scene: scene(i),
                    source: Some(src[i].into()),
                    transition: t,
                    origin: Origin::Auto,
                });
            }
            (l, at + ms(tail))
        })
}

fn tc_frames(tc: &str, fps: Fps, drop: bool) -> u64 {
    let p: Vec<u64> = tc.split([':', ';']).map(|x| x.parse().unwrap()).collect();
    let nominal = fps.nominal() as u64;
    let n = ((p[0] * 60 + p[1]) * 60 + p[2]) * nominal + p[3];
    if drop {
        // Undo drop-frame numbering: two numbers skipped per minute except every tenth.
        let minutes = p[0] * 60 + p[1];
        n - 2 * (minutes - minutes / 10)
    } else {
        n
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn the_edl_is_one_unbroken_program((l, end) in list(), drop in any::<bool>()) {
        let opts = EdlOptions { drop_frame: drop, ..Default::default() };
        let edl = to_cmx3600(&l, end, &opts);
        let drop = drop && l.fps.supports_drop_frame();
        let hour = tc_frames(&format!("01:00:00{}00", if drop { ';' } else { ':' }), l.fps, drop);
        let mut cursor = hour;
        let mut last_number = 0;
        for line in edl.lines().filter(|l| l.len() > 3 && l.as_bytes()[..3].iter().all(u8::is_ascii_digit)) {
            let t: Vec<&str> = line.split_whitespace().collect();
            let n: u32 = t[0].parse().unwrap();
            let tcs = &t[t.len() - 4..];
            let (src_in, src_out, rec_in, rec_out) = (tc_frames(tcs[0], l.fps, drop), tc_frames(tcs[1], l.fps, drop), tc_frames(tcs[2], l.fps, drop), tc_frames(tcs[3], l.fps, drop));
            prop_assert!(n == last_number || n == last_number + 1, "event numbers skip: {line}");
            last_number = n;
            prop_assert_eq!(rec_in, cursor, "gap or overlap before: {}", line);
            prop_assert!(rec_out >= rec_in);
            prop_assert_eq!(src_out - src_in, rec_out - rec_in, "source and record lengths differ: {}", line);
            cursor = rec_out;
        }
        prop_assert_eq!(cursor - hour, l.fps.frame_at(end), "the program does not end where the recording does");
    }

    #[test]
    fn the_fcpxml_is_well_formed_and_unbroken((l, end) in list()) {
        let media: BTreeMap<String, MediaFile> = ["cam1", "cam2", "cam3", "screen"].iter().map(|s| (s.to_string(), MediaFile { name: format!("{s} & <1>"), uri: format!("file:///shows/{s}.mp4") })).collect();
        let xml = to_fcpxml(&l, end, &FcpxmlOptions { name: "A \"show\" & more".into(), width: 1920, height: 1080, media });
        let doc = roxmltree::Document::parse_with_options(&xml, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).map_err(|e| TestCaseError::fail(format!("{e}\n{xml}")))?;
        let assets: Vec<&str> = doc.descendants().filter(|n| n.has_tag_name("asset")).filter_map(|n| n.attribute("id")).collect();
        let secs = |s: &str| -> (u64, u64) {
            if s == "0s" { return (0, 1) }
            let (a, b) = s.trim_end_matches('s').split_once('/').unwrap();
            (a.parse().unwrap(), b.parse().unwrap())
        };
        let frame = (l.fps.den as u64, l.fps.num as u64); // seconds per frame
        let in_frames = |s: &str| { let (n, d) = secs(s); prop_assert_eq_helper(n * frame.1, d * frame.0, s); n * frame.1 / (d * frame.0) };
        let mut cursor = 0;
        for n in doc.descendants().filter(|n| n.has_tag_name("asset-clip") || n.has_tag_name("gap")) {
            if let Some(r) = n.attribute("ref") {
                prop_assert!(assets.contains(&r), "clip refers to missing asset {r}");
            }
            let off = in_frames(n.attribute("offset").unwrap());
            prop_assert_eq!(off, cursor, "gap or overlap in the storyline");
            cursor += in_frames(n.attribute("duration").unwrap());
        }
        prop_assert_eq!(cursor, l.fps.frame_at(end), "the storyline does not end where the recording does");
    }
}

/// Times in the file must be whole frames; panics (failing the case) otherwise.
fn prop_assert_eq_helper(lhs: u64, rhs: u64, what: &str) {
    assert_eq!(lhs % rhs, 0, "'{what}' is not a whole number of frames");
}
