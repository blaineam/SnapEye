//! Who spoke when: the record the director reads, whether it was recorded earlier (a replay) or
//! is being filled in live from each microphone's voice-activity detector.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use studio_core::scene::Id;
use studio_core::time::Micros;

/// Per microphone, sorted `[start, end)` stretches of speech. An open stretch (speech still going
/// on) has no end yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    mics: BTreeMap<Id, Vec<(Micros, Option<Micros>)>>,
}

/// What the director sees of the next few seconds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lookahead {
    pub from: Micros,
    pub to: Micros,
    /// How much speech each microphone has in the window.
    pub speech_us: BTreeMap<Id, Micros>,
    /// How long two or more microphones speak at once in the window.
    pub overlap_us: Micros,
    /// Microphones speaking at `from`.
    pub speaking_now: BTreeSet<Id>,
}

impl Activity {
    pub fn new() -> Self {
        Self::default()
    }

    /// Build from closed stretches, e.g. a recorded timeline.
    pub fn from_intervals<'a>(
        it: impl IntoIterator<Item = (&'a str, Vec<(Micros, Micros)>)>,
    ) -> Self {
        let mut a = Activity::new();
        for (mic, spans) in it {
            for (s, e) in spans {
                a.set(mic, true, s);
                a.set(mic, false, e);
            }
        }
        a
    }

    /// A microphone starts (`true`) or stops speaking at `at`. Out-of-order or repeated reports
    /// are ignored.
    pub fn set(&mut self, mic: &str, speaking: bool, at: Micros) {
        let v = self.mics.entry(mic.into()).or_default();
        match (v.last().copied(), speaking) {
            (Some((start, None)), false) => {
                if at >= start {
                    let n = v.len();
                    v[n - 1].1 = Some(at);
                }
            }
            (Some((_, None)), true) => {}
            (Some((_, Some(end))), true) if at < end => {}
            (_, true) => v.push((at, None)),
            (_, false) => {}
        }
    }

    pub fn mics(&self) -> impl Iterator<Item = &Id> {
        self.mics.keys()
    }

    pub fn speaking_at(&self, mic: &str, t: Micros) -> bool {
        self.mics
            .get(mic)
            .is_some_and(|v| v.iter().any(|&(s, e)| s <= t && e.is_none_or(|e| t < e)))
    }

    /// Speech of one microphone inside `[from, to)`.
    pub fn speech_in(&self, mic: &str, from: Micros, to: Micros) -> Micros {
        let Some(v) = self.mics.get(mic) else {
            return 0;
        };
        v.iter()
            .map(|&(s, e)| {
                let (s, e) = (s.max(from), e.unwrap_or(to).min(to));
                e.saturating_sub(s)
            })
            .sum()
    }

    pub fn lookahead(&self, from: Micros, block: Micros) -> Lookahead {
        let to = from.saturating_add(block);
        let mut l = Lookahead {
            from,
            to,
            ..Default::default()
        };
        let mut edges: Vec<(Micros, i32)> = Vec::new();
        for mic in self.mics.keys() {
            l.speech_us
                .insert(mic.clone(), self.speech_in(mic, from, to));
            for &(s, e) in &self.mics[mic] {
                let (s, e) = (s.max(from), e.unwrap_or(to).min(to));
                if e > s {
                    edges.push((s, 1));
                    edges.push((e, -1));
                }
            }
            if self.speaking_at(mic, from) {
                l.speaking_now.insert(mic.clone());
            }
        }
        // Ends sort before starts at the same instant, so touching stretches do not overlap.
        edges.sort();
        let (mut open, mut last) = (0, from);
        for (t, d) in edges {
            if open >= 2 {
                l.overlap_us += t - last;
            }
            open += d;
            last = t;
        }
        l
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str(s).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Activity {
        Activity::from_intervals([
            ("a", vec![(0, 4_000_000), (6_000_000, 8_000_000)]),
            ("b", vec![(3_000_000, 5_000_000)]),
        ])
    }

    #[test]
    fn speaking_at_is_half_open() {
        let a = sample();
        assert!(a.speaking_at("a", 0) && a.speaking_at("a", 3_999_999));
        assert!(!a.speaking_at("a", 4_000_000));
        assert!(!a.speaking_at("zzz", 0));
    }

    #[test]
    fn speech_in_counts_the_overlap() {
        let a = sample();
        assert_eq!(a.speech_in("a", 3_000_000, 7_000_000), 2_000_000);
        assert_eq!(a.speech_in("b", 0, 10_000_000), 2_000_000);
    }

    #[test]
    fn live_filling_with_an_open_stretch() {
        let mut a = Activity::new();
        a.set("a", true, 1_000_000);
        a.set("a", true, 1_500_000); // repeated: ignored
        assert!(a.speaking_at("a", 9_000_000));
        assert_eq!(
            a.speech_in("a", 0, 3_000_000),
            2_000_000,
            "an open stretch runs to the window's end"
        );
        a.set("a", false, 2_000_000);
        assert!(!a.speaking_at("a", 2_000_000));
        a.set("a", true, 1_900_000); // older than the end it follows: ignored
        assert_eq!(a.speech_in("a", 0, 9_000_000), 1_000_000);
        a.set("a", true, 5_000_000);
        assert!(a.speaking_at("a", 5_000_000));
    }

    #[test]
    fn lookahead_summarises_a_window() {
        let l = sample().lookahead(2_000_000, 4_000_000);
        assert_eq!(l.speech_us["a"], 2_000_000);
        assert_eq!(l.speech_us["b"], 2_000_000);
        assert_eq!(l.speaking_now.iter().collect::<Vec<_>>(), ["a"]);
        assert_eq!(
            l.overlap_us, 1_000_000,
            "a and b both speak from 3 s to 4 s"
        );
        assert_eq!(sample().lookahead(0, 10_000_000).overlap_us, 1_000_000);
        let touching = Activity::from_intervals([
            ("a", vec![(0, 1_000_000)]),
            ("b", vec![(1_000_000, 2_000_000)]),
        ]);
        assert_eq!(touching.lookahead(0, 5_000_000).overlap_us, 0);
    }

    #[test]
    fn json_round_trip() {
        let a = sample();
        let j = serde_json::to_string(&a).unwrap();
        assert_eq!(Activity::from_json(&j).unwrap(), a);
        assert!(Activity::from_json("[").is_err());
    }
}
