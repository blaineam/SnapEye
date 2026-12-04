//! Controller, lead, replay, teleprompter and safety properties.
mod fixtures;
use fixtures::*;
use studio_follow::controller::{Autopilot, AutopilotConfig, State};
use studio_follow::lead::{LeadConfig, LeadPlanner};
use studio_follow::replay::{parse_transcript, recognise, replay, WordSource};
use studio_follow::sim::{perform, Errors, Rng};
use studio_follow::song::{SongTracker, TrackerConfig};
use studio_follow::teleprompter::Teleprompter;
use studio_follow::{Micros, TimedWord};

const W: u64 = 450_000;

fn ap() -> (Autopilot<SongTracker>, Vec<studio_follow::Section>) {
    let secs = song_a(0, "a");
    (
        Autopilot::new(
            SongTracker::new(&secs, TrackerConfig::default()),
            AutopilotConfig::default(),
        ),
        secs,
    )
}

fn run_words(
    ap: &mut Autopilot<SongTracker>,
    words: &[TimedWord],
) -> Vec<studio_follow::controller::Advance> {
    let mut out = vec![];
    for w in words {
        out.extend(ap.on_words(std::slice::from_ref(w), w.end_us));
    }
    out
}

#[test]
fn disarmed_never_advances_but_still_tracks() {
    let (mut a, secs) = ap();
    let g = perform(&secs, &[0, 1, 2], &Errors::clean(), 1, W, 1_000_000);
    let adv = run_words(&mut a, &g.words);
    assert!(adv.is_empty());
    assert_eq!(a.state(), State::Disarmed);
    let st = a.status(g.end_us);
    assert_eq!(st.believed, Some(2));
    assert!(st.confidence > 0.4);
}

#[test]
fn armed_follows_and_reports_why() {
    let (mut a, secs) = ap();
    a.arm(Some(0));
    let g = perform(&secs, &[0, 1, 2, 3], &Errors::noisy(), 2, W, 1_000_000);
    let adv = run_words(&mut a, &g.words);
    let to: Vec<usize> = adv.iter().map(|x| x.to).collect();
    assert_eq!(to, [1, 2, 3], "{adv:?}");
    assert!(adv
        .iter()
        .all(|x| !x.why.is_empty() && x.confidence >= 0.45));
    let st = a.status(g.end_us);
    assert_eq!(st.shown, Some(3));
    assert_eq!(st.last_advance.unwrap().to, 3);
}

#[test]
fn manual_trigger_wins_pauses_then_resumes_from_the_new_place() {
    let (mut a, secs) = ap();
    a.arm(Some(0));
    let g = perform(&secs, &[0, 1, 2, 3, 4], &Errors::clean(), 3, W, 1_000_000);
    // Operator forces slide 4 (the bridge) at 20 s while the performers are still in the chorus.
    let mut adv = vec![];
    let mut forced = false;
    for w in &g.words {
        if !forced && w.start_us > 20_000_000 {
            a.manual(4, w.start_us);
            forced = true;
            assert!(matches!(a.state(), State::Paused { .. }));
        }
        adv.extend(a.on_words(std::slice::from_ref(w), w.end_us));
        if forced && w.end_us < 24_000_000 {
            assert!(
                adv.iter().all(|x| x.at_us < 20_000_000),
                "advanced during the pause: {adv:?}"
            );
        }
    }
    assert_eq!(a.state(), State::Armed);
    // After the pause it carried on from the operator's place and may follow the performers again.
    let st = a.status(g.end_us);
    assert!(st.shown.is_some());
}

#[test]
fn undo_within_the_window_restores_the_slide_and_pauses() {
    let (mut a, secs) = ap();
    a.arm(Some(0));
    let g = perform(&secs, &[0, 1], &Errors::clean(), 4, W, 1_000_000);
    let adv = run_words(&mut a, &g.words);
    assert_eq!(adv.len(), 1);
    let at = adv[0].at_us;
    assert!(a.status(at + 1).undo_until_us.is_some());
    assert_eq!(a.undo(at + 2_000_000), Some(0));
    assert_eq!(a.shown(), Some(0));
    assert!(matches!(a.state(), State::Paused { .. }));
    assert_eq!(a.undo(at + 3_000_000), None, "nothing left to undo");
}

