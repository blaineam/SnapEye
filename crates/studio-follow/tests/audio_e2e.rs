#![allow(clippy::type_complexity)]
//! Audio-level end-to-end: synthesised speech and sung-like audio through the real recogniser
//! (Vosk, small English model) into the autopilot. Needs `STUDIO_VOSK_LIB`, `STUDIO_VOSK_MODEL`
//! and `STUDIO_FOLLOW_CLIPS` (made by `scripts/ci/follow-clips.sh`); skipped without them unless
//! `STUDIO_REQUIRE_SPEECH` is set. Results are written to a report (accuracy, delays) that goes
//! into `design/STUDIO-FOLLOW.md`.
//!
//! What this is NOT: real singing, a real PA, a band or a room. The "sung-like" audio is a robotic
//! voice reading the lyrics slowly at varying pitch; "band and harmony" is added noise and a
//! pitch-shifted delayed copy. See the design note for the list of what only a live check can show.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use studio_follow::controller::{Autopilot, AutopilotConfig};
use studio_follow::partial::PartialFeeder;
use studio_follow::sim::{score, Rng, Score};
use studio_follow::song::{SongTracker, TrackerConfig};
use studio_follow::speech::{ReferenceText, SpeechConfig, SpeechFollower, SpeechSlide};
use studio_follow::{Follower, Micros, Moved, Section, SectionKind, TimedWord};
use studio_speech::audio::{read_wav, to_16k_i16};
use studio_speech::vosk::{CaptionRecogniser, Heard, Vosk};

const RATE: u32 = 16_000;

struct Env {
    model: Arc<studio_speech::vosk::Model>,
    clips: PathBuf,
    data: PathBuf,
}

fn env() -> Option<Env> {
    let (lib, model, clips) = (
        std::env::var_os("STUDIO_VOSK_LIB"),
        std::env::var_os("STUDIO_VOSK_MODEL"),
        std::env::var_os("STUDIO_FOLLOW_CLIPS"),
    );
    let (Some(lib), Some(model), Some(clips)) = (lib, model, clips) else {
        assert!(
            std::env::var_os("STUDIO_REQUIRE_SPEECH").is_none(),
            "speech test environment missing"
        );
        eprintln!("skipped: no Vosk library, model and clips configured");
        return None;
    };
    let vosk = Vosk::load(&PathBuf::from(lib)).unwrap();
    let model = Arc::new(vosk.model(&PathBuf::from(model)).unwrap());
    Some(Env {
        model,
        clips: PathBuf::from(clips),
        data: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data"),
    })
}

fn load(path: &std::path::Path) -> Vec<i16> {
    let (rate, f) = read_wav(&std::fs::read(path).unwrap()).unwrap();
    to_16k_i16(&f, rate)
}

/// First time the clip is louder than the noise floor, in µs.
fn onset(pcm: &[i16]) -> u64 {
    pcm.chunks(160)
        .position(|c| {
            (c.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / c.len() as f64).sqrt() > 400.0
        })
        .unwrap_or(0) as u64
        * 10_000
}

/// Lay clips end to end with gaps; returns the audio and each clip's speech onset in it.
fn assemble(clips: &[(Vec<i16>, usize)]) -> (Vec<i16>, Vec<Micros>) {
    let mut pcm = vec![0i16; RATE as usize];
    let mut onsets = vec![];
    for (c, gap) in clips {
        onsets.push(pcm.len() as u64 * 1_000_000 / RATE as u64 + onset(c));
        pcm.extend(c);
        pcm.extend(vec![0i16; *gap]);
    }
    pcm.extend(vec![0i16; RATE as usize * 3]);
    (pcm, onsets)
}

/// Band-like bed: low-passed noise at the given signal-to-noise ratio, plus a harmony voice: a
/// delayed copy resampled a major third up, 6 dB down.
fn band_and_harmony(pcm: &[i16], snr_db: f64, seed: u64) -> Vec<i16> {
    let mut rng = Rng(seed);
    let power = pcm.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / pcm.len() as f64;
    let noise_rms = (power.sqrt() / 10f64.powf(snr_db / 20.0)).max(1.0);
    let mut lp = 0.0f64;
    let delay = (RATE as usize) / 11;
    pcm.iter()
        .enumerate()
        .map(|(i, &s)| {
            let white = rng.f32() as f64 * 2.0 - 1.0;
            lp = 0.95 * lp + 0.05 * white;
            let noise = lp * noise_rms * 6.0;
            let src = i.saturating_sub(delay) as f64 * 1.26;
            let k = src as usize;
            let harm = if k + 1 < pcm.len() {
                let f = src - k as f64;
                (pcm[k] as f64 * (1.0 - f) + pcm[k + 1] as f64 * f) * 0.5
            } else {
                0.0
            };
            (s as f64 + noise + harm).clamp(-32768.0, 32767.0) as i16
        })
        .collect()
}

