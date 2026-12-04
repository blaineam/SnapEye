use studio_follow::controller::{AutopilotConfig, State};
use studio_follow::replay::parse_transcript;
use studio_pilot::{reference_from_text, text_slide, Mode, ShowPilot};
use studio_slides::show::{Action, Show};

fn songs() -> Show {
    Show::from_slides(vec![
        text_slide("welcome", "", &["Welcome to the show this evening"]),
        text_slide(
            "v1",
            "Verse 1",
            &[
                "Amazing grace how sweet the sound",
                "That saved a wretch like me",
                "I once was lost but now am found",
                "Was blind but now I see",
            ],
        ),
        text_slide(
            "c",
            "Chorus",
            &[
                "My chains are gone I have been set free",
                "My God my Saviour has ransomed me",
                "And like a flood his mercy reigns",
                "Unending love amazing grace",
            ],
        ),
        text_slide(
            "v2",
            "Verse 2",
            &[
                "The Lord has promised good to me",
                "His word my hope secures",
                "He will my shield and portion be",
                "As long as life endures",
            ],
        ),
        text_slide("close", "", &["Thank you and go in peace"]),
    ])
}

/// Sing lines starting at `t0` seconds, 0.35 s a word; returns the words and the end time.
fn sing(lines: &[&str], t0: f64) -> (Vec<studio_follow::TimedWord>, f64) {
    let mut t = t0;
    let mut text = String::new();
    for l in lines {
        text.push_str(&format!("{t:.2} {l}\n"));
        t += l.split_whitespace().count() as f64 * 0.4 + 1.0;
    }
    (parse_transcript(&text), t)
}

/// Feed words as they would arrive (batches by time), ticking the show clock in 100 ms steps.
fn run(p: &mut ShowPilot, words: &[studio_follow::TimedWord], until_s: f64) {
    let mut now_ms = 0i64;
    let mut i = 0;
    while (now_ms as f64) < until_s * 1000.0 {
        let mut batch = vec![];
        while i < words.len() && words[i].end_us as i64 <= now_ms * 1000 {
            batch.push(words[i].clone());
            i += 1;
        }
        if !batch.is_empty() {
            p.on_words(&batch);
        }
        p.tick(100);
        now_ms += 100;
    }
}

#[test]
fn singing_moves_the_show_through_the_song() {
    let mut p = ShowPilot::new(songs(), Mode::Songs, None, AutopilotConfig::default());
    p.apply(&Action::Goto { index: 1 });
    p.apply(&Action::SetLead { ms: 0 });
    p.tick(10_000); // the manual pause ends
    p.arm();
    let (mut words, t) = sing(
        &[
            "That saved a wretch like me",
            "I once was lost but now am found",
            "Was blind but now I see",
        ],
        1.0,
    );
    let (c, t2) = sing(
        &[
            "My chains are gone I have been set free",
            "My God my Saviour has ransomed me",
            "And like a flood his mercy reigns",
        ],
        t + 1.0,
    );
    words.extend(c);
    let mut p = p;
    // Time in `run` starts at zero; the pilot was already ticked, so start words after that.
    let shift = 10_000_000u64;
    for w in &mut words {
        w.start_us += shift;
        w.end_us += shift;
    }
    let mut now = 0.0;
    let _ = &mut now;
    run_from(&mut p, &words, 10.0, 10.0 + t2 + 4.0);
    assert_eq!(p.show.index(), Some(2), "chorus is on air");
    assert!(matches!(p.status().state, State::Armed));
}

fn run_from(p: &mut ShowPilot, words: &[studio_follow::TimedWord], from_s: f64, until_s: f64) {
    let mut now_ms = (from_s * 1000.0) as i64;
    let mut i = 0;
    while (now_ms as f64) < until_s * 1000.0 {
        let mut batch = vec![];
        while i < words.len() && words[i].end_us as i64 <= now_ms * 1000 {
            batch.push(words[i].clone());
            i += 1;
        }
        if !batch.is_empty() {
            p.on_words(&batch);
        }
        p.tick(100);
        now_ms += 100;
    }
}