#[test]
fn undo_after_the_window_is_refused() {
    let (mut a, secs) = ap();
    a.arm(Some(0));
    let g = perform(&secs, &[0, 1], &Errors::clean(), 4, W, 1_000_000);
    let adv = run_words(&mut a, &g.words);
    assert_eq!(a.undo(adv[0].at_us + 60_000_000), None);
}

#[test]
fn sensitivity_changes_the_bar() {
    let cautious = AutopilotConfig {
        sensitivity: 0.0,
        ..Default::default()
    }
    .min_confidence();
    let eager = AutopilotConfig {
        sensitivity: 1.0,
        ..Default::default()
    }
    .min_confidence();
    assert!(cautious > eager);
}

#[test]
fn status_serialises_for_the_ui() {
    let (mut a, _) = ap();
    a.arm(Some(0));
    let json = serde_json::to_string(&a.status(0)).unwrap();
    assert!(json.contains("\"state\"") && json.contains("confidence"));
}

#[test]
fn property_no_wild_jumps_on_garbage() {
    // Whatever words arrive (random lyrics words, noise, low confidence), a slide change is never
    // more than one slide away unless the evidence is strong, and never happens while disarmed.
    let secs = song_a(0, "a");
    let vocab: Vec<String> = secs
        .iter()
        .flat_map(|s| s.lines.iter().flat_map(|l| l.split(' ').map(String::from)))
        .chain(["banana".into(), "thunder".into(), "ok".into()])
        .collect();
    for seed in 0..200u64 {
        let mut rng = Rng(seed + 7);
        let mut a = Autopilot::new(
            SongTracker::new(&secs, TrackerConfig::default()),
            AutopilotConfig::default(),
        );
        a.arm(Some(rng.below(secs.len())));
        let mut t = 1_000_000;
        for _ in 0..150 {
            let w = TimedWord::new(
                &vocab[rng.below(vocab.len())],
                t,
                t + 300_000,
                rng.f32() * 0.5,
            );
            t += 400_000;
            let before = a.shown();
            for adv in a.on_words(&[w], t) {
                let d = (adv.to as isize - before.unwrap() as isize).abs();
                assert!(
                    d <= 2 || adv.confidence >= 0.9,
                    "seed {seed}: jump {d} at conf {}",
                    adv.confidence
                );
                assert!(adv.confidence >= 0.45);
            }
        }
        // Pure garbage at low confidence should hardly move the show at all.
        assert!(
            a.status(t).last_advance.is_none()
                || a.status(t).last_advance.unwrap().confidence >= 0.45
        );
    }
}

#[test]
fn property_random_words_at_low_confidence_do_not_advance_much() {
    let secs = song_a(0, "a");
    let vocab: Vec<String> = secs
        .iter()
        .flat_map(|s| s.lines.iter().flat_map(|l| l.split(' ').map(String::from)))
        .collect();
    let mut total = 0;
    for seed in 0..100u64 {
        let mut rng = Rng(seed + 99);
        let mut a = Autopilot::new(
            SongTracker::new(&secs, TrackerConfig::default()),
            AutopilotConfig::default(),
        );
        a.arm(Some(0));
        let mut t = 1_000_000;
        for _ in 0..120 {
            let w = TimedWord::new(&vocab[rng.below(vocab.len())], t, t + 300_000, 0.15);
            t += 400_000;
            total += a.on_words(&[w], t).len();
        }
    }
    println!("advances on 100 shuffles of 120 random lyric words: {total}");
    assert!(total <= 30, "{total}");
}

