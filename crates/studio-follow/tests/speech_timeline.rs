//! Talk-style timelines: key points matched to invented slides, in order, out of order,
//! with tangents and recognition errors; plus spoken references and quoted verses.
use studio_follow::embed::HashEmbedder;
use studio_follow::sim::{score, speak, Errors, Talk};
use studio_follow::speech::{
    ReferenceText, SpeechConfig, SpeechEvent, SpeechFollower, SpeechSlide,
};
use studio_follow::{Follower, Moved, TimedWord};

fn deck() -> Vec<(String, String)> {
    let s = |a: &str, b: &str| (a.to_string(), b.to_string());
    vec![
        s(
            "Welcome and the heart of hospitality",
            "open doors table neighbours welcome strangers kitchen invitation generosity",
        ),
        s(
            "Hospitality is a practice not a mood",
            "habit practice rhythm schedule dinner weekly commitment routine",
        ),
        s(
            "Barriers that keep us closed",
            "fear busyness pride comparison clutter perfect house excuses",
        ),
        s(
            "What Jesus did at the table",
            "Zacchaeus tax collector sinners bread cup dinner reputation scandal",
        ),
        s(
            "Making room this week",
            "invite neighbour coworker meal calendar text message one person",
        ),
        s(
            "Closing prayer and sending",
            "bless sent scattered light blessing dismissal amen benediction",
        ),
    ]
}

fn follower(with_embed: bool) -> SpeechFollower {
    let slides: Vec<SpeechSlide> = deck()
        .iter()
        .enumerate()
        .map(|(i, (a, b))| SpeechSlide::new(&format!("s{i}"), a, b))
        .collect();
    SpeechFollower::new(
        &slides,
        ReferenceText::default(),
        with_embed.then(|| Box::new(HashEmbedder::default()) as _),
        SpeechConfig::default(),
    )
}

fn run(
    talks: &[Talk],
    err: &Errors,
    seed: u64,
    keep: f32,
    embed: bool,
) -> (Vec<Moved>, studio_follow::sim::Generated) {
    let g = speak(&deck(), talks, keep, err, seed, 350_000);
    let mut f = follower(embed);
    let mut moves = vec![];
    for w in &g.words {
        moves.extend(f.push(w));
    }
    (moves, g)
}

fn talk(order: &[usize], tangent: usize) -> Vec<Talk> {
    order
        .iter()
        .map(|&slide| Talk {
            slide,
            sentences: 4,
            tangent_words: tangent,
        })
        .collect()
}

fn errs() -> Errors {
    Errors {
        drop: 0.1,
        substitute: 0.08,
        base_confidence: 0.8,
        ..Errors::clean()
    }
}

fn check(
    name: &str,
    talks: &[Talk],
    keep: f32,
    embed: bool,
    seeds: u64,
    max_wrong: f64,
    max_missed: f64,
) {
    let (mut steps, mut wrong, mut missed, mut adv, mut maxd) = (0, 0, 0, 0, 0u64);
    let mut delay_sum = 0u64;
    for seed in 0..seeds {
        let (moves, g) = run(talks, &errs(), seed, keep, embed);
        let s = score(&moves, &g.truth, 4_000_000, 25_000_000);
        steps += s.truth_steps;
        wrong += s.wrong;
        missed += s.missed;
        adv += s.advances;
        maxd = maxd.max(s.max_delay_us);
        delay_sum += s.mean_delay_us;
    }
    println!("{name}: steps {steps} advances {adv} wrong {wrong} missed {missed} mean delay {:.1}s max delay {:.1}s", delay_sum as f64 / seeds as f64 / 1e6, maxd as f64 / 1e6);
    assert!(
        delay_sum as f64 / seeds as f64 <= 9_000_000.0,
        "{name}: mean delay too long"
    );
    assert!(maxd <= 20_000_000, "{name}: slowest advance too late");
    assert!(
        wrong as f64 / adv.max(1) as f64 <= max_wrong,
        "{name}: wrong {wrong}/{adv}"
    );
    assert!(
        missed as f64 / steps as f64 <= max_missed,
        "{name}: missed {missed}/{steps}"
    );
}

#[test]
fn prepared_order_is_followed() {
    check(
        "in order",
        &talk(&[0, 1, 2, 3, 4, 5], 0),
        0.55,
        false,
        25,
        0.08,
        0.15,
    );
    check(
        "in order + embed",
        &talk(&[0, 1, 2, 3, 4, 5], 0),
        0.55,
        true,
        25,
        0.08,
        0.15,
    );
}

