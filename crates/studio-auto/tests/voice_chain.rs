//! The whole standby chain with a fake recogniser: audio in, phrases out, the program on standby
//! after the cancel window, and background talk and near misses changing nothing.

use studio_auto::{AutoStudio, DirectorConfig, FakeRecogniser, Grammar, Recogniser};
use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{secs, Micros};
use studio_core::ui::Surface;

fn rig() -> AutoStudio {
    let mut p = Project::new("Chain");
    for (src, scene) in [("a", "main"), ("b", "standby")] {
        p.sources.push(Source {
            id: src.into(),
            name: src.into(),
            kind: SourceKind::Camera { device: src.into() },
        });
        p.scenes.push(Scene {
            id: scene.into(),
            name: scene.into(),
            layers: vec![Layer::full(src)],
        });
    }
    let mut s = Studio::new(p);
    s.switch(0, "main", None, Origin::Manual).unwrap();
    AutoStudio::new(
        s,
        DirectorConfig::new(vec![], "main"),
        Grammar::default(),
        secs(8),
    )
}

/// Feed one second of audio at a time up to `until`, ticking the show each second.
fn feed(a: &mut AutoStudio, r: &mut dyn Recogniser, from: Micros, until: Micros) {
    let chunk = vec![0i16; 16_000];
    let mut t = from;
    while t < until {
        for h in r.accept(t, &chunk, 16_000) {
            a.hear(t, &h);
        }
        t += secs(1);
        a.tick(t).unwrap();
    }
}

#[test]
fn the_command_goes_to_standby_and_the_resume_phrase_comes_back() {
    let mut a = rig();
    let mut r = FakeRecogniser::new(&[
        (secs(5), "good morning", 0.95),
        (secs(8), "we should cut the feed", 0.95),
        (secs(10), "Studio, cut the feed.", 0.92),
        (secs(30), "studio we're back", 0.9),
    ]);
    r.set_phrases(&a.voice().grammar().recogniser_phrases());
    assert!(r.phrases.iter().any(|p| p == "studio cut the feed"));
    feed(&mut a, &mut r, 0, secs(9));
    assert!(
        !a.studio().on_standby(),
        "talk and passing mentions do nothing"
    );
    feed(&mut a, &mut r, secs(9), secs(11));
    assert!(!a.studio().on_standby(), "inside the cancel window");
    feed(&mut a, &mut r, secs(11), secs(20));
    assert!(a.studio().on_standby());
    assert_eq!(a.studio().program().map(String::as_str), Some("standby"));
    feed(&mut a, &mut r, secs(20), secs(40));
    assert!(!a.studio().on_standby());
    assert_eq!(a.studio().program().map(String::as_str), Some("main"));
    assert_eq!(
        a.state()
            .controls
            .iter()
            .find(|c| c.id == "standby")
            .unwrap()
            .label,
        "Standby"
    );
}

#[test]
fn a_cancel_phrase_inside_the_window_keeps_the_show_live() {
    let mut a = rig();
    let mut r = FakeRecogniser::new(&[
        (secs(2), "studio cut the feed", 0.9),
        (secs(3), "studio cancel", 0.9),
    ]);
    feed(&mut a, &mut r, 0, secs(15));
    assert!(!a.studio().on_standby());
    assert_eq!(a.state().status, "Cancelled");
}