#[test]
fn disarm_stops_advances_and_arm_resyncs_to_the_shown_slide() {
    let (mut a, secs) = ap();
    a.arm(Some(0));
    let g = perform(&secs, &[0, 1, 2, 3], &Errors::clean(), 5, W, 1_000_000);
    let half = g.words.len() / 2;
    let first = run_words(&mut a, &g.words[..half]);
    a.disarm();
    let held = a.shown();
    let second = run_words(&mut a, &g.words[half..]);
    assert!(second.is_empty());
    assert_eq!(a.shown(), held);
    assert!(!first.is_empty());
    a.arm(Some(0));
    assert_eq!(a.state(), State::Armed);
}

// ---- lead -----------------------------------------------------------------

#[test]
fn audience_waits_for_the_program_delay_only_when_slides_follow_the_delay() {
    let before = LeadPlanner::new(
        LeadConfig {
            program_delay_us: 3_000_000,
            slides_before_delay: true,
            ..Default::default()
        },
        6,
    );
    let after = LeadPlanner::new(
        LeadConfig {
            program_delay_us: 3_000_000,
            slides_before_delay: false,
            ..Default::default()
        },
        6,
    );
    // Words sung at t=10 s, recognised at t=11 s.
    let s1 = before.schedule(2, 10_000_000, 11_000_000);
    assert_eq!(
        (s1.room_due_us, s1.program_due_us),
        (11_000_000, 11_000_000)
    );
    let s2 = after.schedule(2, 10_000_000, 11_000_000);
    assert_eq!(s2.room_due_us, 11_000_000);
    assert_eq!(
        s2.program_due_us, 13_000_000,
        "layered on the delayed feed it must wait for the delay"
    );
    // Recognition slower than the delay: nothing can be earlier than now.
    let s3 = after.schedule(2, 10_000_000, 20_000_000);
    assert_eq!(s3.program_due_us, 20_000_000);
}

#[test]
fn stage_view_shows_the_next_slide_ahead_of_the_audience() {
    let mut p = LeadPlanner::new(
        LeadConfig {
            stage_lead_us: Some(5_000_000),
            ..Default::default()
        },
        5,
    );
    // Lines go by every 3 s.
    let mut t = 1_000_000;
    for line in 0..3 {
        p.observe(1, line, t);
        t += 3_000_000;
    }
    p.observe(1, 3, t);
    let early = p.stage(1, 0, 4, t - 9_000_000);
    assert_eq!(early.next, None, "far from the end: do not show ahead yet");
    let late = p.stage(1, 3, 4, t + 500_000);
    assert_eq!((late.current, late.next, late.after), (1, Some(2), Some(3)));
    let last = LeadPlanner::new(
        LeadConfig {
            stage_lead_us: None,
            ..Default::default()
        },
        3,
    )
    .stage(2, 0, 2, 0);
    assert_eq!(last.next, None, "no slide after the last one");
    let eager = LeadPlanner::new(
        LeadConfig {
            stage_lead_us: None,
            ..Default::default()
        },
        3,
    )
    .stage(0, 0, 4, 0);
    assert_eq!(eager.next, Some(1));
}

// ---- replay -----------------------------------------------------------------

#[test]
fn replay_a_transcript_reports_where_it_would_have_advanced() {
    let (mut a, secs) = ap();
    let mut text = String::from("# a recorded service\n");
    let mut t = 1.0;
    for si in [0usize, 1, 2] {
        for line in &secs[si].lines {
            text.push_str(&format!("{t:.1} {line}\n"));
            t += 4.0;
        }
    }
    let words = parse_transcript(&text);
    assert!(words.len() > 40);
    let r = replay(&mut a, &words, Some(0));
    assert_eq!(
        r.advances.iter().map(|x| x.to).collect::<Vec<_>>(),
        [1, 2],
        "{:?}",
        r.advances
    );
    assert_eq!(r.final_slide, Some(2));
    assert!(r.advances[0].why.len() > 3);
}