#[test]
fn skips_and_going_back_are_followed() {
    check(
        "skip a slide",
        &talk(&[0, 1, 3, 4, 5], 0),
        0.55,
        false,
        25,
        0.1,
        0.2,
    );
    check(
        "go back",
        &talk(&[0, 1, 2, 1, 3, 4, 5], 0),
        0.55,
        false,
        25,
        0.12,
        0.2,
    );
}

#[test]
fn tangents_do_not_lose_the_place() {
    check(
        "tangents",
        &talk(&[0, 1, 2, 3, 4, 5], 25),
        0.55,
        false,
        25,
        0.1,
        0.2,
    );
}

fn feed(f: &mut SpeechFollower, text: &str, mut at: u64) -> (u64, Vec<Moved>) {
    let mut moves = vec![];
    for w in text.split_whitespace() {
        moves.extend(f.push(&TimedWord::new(w, at, at + 280_000, 0.9)));
        at += 330_000;
    }
    (at, moves)
}

#[test]
fn spoken_reference_goes_to_the_reference_slide_and_notes_unknown_ones() {
    let slides = vec![
        SpeechSlide::new("intro", "Welcome to the service", ""),
        SpeechSlide::new(
            "jn",
            "John 3:16\nFor God so loved the world, that he gave his only begotten Son",
            "",
        ),
        SpeechSlide::new(
            "rom",
            "Romans 8:28-30\nAnd we know that all things work together for good",
            "",
        ),
    ];
    let mut f = SpeechFollower::new(
        &slides,
        ReferenceText::default(),
        None,
        SpeechConfig::default(),
    );
    let (at, moves) = feed(&mut f, "friends please turn with me to Romans chapter eight verse twenty nine and let us read together", 1_000_000);
    assert_eq!(moves.len(), 1, "{moves:?}");
    assert_eq!(moves[0].to, 2);
    let (_, moves) = feed(
        &mut f,
        "now John three sixteen is the verse everybody knows",
        at,
    );
    assert_eq!(moves.last().map(|m| m.to), Some(1));
    // A reference with no slide and no ReferenceText: reported, nothing invented, no slide change.
    let (_, moves) = feed(
        &mut f,
        "and also look at Isaiah fifty three verse five when you get home",
        at + 20_000_000,
    );
    assert!(moves.is_empty());
    let ev = f.take_events();
    assert!(ev.iter().any(|e| matches!(e, SpeechEvent::Reference { reference, slide: None, text: None, .. } if reference.display() == "Isaiah 53:5")), "{ev:?}");
}

#[test]
fn reference_at_the_end_of_a_pause_still_counts() {
    let slides = vec![
        SpeechSlide::new("a", "x", ""),
        SpeechSlide::new("jn", "John 3:16 for God so loved", ""),
    ];
    let mut f = SpeechFollower::new(
        &slides,
        ReferenceText::default(),
        None,
        SpeechConfig::default(),
    );
    let (at, moves) = feed(&mut f, "open to John three sixteen", 1_000_000);
    assert!(moves.is_empty());
    let m = f.tick(at + 1_200_000).expect("settled after the pause");
    assert_eq!(m.to, 1);
}

#[test]
fn quoted_verse_is_recognised_from_the_users_reference_file() {
    let reference_text = ReferenceText::from_lines("John 3:16 For God so loved the world, that he gave his only begotten Son, that whosoever believeth in him should not perish\nJohn 3:17 For God sent not his Son into the world to condemn the world");
    assert_eq!(reference_text.verses.len(), 2);
    assert!(reference_text
        .lookup(&reference_text.verses[0].0)
        .unwrap()
        .starts_with("For God so loved"));
    let slides = vec![
        SpeechSlide::new("intro", "Welcome", ""),
        SpeechSlide::new("jn", "John 3:16", ""),
    ];
    let mut f = SpeechFollower::new(&slides, reference_text, None, SpeechConfig::default());
    let (_, moves) = feed(&mut f, "you know it says for god so loved the world that he gave his only begotten son that whoever believes in him", 1_000_000);
    assert_eq!(moves.last().map(|m| m.to), Some(1), "{moves:?}");
    assert!(f.take_events().iter().any(
        |e| matches!(e, SpeechEvent::Quote { reference, .. } if reference.display() == "John 3:16")
    ));
}

#[test]
fn no_text_is_invented_without_a_reference_text() {
    let slides = vec![SpeechSlide::new("intro", "Welcome", "")];
    let mut f = SpeechFollower::new(
        &slides,
        ReferenceText::default(),
        None,
        SpeechConfig::default(),
    );
    feed(&mut f, "turn to John three sixteen please", 1_000_000);
    f.tick(10_000_000);
    for e in f.take_events() {
        if let SpeechEvent::Reference { text, .. } = e {
            assert!(text.is_none());
        }
    }
}