#[test]
fn disarmed_never_moves_the_show() {
    let mut p = ShowPilot::new(songs(), Mode::Songs, None, AutopilotConfig::default());
    p.apply(&Action::Goto { index: 1 });
    let (words, t) = sing(
        &[
            "My chains are gone I have been set free",
            "My God my Saviour has ransomed me",
        ],
        1.0,
    );
    run(&mut p, &words, t + 3.0);
    assert_eq!(p.show.index(), Some(1));
}

#[test]
fn the_stage_runs_ahead_by_the_lead_then_the_audience_follows() {
    let mut p = ShowPilot::new(songs(), Mode::Songs, None, AutopilotConfig::default());
    p.apply(&Action::SetLead { ms: 3000 });
    p.apply(&Action::Goto { index: 1 });
    p.tick(10_000);
    p.arm();
    let (words, _) = sing(
        &[
            "That saved a wretch like me",
            "I once was lost but now am found",
            "Was blind but now I see",
            "My chains are gone I have been set free",
            "My God my Saviour has ransomed me",
        ],
        0.0,
    );
    let shift = 10_000_000u64;
    let words: Vec<_> = words
        .into_iter()
        .map(|mut w| {
            w.start_us += shift;
            w.end_us += shift;
            w
        })
        .collect();
    let mut seen_stage_ahead = false;
    let mut i = 0;
    let mut now_ms = 10_000i64;
    while now_ms < 40_000 {
        let mut b = vec![];
        while i < words.len() && words[i].end_us as i64 <= now_ms * 1000 {
            b.push(words[i].clone());
            i += 1;
        }
        if !b.is_empty() {
            p.on_words(&b);
        }
        p.tick(100);
        now_ms += 100;
        let s = p.show.snapshot();
        if s.stage_index == Some(2) && s.index == 1 && s.audience_in_ms.is_some() {
            seen_stage_ahead = true;
        }
    }
    assert!(
        seen_stage_ahead,
        "stage got to the chorus before the audience"
    );
    assert_eq!(p.show.index(), Some(2), "and the audience followed");
}

#[test]
fn an_operator_trigger_pauses_autopilot_wins_then_autopilot_resumes() {
    let mut p = ShowPilot::new(songs(), Mode::Songs, None, AutopilotConfig::default());
    p.apply(&Action::SetLead { ms: 0 });
    p.apply(&Action::Goto { index: 1 });
    p.tick(10_000);
    p.arm();
    p.apply(&Action::Goto { index: 3 }); // the operator jumps to verse 2 themselves
    assert!(matches!(p.status().state, State::Paused { .. }));
    assert_eq!(p.show.index(), Some(3));
    // During the pause, singing verse 1 again must not pull the show back.
    let (words, _) = sing(
        &[
            "Amazing grace how sweet the sound",
            "That saved a wretch like me",
        ],
        10.5,
    );
    run_from(&mut p, &words, 10.0, 13.0);
    assert_eq!(p.show.index(), Some(3), "still where the operator put it");
    // After the pause autopilot follows from there: the quote ends and the lyrics go on.
    p.tick(6_000);
    assert!(matches!(p.status().state, State::Armed));
    let (words, t) = sing(
        &[
            "He will my shield and portion be",
            "As long as life endures",
        ],
        20.0,
    );
    run_from(&mut p, &words, 20.0, t + 3.0);
    assert_eq!(
        p.show.index(),
        Some(3),
        "no wrong move at the end of the last verse"
    );
}

