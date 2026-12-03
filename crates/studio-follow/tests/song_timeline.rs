//! Timeline tests: invented songs performed with injected recognition errors; the tracker must
//! advance within a stated time of each section really starting, with a stated wrong-advance rate.
mod fixtures;
use fixtures::*;
use studio_follow::sim::{perform, score, Errors};
use studio_follow::song::{SongTracker, TrackerConfig};
use studio_follow::{Follower, Moved};

const WORD_US: u64 = 450_000;

fn run(
    sections: &[studio_follow::Section],
    order: &[usize],
    err: &Errors,
    seed: u64,
) -> (Vec<Moved>, studio_follow::sim::Generated) {
    let g = perform(sections, order, err, seed, WORD_US, 1_000_000);
    let mut t = SongTracker::new(sections, TrackerConfig::default());
    let mut moves = vec![];
    for w in &g.words {
        if let Some(m) = Follower::push(&mut t, w) {
            moves.push(m);
        }
    }
    (moves, g)
}

#[test]
fn clean_singing_in_order_follows_every_section() {
    let secs = song_a(0, "a");
    let order: Vec<usize> = (0..secs.len()).collect();
    let (moves, g) = run(&secs, &order, &Errors::clean(), 1);
    let s = score(&moves, &g.truth, 1_500_000, 4_000_000);
    println!("{s:?}");
    assert_eq!(s.wrong, 0);
    assert_eq!(s.missed, 0, "{moves:?}");
}

#[test]
fn noisy_singing_in_order_has_no_wrong_advances_and_timely_ones() {
    let secs = song_a(0, "a");
    let order: Vec<usize> = (0..secs.len()).collect();
    let mut tot = (0, 0, 0, 0u64, 0usize);
    for seed in 0..40 {
        let (moves, g) = run(&secs, &order, &Errors::noisy(), seed);
        let s = score(&moves, &g.truth, 1_500_000, 8_000_000);
        tot.0 += s.truth_steps;
        tot.1 += s.wrong;
        tot.2 += s.missed;
        tot.3 = tot.3.max(s.max_delay_us);
        tot.4 += s.advances;
    }
    println!(
        "steps {} wrong {} missed {} max delay {} us advances {}",
        tot.0, tot.1, tot.2, tot.3, tot.4
    );
    assert!(
        tot.1 as f64 / tot.4 as f64 <= 0.02,
        "wrong advance rate too high"
    );
    assert!(tot.2 as f64 / tot.0 as f64 <= 0.05, "missed too many");
}

#[allow(clippy::too_many_arguments)]
fn check(
    name: &str,
    secs: &[studio_follow::Section],
    order: &[usize],
    err: &Errors,
    seeds: u64,
    max_wrong: f64,
    max_missed: f64,
    late_us: u64,
) {
    let (mut steps, mut wrong, mut missed, mut adv, mut maxd) = (0, 0, 0, 0, 0u64);
    for seed in 0..seeds {
        let (moves, g) = run(secs, order, err, seed);
        let s = score(&moves, &g.truth, 1_500_000, late_us);
        steps += s.truth_steps;
        wrong += s.wrong;
        missed += s.missed;
        adv += s.advances;
        maxd = maxd.max(s.max_delay_us);
    }
    println!(
        "{name}: steps {steps} advances {adv} wrong {wrong} missed {missed} max delay {:.1}s",
        maxd as f64 / 1e6
    );
    assert!(
        wrong as f64 / adv.max(1) as f64 <= max_wrong,
        "{name}: wrong rate {wrong}/{adv}"
    );
    assert!(
        missed as f64 / steps as f64 <= max_missed,
        "{name}: missed {missed}/{steps}"
    );
}

#[test]
fn repeated_chorus_does_not_move_the_slide_and_does_not_confuse_what_follows() {
    let secs = song_a(0, "a");
    check(
        "repeat chorus",
        &secs,
        &[0, 1, 1, 2, 3, 4, 5],
        &Errors::noisy(),
        30,
        0.03,
        0.06,
        8_000_000,
    );
}