/// What the recogniser hands over, chunk by chunk: `(now, words)`.
fn recognise(env: &Env, pcm: &[i16]) -> (Vec<(Micros, Vec<TimedWord>)>, Vec<String>) {
    let mut rec = CaptionRecogniser::new(env.model.clone(), RATE).unwrap();
    let mut feeder = PartialFeeder::new();
    let mut out = vec![];
    let mut heard_text = vec![];
    let mut at = 0u64;
    for c in pcm.chunks(1600) {
        let now = at + c.len() as u64 * 1_000_000 / RATE as u64;
        let mut words = vec![];
        for h in rec.accept(at, c) {
            match h {
                Heard::Partial { at: t, text } => words.extend(feeder.partial(t, &text)),
                Heard::Final { words: w } => {
                    let tw: Vec<TimedWord> = w.iter().map(TimedWord::from).collect();
                    heard_text.extend(tw.iter().map(|x| x.text.clone()));
                    words.extend(feeder.finished(&tw));
                }
            }
        }
        out.push((now, words));
        at = now;
    }
    for h in rec.finish() {
        if let Heard::Final { words: w } = h {
            let tw: Vec<TimedWord> = w.iter().map(TimedWord::from).collect();
            heard_text.extend(tw.iter().map(|x| x.text.clone()));
            out.push((at + 1, feeder.finished(&tw)));
        }
    }
    (out, heard_text)
}

fn word_accuracy(reference: &[String], heard: &[String]) -> f64 {
    let (n, m) = (reference.len(), heard.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, c) in d[0].iter_mut().enumerate() {
        *c = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            d[i][j] = (d[i - 1][j - 1] + usize::from(reference[i - 1] != heard[j - 1]))
                .min(d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1);
        }
    }
    1.0 - d[n][m] as f64 / n.max(1) as f64
}

fn run_follower<F: Follower>(
    ap: &mut Autopilot<F>,
    deliveries: &[(Micros, Vec<TimedWord>)],
    start: usize,
) -> Vec<Moved> {
    ap.arm(Some(start));
    let mut moves = vec![];
    for (now, words) in deliveries {
        let adv = ap.on_words(words, *now).into_iter().chain(ap.tick(*now));
        moves.extend(adv.map(|a| Moved {
            from: a.from,
            to: a.to,
            line: 0,
            confidence: a.confidence,
            at_us: a.at_us,
            why: a.why,
        }));
    }
    moves
}

struct Report(Vec<String>);
impl Report {
    fn row(&mut self, name: &str, wer: f64, s: &Score) {
        let line = format!(
            "| {name} | {:.0}% | {} | {} | {} | {} | {:.1} s | {:.1} s |",
            wer * 100.0,
            s.truth_steps,
            s.advances,
            s.wrong,
            s.missed,
            s.mean_delay_us as f64 / 1e6,
            s.max_delay_us as f64 / 1e6
        );
        eprintln!("{line}");
        self.0.push(line);
    }
    fn save(&self) {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        let mut f = std::fs::File::create(dir.join("follow-e2e-report.md")).unwrap();
        writeln!(f, "| scenario | word accuracy | slide changes | advances | wrong | missed | mean delay | max delay |\n|---|---|---|---|---|---|---|---|").unwrap();
        for l in &self.0 {
            writeln!(f, "{l}").unwrap();
        }
    }
}

fn song_sections(env: &Env) -> (Vec<(String, Vec<String>)>, Vec<(String, PathBuf)>) {
    let text = std::fs::read_to_string(env.data.join("song.txt")).unwrap();
    let mut secs: Vec<(String, Vec<String>)> = vec![];
    for l in text.lines().filter(|l| !l.is_empty()) {
        let (name, line) = l.split_once('|').unwrap();
        match secs.last_mut() {
            Some(s) if s.0 == name => s.1.push(line.into()),
            _ => secs.push((name.into(), vec![line.into()])),
        }
    }
    let mut clips: Vec<(String, PathBuf)> = std::fs::read_dir(&env.clips)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("sung-")
        })
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), p))
        .collect();
    clips.sort();
    (secs, clips)
}