#[test]
fn transcript_parser_handles_ranges_confidence_and_comments() {
    let w = parse_transcript("# c\n\n10-12 @0.5 holy holy\n20 Lord\n");
    assert_eq!(w.len(), 3);
    assert_eq!((w[0].start_us, w[1].start_us), (10_000_000, 11_000_000));
    assert_eq!(w[0].confidence, 0.5);
    assert_eq!(w[2].start_us, 20_000_000);
}

struct Fake(Vec<TimedWord>);
impl WordSource for Fake {
    fn accept(&mut self, at: Micros, pcm: &[i16], rate: u32) -> Vec<TimedWord> {
        let end = at + pcm.len() as u64 * 1_000_000 / rate as u64;
        let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.0)
            .into_iter()
            .partition(|w| w.end_us <= end);
        self.0 = later;
        now
    }
    fn finish(&mut self) -> Vec<TimedWord> {
        std::mem::take(&mut self.0)
    }
}

#[test]
fn audio_replay_plumbing_with_a_fake_recogniser() {
    let secs = song_a(0, "a");
    let g = perform(&secs, &[0, 1], &Errors::clean(), 9, W, 500_000);
    let pcm = vec![0i16; 16_000 * 40];
    let got = recognise(&mut Fake(g.words.clone()), &pcm, 16_000, 100);
    assert_eq!(got.len(), g.words.len());
}

// ---- teleprompter ------------------------------------------------------------

#[test]
fn teleprompter_scrolls_with_the_presenter_and_survives_skips() {
    let script = "Good morning everyone. It is wonderful to see you here today. We have a lot to share.\n\nFirst, let us talk about hospitality. Hospitality is a practice, not a mood. It begins at the door.\n\nSecond, consider the table. Jesus ate with sinners and tax collectors. Nobody was turned away.\n\nFinally, make room this week. Invite one neighbour for a meal.";
    let mut tp = Teleprompter::new(script);
    assert_eq!(tp.lines.len(), 11);
    let mut t = 1_000_000u64;
    let say = |tp: &mut Teleprompter, t: &mut u64, s: &str| {
        for w in s.split_whitespace() {
            tp.push(&TimedWord::new(w, *t, *t + 250_000, 0.9));
            *t += 300_000;
            tp.scroll(*t);
        }
    };
    say(
        &mut tp,
        &mut t,
        "good morning everyone it is wonderful to see you here today",
    );
    let a = tp.scroll(t);
    assert!(a < 2.0, "{a}");
    // Paraphrase and skip the third sentence.
    say(
        &mut tp,
        &mut t,
        "so first lets talk about hospitality hospitality is a practice and not a mood",
    );
    for _ in 0..20 {
        tp.scroll(t);
        t += 100_000;
    }
    let b = tp.scroll(t);
    assert!((3.0..6.0).contains(&b), "{b}");
    say(
        &mut tp,
        &mut t,
        "second consider the table jesus ate with sinners",
    );
    for _ in 0..20 {
        tp.scroll(t);
        t += 100_000;
    }
    let c = tp.scroll(t);
    assert!(c > b + 2.0 && c < 9.0, "{b} {c}");
}

#[test]
fn teleprompter_scroll_is_smooth() {
    let mut tp =
        Teleprompter::new("One two three four. Five six seven eight. Nine ten eleven twelve.");
    let mut t = 0;
    let mut prev = tp.scroll(t);
    let mut maxstep = 0.0f32;
    for (i, w) in "one two three four five six seven eight nine ten"
        .split(' ')
        .enumerate()
    {
        tp.push(&TimedWord::new(w, t, t + 200_000, 0.9));
        for _ in 0..4 {
            t += 100_000;
            let s = tp.scroll(t);
            maxstep = maxstep.max((s - prev).abs());
            prev = s;
        }
        let _ = i;
    }
    assert!(maxstep < 0.5, "{maxstep}");
    assert!(prev > 1.0);
}
