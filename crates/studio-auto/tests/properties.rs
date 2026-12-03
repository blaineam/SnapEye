//! Property tests for the director's promises, over random timelines, paces and operator cuts.

use std::collections::BTreeMap;

use proptest::prelude::*;
use studio_auto::{replay, Activity, Camera, Cut, DirectorConfig, Reason};
use studio_core::time::{ms, secs};

fn config(pace: f32, min_s: u64, cool_s: u64) -> DirectorConfig {
    let mut c = DirectorConfig::new(
        vec![
            Camera {
                scene: "c1".into(),
                mic: "m1".into(),
            },
            Camera {
                scene: "c2".into(),
                mic: "m2".into(),
            },
            Camera {
                scene: "c3".into(),
                mic: "m3".into(),
            },
        ],
        "wide",
    );
    c.pace = pace;
    c.min_shot_us = secs(min_s);
    c.cooldown_us = secs(min_s + cool_s);
    c
}

/// Up to a dozen speech stretches per microphone inside two minutes.
fn timeline() -> impl Strategy<Value = Activity> {
    let spans = proptest::collection::vec((0u64..115, 1u64..20), 0..12);
    proptest::collection::vec(spans, 3).prop_map(|mics| {
        let mut a = Activity::new();
        for (i, spans) in mics.into_iter().enumerate() {
            let mic = format!("m{}", i + 1);
            let mut spans: Vec<(u64, u64)> = spans
                .into_iter()
                .map(|(s, l)| (s * 1_000_000, (s + l) * 1_000_000))
                .collect();
            spans.sort();
            let mut last_end = 0;
            for (s, e) in spans {
                if s >= last_end {
                    a.set(&mic, true, s);
                    a.set(&mic, false, e);
                    last_end = e;
                }
            }
        }
        a
    })
}

fn manual_cuts() -> impl Strategy<Value = Vec<(u64, &'static str)>> {
    proptest::collection::vec(
        (
            1u64..110,
            prop_oneof![Just("c1"), Just("c2"), Just("c3"), Just("wide")],
        ),
        0..4,
    )
}

fn run(cfg: &DirectorConfig, a: &Activity, manual: &[(u64, &'static str)]) -> Vec<Cut> {
    let mut m: Vec<(u64, &str)> = manual.iter().map(|&(t, s)| (secs(t), s)).collect();
    m.sort();
    m.dedup_by_key(|x| x.0);
    replay(cfg, a, secs(125), ms(100), &m)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// No automatic cut comes sooner than the minimum shot length after the cut before it.
    #[test]
    fn no_shot_shorter_than_the_minimum(a in timeline(), pace in 0.0f32..=1.0, min_s in 1u64..8, cool in 0u64..10, manual in manual_cuts()) {
        let cfg = config(pace, min_s, cool);
        let cuts = run(&cfg, &a, &manual);
        for w in cuts.windows(2) {
            if w[1].reason != Reason::Manual {
                prop_assert!(w[1].at - w[0].at >= cfg.min_shot_us, "{:?}", w);
            }
        }
    }

    /// A camera is never returned to inside the cool-down after leaving it, unless the operator
    /// cut to it. (The wide shot is exempt by design.)
    #[test]
    fn no_return_inside_the_cooldown(a in timeline(), pace in 0.0f32..=1.0, min_s in 1u64..8, cool in 0u64..10, manual in manual_cuts()) {
        let cfg = config(pace, min_s, cool);
        let cuts = run(&cfg, &a, &manual);
        let mut left: BTreeMap<String, u64> = BTreeMap::new();
        let mut on: Option<String> = None;
        for c in &cuts {
            if c.reason != Reason::Manual && c.to != "wide" {
                if let Some(&l) = left.get(&c.to) {
                    prop_assert!(c.at - l >= cfg.cooldown_us, "{c:?} left at {l}");
                }
            }
            if let Some(p) = on.take() {
                left.insert(p, c.at);
            }
            on = Some(c.to.clone());
        }
    }

    /// The director stays quiet for the whole hold after an operator cut.
    #[test]
    fn manual_cuts_hold_the_director_off(a in timeline(), pace in 0.0f32..=1.0, manual in manual_cuts()) {
        let cfg = config(pace, 4, 4);
        let cuts = run(&cfg, &a, &manual);
        let mut hold_until = 0;
        for c in &cuts {
            if c.reason == Reason::Manual {
                hold_until = c.at + cfg.override_hold_us;
            } else {
                prop_assert!(c.at >= hold_until, "{c:?} during a hold until {hold_until}");
            }
        }
    }

    /// Every cut goes to a configured scene, in time order, never twice to what is already on.
    #[test]
    fn cuts_are_to_known_scenes_in_order_and_change_something(a in timeline(), pace in 0.0f32..=1.0, manual in manual_cuts()) {
        let cfg = config(pace, 4, 4);
        let cuts = run(&cfg, &a, &manual);
        let known = ["c1", "c2", "c3", "wide"];
        for c in &cuts {
            prop_assert!(known.contains(&c.to.as_str()));
        }
        for w in cuts.windows(2) {
            prop_assert!(w[1].at >= w[0].at);
            prop_assert!(w[1].to != w[0].to || w[1].reason == Reason::Manual, "{w:?}");
        }
    }

    /// A calmer pace does not make the director cut more often (one cut of slack for edge timing).
    #[test]
    fn calmer_is_not_busier_by_more_than_one_cut(a in timeline()) {
        let n = |p| run(&config(p, 4, 4), &a, &[]).len();
        prop_assert!(n(0.0) <= n(1.0) + 1, "{} vs {}", n(0.0), n(1.0));
    }
}