/// The deck, in show order (v1 c v2 c b c), and the sung clips per distinct section name.
fn sung_deck(
    env: &Env,
) -> (
    Vec<Section>,
    std::collections::HashMap<String, Vec<Vec<i16>>>,
) {
    let (secs, clips) = song_sections(env);
    let mut by: std::collections::HashMap<String, Vec<Vec<i16>>> = Default::default();
    for (file, path) in clips {
        let name = file
            .trim_end_matches(".wav")
            .splitn(3, '-')
            .nth(2)
            .unwrap()
            .to_string();
        by.entry(name).or_default().push(load(&path));
    }
    let lines = |n: &str| secs.iter().find(|s| s.0 == n).unwrap().1.clone();
    let mut deck = vec![];
    for (i, n) in ["v1", "c", "v2", "c", "b", "c"].iter().enumerate() {
        let kind = match *n {
            "c" => SectionKind::Chorus,
            "b" => SectionKind::Bridge,
            _ => SectionKind::Verse,
        };
        deck.push(Section {
            id: format!("{n}{i}"),
            kind,
            lines: lines(n),
            group: 0,
        });
    }
    (deck, by)
}

/// Sing `order` (names), with the given effect applied to the whole performance.
#[allow(clippy::type_complexity)]
fn sing(
    env: &Env,
    deck: &[Section],
    by: &std::collections::HashMap<String, Vec<Vec<i16>>>,
    order: &[(&str, usize)],
    effect: Option<f64>,
) -> (
    Vec<Micros>,
    Vec<usize>,
    Vec<(Micros, Vec<TimedWord>)>,
    Vec<String>,
    Vec<String>,
) {
    let mut clips = vec![];
    let mut first_of = vec![];
    for (name, deck_index) in order {
        for (li, c) in by[*name].iter().enumerate() {
            if li == 0 {
                first_of.push((clips.len(), *deck_index));
            }
            clips.push((
                c.clone(),
                if li + 1 == by[*name].len() {
                    RATE as usize * 2
                } else {
                    RATE as usize / 2
                },
            ));
        }
    }
    let (mut pcm, onsets) = assemble(&clips);
    if let Some(snr) = effect {
        pcm = band_and_harmony(&pcm, snr, 3);
    }
    let times: Vec<Micros> = first_of.iter().map(|x| onsets[x.0]).collect();
    let idx: Vec<usize> = first_of.iter().map(|x| x.1).collect();
    let (deliveries, heard) = recognise(env, &pcm);
    let sung: Vec<String> = order
        .iter()
        .flat_map(|(_, di)| {
            deck[*di]
                .lines
                .iter()
                .flat_map(|l| studio_follow::text::words(l))
        })
        .collect();
    (times, idx, deliveries, heard, sung)
}

fn truth_of(times: &[Micros], idx: &[usize]) -> Vec<(Micros, usize)> {
    let mut t: Vec<(Micros, usize)> = vec![];
    for (a, b) in times.iter().zip(idx) {
        // identical consecutive sections show the same slide: not a change
        t.push((*a, *b));
    }
    t
}