#[test]
fn undo_takes_back_the_last_automatic_move() {
    let mut p = ShowPilot::new(songs(), Mode::Songs, None, AutopilotConfig::default());
    p.apply(&Action::SetLead { ms: 0 });
    p.apply(&Action::Goto { index: 1 });
    p.tick(10_000);
    p.arm();
    let (words, t) = sing(
        &[
            "That saved a wretch like me",
            "I once was lost but now am found",
            "Was blind but now I see",
            "My chains are gone I have been set free",
            "My God my Saviour has ransomed me",
        ],
        0.0,
    );
    let shift = 10_000_000u64;
    let words: Vec<_> = words
        .into_iter()
        .map(|mut w| {
            w.start_us += shift;
            w.end_us += shift;
            w
        })
        .collect();
    let mut i = 0;
    let mut now_ms = 10_000i64;
    let end = 10_000 + ((t + 1.0) * 1000.0) as i64;
    while now_ms < end {
        let mut b = vec![];
        while i < words.len() && words[i].end_us as i64 <= now_ms * 1000 {
            b.push(words[i].clone());
            i += 1;
        }
        if !b.is_empty() {
            p.on_words(&b);
        }
        p.tick(100);
        now_ms += 100;
        if p.show.index() == Some(2) {
            break;
        }
    }
    assert_eq!(p.show.index(), Some(2));
    assert!(p.undo());
    assert_eq!(p.show.index(), Some(1));
    assert!(!p.undo(), "only once");
}

#[test]
fn a_spoken_reference_shows_the_reference_slide_from_the_users_deck() {
    let show = Show::from_slides(vec![
        text_slide("intro", "", &["Hospitality", "Opening our homes"]),
        text_slide("john", "", &["John 3:16", "For God so loved the world"]),
        text_slide("close", "", &["Make room this week"]),
    ]);
    let mut p = ShowPilot::new(show, Mode::Speech, None, AutopilotConfig::default());
    p.apply(&Action::SetLead { ms: 0 });
    p.apply(&Action::Goto { index: 0 });
    p.tick(10_000);
    p.arm();
    let words = parse_transcript(
        "11.0 and so if you turn with me to john chapter three verse sixteen it says\n",
    );
    run_from(&mut p, &words, 10.0, 20.0);
    assert_eq!(p.show.index(), Some(1));
}

#[test]
fn the_users_reference_file_is_read_in_either_book_form() {
    let b = reference_from_text(
        "JOH 3:16 For God so loved the world\nPsalm 23:1 The Lord is my shepherd\n",
    );
    assert_eq!(b.verses.len(), 2);
}

#[test]
fn the_teleprompter_scrolls_with_the_presenter() {
    let mut p = ShowPilot::new(
        Show::from_slides(vec![text_slide("a", "", &["x"])]),
        Mode::Speech,
        None,
        AutopilotConfig::default(),
    );
    p.set_script(
        "Welcome everyone this morning. We begin with a story about a table.\n\nThe second part is about a neighbour who came for dinner. They stayed for hours.\n\nFinally we make room this week for someone new.",
    );
    let before = p.prompter_scroll().unwrap();
    let words = parse_transcript("1.0 finally we make room this week for someone new\n");
    p.on_words(&words);
    for _ in 0..30 {
        p.tick(100);
    }
    assert!(p.prompter_scroll().unwrap() > before + 2.0);
}

#[test]
fn the_window_drives_it_with_json_and_reads_the_status_back() {
    let mut p = ShowPilot::new(songs(), Mode::Songs, None, AutopilotConfig::default());
    p.apply(&Action::Goto { index: 1 });
    let s = p.command(r#"{"type":"arm"}"#).unwrap();
    assert!(s.contains("Armed"), "{s}");
    let s = p.command(r#"{"type":"sensitivity","value":0.8}"#).unwrap();
    assert!(s.contains("0.8"), "{s}");
    assert!(p.command(r#"{"type":"nonsense"}"#).is_err());
    let s = p.command(r#"{"type":"disarm"}"#).unwrap();
    assert!(s.contains("Disarmed"), "{s}");
    assert!(
        p.command(r#"{"type":"undo"}"#).is_ok(),
        "nothing to undo is not an error"
    );
}
