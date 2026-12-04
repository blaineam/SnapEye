//! The replay harness: feed a recorded "who spoke when" timeline through the director and check
//! the cut list. Tuning the rules on a past service means editing the fixture and the answer.

use studio_auto::{replay, Activity, Camera, Cut, DirectorConfig, Reason};
use studio_core::time::{ms, secs};

fn config() -> DirectorConfig {
    DirectorConfig::new(
        vec![
            Camera {
                scene: "host".into(),
                mic: "m1".into(),
            },
            Camera {
                scene: "speaker".into(),
                mic: "m2".into(),
            },
            Camera {
                scene: "reader".into(),
                mic: "m3".into(),
            },
        ],
        "wide",
    )
}

fn service() -> Activity {
    Activity::from_json(include_str!("fixtures/service.json")).unwrap()
}

fn table(cuts: &[Cut]) -> Vec<(f64, String, Reason)> {
    cuts.iter()
        .map(|c| (c.at as f64 / 1e6, c.to.clone(), c.reason))
        .collect()
}

#[test]
fn the_service_is_cut_as_expected() {
    let cuts = replay(&config(), &service(), secs(120), ms(100), &[]);
    let got: Vec<String> = table(&cuts)
        .iter()
        .map(|(t, to, r)| format!("{t:.1} {to} {r:?}"))
        .collect();
    let want: Vec<String> = include_str!("fixtures/service.cuts.txt")
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(got, want, "\n{}", got.join("\n"));
}

#[test]
fn an_operator_cut_in_the_middle_changes_the_rest() {
    let cuts = replay(
        &config(),
        &service(),
        secs(120),
        ms(100),
        &[(secs(30), "reader")],
    );
    let manual: Vec<_> = cuts.iter().filter(|c| c.reason == Reason::Manual).collect();
    assert_eq!(manual.len(), 1);
    let m = manual[0].at;
    assert!(
        !cuts
            .iter()
            .any(|c| c.reason != Reason::Manual && c.at > m && c.at < m + secs(15)),
        "held off for 15 s"
    );
    assert!(
        cuts.iter()
            .any(|c| c.at >= m + secs(15) && c.reason != Reason::Manual),
        "then the director resumes"
    );
}

#[test]
fn a_calmer_pace_never_cuts_more_often() {
    let count = |pace: f32| {
        let mut c = config();
        c.pace = pace;
        replay(&c, &service(), secs(120), ms(100), &[]).len()
    };
    assert!(count(0.0) <= count(1.0));
}