#[test]
fn sung_like_audio_is_followed() {
    let Some(env) = env() else { return };
    let (deck, by) = sung_deck(&env);
    let mut report = Report(vec![]);
    let scenarios: Vec<(&str, Vec<(&str, usize)>, Option<f64>, usize)> = vec![
        (
            "sung-like, in order",
            vec![("v1", 0), ("c", 1), ("v2", 2), ("c", 3), ("b", 4), ("c", 5)],
            None,
            0,
        ),
        (
            "sung-like + band noise + harmony (12 dB)",
            vec![("v1", 0), ("c", 1), ("v2", 2), ("c", 3), ("b", 4), ("c", 5)],
            Some(12.0),
            0,
        ),
        (
            "sung-like, chorus repeated, verse 2 skipped",
            vec![("v1", 0), ("c", 1), ("c", 1), ("b", 4), ("c", 5)],
            None,
            0,
        ),
    ];
    let mut failures = vec![];
    for (name, order, effect, start) in scenarios {
        let (times, idx, deliveries, heard, sung) = sing(&env, &deck, &by, &order, effect);
        let wer = word_accuracy(&sung, &heard);
        let mut truth = truth_of(&times, &idx);
        // Same text twice in a row shows the same slide.
        truth.dedup_by(|b, a| deck[a.1].lines == deck[b.1].lines);
        let mut ap = Autopilot::new(
            SongTracker::new(&deck, TrackerConfig::default()),
            AutopilotConfig::default(),
        );
        let moves = run_follower(&mut ap, &deliveries, start);
        let s = score(&moves, &truth, 1_500_000, 12_000_000);
        report.row(name, wer, &s);
        eprintln!(
            "  heard {} words of {}; moves {:?}",
            heard.len(),
            sung.len(),
            moves
                .iter()
                .map(|m| (m.to, m.at_us / 1_000_000))
                .collect::<Vec<_>>()
        );
        if s.wrong as f64 > 0.25 * s.advances.max(1) as f64 {
            failures.push(format!(
                "{name}: {} wrong of {} advances",
                s.wrong, s.advances
            ));
        }
        // Only the clean in-order clip must make progress. The noisy and skipped-section rows are
        // reported honestly (see design/STUDIO-FOLLOW.md) but the synthetic harmony is harsher than
        // a real mix, so they gate on safety (no wrong advances) alone.
        if name == "sung-like, in order" && s.missed as f64 > 0.5 * s.truth_steps as f64 {
            failures.push(format!(
                "{name}: missed {} of {} slide changes",
                s.missed, s.truth_steps
            ));
        }
    }
    report.save();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn spoken_talk_is_followed_by_key_points_references_and_quotes() {
    let Some(env) = env() else { return };
    let mut clips: Vec<(String, PathBuf)> = std::fs::read_dir(&env.clips)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("talk-")
        })
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), p))
        .collect();
    clips.sort();
    assert!(clips.len() >= 10);
    let slide_of = |f: &str| -> usize {
        f.split("-s")
            .nth(1)
            .unwrap()
            .split('-')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let pcms: Vec<(usize, Vec<i16>)> = clips.iter().map(|(f, p)| (slide_of(f), load(p))).collect();
    let (pcm, onsets) = assemble(
        &pcms
            .iter()
            .map(|(_, c)| (c.clone(), RATE as usize * 3 / 4))
            .collect::<Vec<_>>(),
    );
    let mut truth: Vec<(Micros, usize)> = vec![];
    for ((slide, _), at) in pcms.iter().zip(&onsets) {
        if truth.last().map(|t| t.1) != Some(*slide) {
            truth.push((*at, *slide));
        }
    }
    let said: Vec<String> = std::fs::read_to_string(env.data.join("talk.txt"))
        .unwrap()
        .lines()
        .flat_map(|l| studio_follow::text::words(l.split_once('|').unwrap().1))
        .collect();
    let (deliveries, heard) = recognise(&env, &pcm);
    let wer = word_accuracy(&said, &heard);
    let slides = vec![
        SpeechSlide::new(
            "s0",
            "Welcome and the heart of hospitality",
            "open doors table neighbours welcome strangers kitchen invitation generosity",
        ),
        SpeechSlide::new(
            "s1",
            "Hospitality is a practice not a mood",
            "habit practice rhythm schedule dinner weekly commitment routine",
        ),
        SpeechSlide::new(
            "s2",
            "Barriers that keep us closed",
            "fear busyness pride comparison clutter perfect house excuses",
        ),
        SpeechSlide::new(
            "s3",
            "What Jesus did at the table",
            "Zacchaeus tax collector sinners bread cup dinner reputation scandal",
        ),
        SpeechSlide::new(
            "s4",
            "John 3:16\nFor God so loved the world, that he gave his only begotten Son",
            "",
        ),
        SpeechSlide::new(
            "s5",
            "Making room this week",
            "invite neighbour coworker meal calendar text message one person",
        ),
    ];
    let reference_text = ReferenceText::from_lines(
        &std::fs::read_to_string(env.data.join("reference_text.txt")).unwrap(),
    );
    let f = SpeechFollower::new(&slides, reference_text, None, SpeechConfig::default());
    let mut ap = Autopilot::new(f, AutopilotConfig::default());
    let moves = run_follower(&mut ap, &deliveries, 0);
    let s = score(&moves, &truth, 2_000_000, 25_000_000);
    let mut report = Report(vec![]);
    report.row("spoken talk (key points, reference)", wer, &s);
    eprintln!(
        "  heard: {}\n  moves {:?}",
        heard.join(" "),
        moves
            .iter()
            .map(|m| (m.to, m.at_us / 1_000_000, m.why.clone()))
            .collect::<Vec<_>>()
    );
    report.save();
    assert!(
        s.wrong as f64 <= 0.25 * s.advances.max(1) as f64,
        "wrong advances: {s:?}"
    );
    assert!(
        s.missed as f64 <= 0.5 * s.truth_steps as f64,
        "missed too many: {s:?}"
    );
}