#[test]
fn skipped_verse_and_reordered_bridge_are_followed() {
    let secs = song_a(0, "a");
    check(
        "skip verse",
        &secs,
        &[0, 1, 3, 4, 5],
        &Errors::noisy(),
        30,
        0.04,
        0.10,
        8_000_000,
    );
    check(
        "bridge first",
        &secs,
        &[0, 1, 4, 2, 3, 5],
        &Errors::noisy(),
        30,
        0.04,
        0.10,
        8_000_000,
    );
}

#[test]
fn whole_set_of_two_songs_including_reorder() {
    let mut secs = song_a(0, "a");
    secs.extend(song_b(1, "b"));
    let n = secs.len();
    let in_order: Vec<usize> = (0..n).collect();
    check(
        "set in order",
        &secs,
        &in_order,
        &Errors::noisy(),
        20,
        0.03,
        0.06,
        8_000_000,
    );
    let b_first: Vec<usize> = (6..n).chain(0..6).collect();
    check(
        "set song b first",
        &secs,
        &b_first,
        &Errors::noisy(),
        20,
        0.05,
        0.12,
        10_000_000,
    );
}

#[test]
fn heavy_errors_never_produce_wild_jumps() {
    let secs = song_a(0, "a");
    let order: Vec<usize> = (0..secs.len()).collect();
    let mut bad = Errors::noisy();
    bad.drop = 0.35;
    bad.substitute = 0.3;
    bad.base_confidence = 0.45;
    bad.dip = 0.1;
    let (mut wrong, mut adv) = (0, 0);
    for seed in 0..30 {
        let (moves, g) = run(&secs, &order, &bad, seed);
        let s = score(&moves, &g.truth, 2_000_000, 20_000_000);
        wrong += s.wrong;
        adv += s.advances;
    }
    println!("heavy: wrong {wrong} of {adv}");
    assert!(wrong as f64 / adv.max(1) as f64 <= 0.10);
}

#[test]
fn a_long_tangent_in_the_middle_loses_nothing() {
    let secs = song_a(0, "a");
    let order: Vec<usize> = (0..secs.len()).collect();
    let g = perform(&secs, &order, &Errors::clean(), 3, WORD_US, 1_000_000);
    let mut t = SongTracker::new(&secs, TrackerConfig::default());
    let tangent = "thank you all so much for being here this morning if you are new with us please find the welcome table in the lobby and grab a coffee before we continue".split(' ');
    let mid = g.truth[2].0 - 1_000_000; // just before verse 2
    let mut moves = vec![];
    let mut injected = false;
    let mut shift = 0u64;
    for w in &g.words {
        if !injected && w.start_us >= mid {
            injected = true;
            let mut at = mid;
            for tw in tangent.clone() {
                let tw = studio_follow::TimedWord::new(tw, at, at + 300_000, 0.9);
                at += 330_000;
                moves.extend(Follower::push(&mut t, &tw));
            }
            shift = at - mid + 2_000_000;
        }
        let mut w = w.clone();
        w.start_us += shift;
        w.end_us += shift;
        moves.extend(Follower::push(&mut t, &w));
    }
    let truth: Vec<_> = g
        .truth
        .iter()
        .map(|&(at, s)| (if at >= mid { at + shift } else { at }, s))
        .collect();
    let s = score(&moves, &truth, 1_500_000, 8_000_000);
    println!("{s:?}");
    assert_eq!(s.wrong, 0, "{moves:?}");
    assert_eq!(s.missed, 0);
}

#[test]
fn starting_lost_in_the_middle_is_reacquired_quickly() {
    let secs = song_a(0, "a");
    let g = perform(&secs, &[4, 5], &Errors::noisy(), 5, WORD_US, 1_000_000);
    let mut t = SongTracker::new(&secs, TrackerConfig::default());
    let mut found = None;
    for w in &g.words {
        if let Some(m) = Follower::push(&mut t, w) {
            if m.to == 4 && found.is_none() {
                found = Some(m.at_us - 1_000_000);
            }
        }
    }
    let t = found.expect("never reacquired");
    println!("reacquired after {:.1}s", t as f64 / 1e6);
    assert!(t <= 6_000_000);
}
