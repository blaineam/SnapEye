//! Auto layout: the same armed/override rules as the auto-director, for layouts.
//!
//! - Picture-in-picture while a video or deck plays, and back when it ends.
//! - Guests joining or leaving change the layout at once: a gallery sized to the feeds (2, 3, 4,
//!   6, 9 or 16 tiles), the new guest in the next `camN` slot.
//! - More feeds than one gallery page holds rotate through pages.
//! - With two to four feeds, the person speaking becomes the large `cam1` tile of a speaker strip,
//!   but only once they have held the floor for the dwell time, so a quick interjection does not
//!   shuffle the screen.
//!
//! A manual layout change holds all of it off for a while.

use std::collections::{BTreeMap, BTreeSet};

use studio_core::scene::Id;
use studio_core::time::{secs, Micros};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutRules {
    /// Layout while content (a video, a deck) is playing.
    pub playing_layout: Id,
    /// Layout when nothing is playing and there are fewer than two feeds.
    pub idle_layout: Id,
    /// With two or more feeds and nothing playing, use a gallery instead of `idle_layout`.
    pub gallery_when_idle: bool,
    /// Enlarge the speaker (a speaker strip) when there are 2 to 4 feeds.
    pub speaker_enlarge: bool,
    /// How long someone must keep speaking before they take the large tile.
    pub speaker_dwell_us: Micros,
    /// Feeds beyond this many are shown on rotating pages.
    pub gallery_page: usize,
    pub page_every_us: Micros,
    /// A layout stays at least this long before the next change caused by content or speakers
    /// (guests joining or leaving always apply at once).
    pub min_hold_us: Micros,
    /// After a manual layout change the rules stay quiet this long.
    pub override_hold_us: Micros,
}

impl Default for LayoutRules {
    fn default() -> Self {
        LayoutRules {
            playing_layout: "pip-br".into(),
            idle_layout: "full-cam1".into(),
            gallery_when_idle: true,
            speaker_enlarge: false,
            speaker_dwell_us: secs(3),
            gallery_page: 9,
            page_every_us: secs(8),
            min_hold_us: secs(3),
            override_hold_us: secs(15),
        }
    }
}

/// What the host knows about the show right now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutInputs {
    pub content_playing: bool,
    /// The source filling the `content` slot, when there is one.
    pub content: Option<Id>,
    /// Camera and guest feeds available, in a stable order (joiners at the end).
    pub feeds: Vec<Id>,
    /// Feeds that are speaking now.
    pub speaking: BTreeSet<Id>,
}

/// What to put on screen: a layout and which source fills each slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutCommand {
    pub layout: Id,
    pub slots: BTreeMap<Id, Id>,
}

#[derive(Clone, Debug, Default)]
pub struct AutoLayout {
    rules: Option<LayoutRules>,
    armed: bool,
    override_until: Option<Micros>,
    last_change: Option<Micros>,
    last_feeds: Option<usize>,
    /// The feed that has the large tile.
    lead: Option<Id>,
    /// A feed that has started speaking, and since when (the dwell clock).
    challenger: Option<(Id, Micros)>,
}

/// The gallery size that holds `n` feeds.
pub fn gallery_size(n: usize) -> usize {
    [2usize, 3, 4, 6, 9, 16]
        .into_iter()
        .find(|s| *s >= n)
        .unwrap_or(16)
}

impl AutoLayout {
    pub fn set_rules(&mut self, rules: Option<LayoutRules>) {
        self.rules = rules;
    }
    pub fn armed(&self) -> bool {
        self.armed
    }
    pub fn set_armed(&mut self, on: bool) {
        self.armed = on;
    }
    pub fn overridden(&self, now: Micros) -> bool {
        self.override_until.is_some_and(|u| now < u)
    }
    /// A person changed the layout: hold off.
    pub fn manual(&mut self, now: Micros) {
        if let Some(r) = &self.rules {
            self.override_until = Some(now.saturating_add(r.override_hold_us));
            self.last_change = Some(now);
        }
    }
    /// Hand control back now.
    pub fn resume(&mut self) {
        self.override_until = None;
    }
    pub fn rules(&self) -> Option<&LayoutRules> {
        self.rules.as_ref()
    }

    /// Who holds the large tile, after the dwell rule.
    fn update_lead(&mut self, now: Micros, inputs: &LayoutInputs, dwell: Micros) {
        if self
            .lead
            .as_ref()
            .is_some_and(|l| !inputs.feeds.contains(l))
        {
            self.lead = None;
        }
        let speaker = inputs
            .feeds
            .iter()
            .find(|f| inputs.speaking.contains(*f))
            .cloned();
        match (&self.lead, speaker) {
            (None, Some(s)) => {
                self.lead = Some(s);
                self.challenger = None;
            }
            (Some(l), Some(s)) if *l != s && !inputs.speaking.contains(l) => match &self.challenger
            {
                Some((c, since)) if *c == s => {
                    if now.saturating_sub(*since) >= dwell {
                        self.lead = Some(s);
                        self.challenger = None;
                    }
                }
                _ => self.challenger = Some((s, now)),
            },
            _ => self.challenger = None,
        }
    }

    fn plan(&self, now: Micros, inputs: &LayoutInputs) -> Option<LayoutCommand> {
        let r = self.rules.as_ref()?;
        let n = inputs.feeds.len();
        let mut feeds: Vec<Id> = inputs.feeds.clone();
        let mut slots = BTreeMap::new();
        if let Some(c) = &inputs.content {
            slots.insert("content".to_string(), c.clone());
        }
        let fill = |slots: &mut BTreeMap<Id, Id>, feeds: &[Id], max: usize| {
            for (i, f) in feeds.iter().take(max).enumerate() {
                slots.insert(format!("cam{}", i + 1), f.clone());
            }
        };
        let layout = if inputs.content_playing {
            if r.speaker_enlarge {
                if let Some(l) = &self.lead {
                    feeds.retain(|f| f != l);
                    feeds.insert(0, l.clone());
                }
            }
            fill(&mut slots, &feeds, 1);
            r.playing_layout.clone()
        } else if r.gallery_when_idle && n >= 2 {
            if r.speaker_enlarge && n <= 4 && self.lead.is_some() {
                let l = self.lead.clone()?;
                feeds.retain(|f| *f != l);
                feeds.insert(0, l);
                fill(&mut slots, &feeds, n);
                format!("speaker-strip-{n}")
            } else if n > r.gallery_page.max(1) {
                let page = r.gallery_page.clamp(1, 16);
                let pages = n.div_ceil(page);
                let which = (now / r.page_every_us.max(1)) as usize % pages;
                let chunk: Vec<Id> = feeds
                    .iter()
                    .skip(which * page)
                    .take(page)
                    .cloned()
                    .collect();
                fill(&mut slots, &chunk, page);
                format!("gallery-{}", gallery_size(chunk.len()))
            } else {
                fill(&mut slots, &feeds, n);
                format!("gallery-{}", gallery_size(n))
            }
        } else {
            fill(&mut slots, &feeds, 1);
            r.idle_layout.clone()
        };
        Some(LayoutCommand { layout, slots })
    }

    /// What to show now, if it differs from `current` (the layout and slots on screen).
    pub fn tick(
        &mut self,
        now: Micros,
        inputs: &LayoutInputs,
        current: Option<(&Id, &BTreeMap<Id, Id>)>,
    ) -> Option<LayoutCommand> {
        let dwell = self.rules.as_ref()?.speaker_dwell_us;
        self.update_lead(now, inputs, dwell);
        let joined_or_left = self.last_feeds.is_some_and(|n| n != inputs.feeds.len());
        self.last_feeds = Some(inputs.feeds.len());
        if !self.armed || self.overridden(now) {
            return None;
        }
        let want = self.plan(now, inputs)?;
        // Showing it already: the layout matches and every slot we would fill holds that source.
        // (Other slots the scene fills, such as a fixed content slot, are not ours to compare.)
        if current.is_some_and(|(l, s)| {
            *l == want.layout && want.slots.iter().all(|(k, v)| s.get(k) == Some(v))
        }) {
            return None;
        }
        let hold = self.rules.as_ref()?.min_hold_us;
        if !joined_or_left
            && self
                .last_change
                .is_some_and(|l| now.saturating_sub(l) < hold)
        {
            return None;
        }
        self.last_change = Some(now);
        Some(want)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> LayoutRules {
        LayoutRules {
            speaker_enlarge: true,
            ..LayoutRules::default()
        }
    }
    fn armed(r: LayoutRules) -> AutoLayout {
        let mut a = AutoLayout::default();
        a.set_rules(Some(r));
        a.set_armed(true);
        a
    }
    fn feeds(n: usize) -> Vec<Id> {
        (1..=n).map(|i| format!("p{i}")).collect()
    }
    fn inputs(n: usize) -> LayoutInputs {
        LayoutInputs {
            feeds: feeds(n),
            ..Default::default()
        }
    }
    /// Apply a command as the studio would and return what is "on screen" next time.
    fn screen(c: &Option<LayoutCommand>, before: &Option<LayoutCommand>) -> Option<LayoutCommand> {
        c.clone().or_else(|| before.clone())
    }
    fn cur(c: &Option<LayoutCommand>) -> Option<(&Id, &BTreeMap<Id, Id>)> {
        c.as_ref().map(|c| (&c.layout, &c.slots))
    }

    #[test]
    fn unarmed_or_ruleless_does_nothing() {
        let mut a = AutoLayout::default();
        a.set_armed(true);
        assert_eq!(a.tick(0, &inputs(3), None), None, "no rules");
        let mut a = armed(rules());
        a.set_armed(false);
        assert_eq!(a.tick(0, &inputs(3), None), None);
    }

    #[test]
    fn gallery_sizes_round_up_to_the_available_layouts() {
        let want = [
            (1, 2),
            (2, 2),
            (3, 3),
            (4, 4),
            (5, 6),
            (6, 6),
            (7, 9),
            (9, 9),
            (10, 16),
            (40, 16),
        ];
        for (n, g) in want {
            assert_eq!(gallery_size(n), g, "{n}");
        }
    }

    #[test]
    fn pip_while_content_plays_and_back_when_it_ends() {
        let mut a = armed(LayoutRules {
            gallery_when_idle: false,
            ..LayoutRules::default()
        });
        let mut i = LayoutInputs {
            content_playing: true,
            content: Some("deck".into()),
            feeds: feeds(1),
            ..Default::default()
        };
        let c = a.tick(secs(10), &i, None).unwrap();
        assert_eq!(c.layout, "pip-br");
        assert_eq!(
            (c.slots["content"].as_str(), c.slots["cam1"].as_str()),
            ("deck", "p1")
        );
        i.content_playing = false;
        let on = Some(c);
        assert_eq!(a.tick(secs(11), &i, cur(&on)), None, "held for the minimum");
        assert_eq!(a.tick(secs(14), &i, cur(&on)).unwrap().layout, "full-cam1");
    }

    #[test]
    fn guests_joining_and_leaving_change_the_gallery_at_once_and_take_the_next_slot() {
        let mut a = armed(LayoutRules {
            speaker_enlarge: false,
            ..LayoutRules::default()
        });
        let mut on = None;
        let c = a.tick(secs(10), &inputs(2), cur(&on));
        assert_eq!(c.as_ref().unwrap().layout, "gallery-2");
        on = screen(&c, &on);
        // a guest joins one second later: no waiting for the minimum hold
        let c = a.tick(secs(11), &inputs(3), cur(&on)).unwrap();
        assert_eq!(c.layout, "gallery-3");
        assert_eq!(c.slots["cam3"], "p3", "the new guest is in the next slot");
        on = Some(c);
        let c = a.tick(secs(12), &inputs(5), cur(&on)).unwrap();
        assert_eq!(c.layout, "gallery-6");
        on = Some(c);
        let c = a.tick(secs(13), &inputs(2), cur(&on)).unwrap();
        assert_eq!(c.layout, "gallery-2", "leaving shrinks it at once");
        assert_eq!(c.slots.len(), 2);
    }

    #[test]
    fn too_many_feeds_rotate_through_pages() {
        let mut a = armed(LayoutRules {
            speaker_enlarge: false,
            ..LayoutRules::default()
        });
        let i = inputs(12);
        let first = a.tick(secs(0), &i, None).unwrap();
        assert_eq!(first.layout, "gallery-9");
        assert_eq!(
            (first.slots["cam1"].as_str(), first.slots["cam9"].as_str()),
            ("p1", "p9")
        );
        let on = Some(first);
        assert_eq!(a.tick(secs(4), &i, cur(&on)), None, "same page");
        let second = a.tick(secs(8), &i, cur(&on)).unwrap();
        assert_eq!(second.layout, "gallery-3", "the three left over");
        assert_eq!(
            (second.slots["cam1"].as_str(), second.slots.len()),
            ("p10", 3)
        );
        let on = Some(second);
        let back = a.tick(secs(16), &i, cur(&on)).unwrap();
        assert_eq!(back.layout, "gallery-9", "and round again");
    }

    #[test]
    fn the_speaker_takes_the_large_tile_only_after_the_dwell() {
        let mut a = armed(rules());
        let mut i = inputs(3);
        i.speaking = ["p1".to_string()].into();
        let c = a.tick(secs(10), &i, None).unwrap();
        assert_eq!(c.layout, "speaker-strip-3");
        assert_eq!(c.slots["cam1"], "p1");
        let mut on = Some(c);
        // p2 interjects for one second, then p1 goes on: nothing moves
        i.speaking = ["p2".to_string()].into();
        assert_eq!(a.tick(secs(14), &i, cur(&on)), None);
        i.speaking = ["p1".to_string()].into();
        assert_eq!(a.tick(secs(15), &i, cur(&on)), None);
        // p2 speaks and p1 falls silent: after the dwell p2 leads
        i.speaking = ["p2".to_string()].into();
        assert_eq!(a.tick(secs(20), &i, cur(&on)), None, "the clock starts");
        assert_eq!(
            a.tick(secs(22), &i, cur(&on)),
            None,
            "two seconds is not enough"
        );
        let c = a.tick(secs(23), &i, cur(&on)).unwrap();
        assert_eq!(c.slots["cam1"], "p2");
        assert_eq!(
            (c.slots["cam2"].as_str(), c.slots["cam3"].as_str()),
            ("p1", "p3"),
            "the others keep their order"
        );
        on = Some(c);
        assert_eq!(a.tick(secs(30), &i, cur(&on)), None, "stable");
    }

    #[test]
    fn a_leader_who_leaves_hands_the_tile_on() {
        let mut a = armed(rules());
        let mut i = inputs(3);
        i.speaking = ["p1".to_string()].into();
        let on = a.tick(secs(10), &i, None);
        let mut i2 = inputs(2);
        i2.feeds = vec!["p2".into(), "p3".into()];
        i2.speaking = ["p2".to_string()].into();
        let c = a.tick(secs(11), &i2, cur(&on)).unwrap();
        assert_eq!(
            (c.layout.as_str(), c.slots["cam1"].as_str()),
            ("speaker-strip-2", "p2")
        );
    }

    #[test]
    fn already_showing_means_no_change_and_a_manual_change_holds_it_off() {
        let mut a = armed(LayoutRules {
            gallery_when_idle: false,
            ..LayoutRules::default()
        });
        let i = LayoutInputs {
            content_playing: true,
            content: Some("deck".into()),
            feeds: feeds(1),
            ..Default::default()
        };
        let c = a.tick(secs(10), &i, None);
        assert!(c.is_some());
        assert_eq!(a.tick(secs(20), &i, cur(&c)), None);
        a.manual(secs(30));
        let off = LayoutInputs {
            content_playing: false,
            ..i.clone()
        };
        assert!(a.overridden(secs(40)));
        assert_eq!(a.tick(secs(40), &off, cur(&c)), None);
        assert!(a.tick(secs(46), &off, cur(&c)).is_some());
        let mut b = armed(LayoutRules::default());
        b.manual(secs(20));
        b.resume();
        assert!(!b.overridden(secs(21)));
    }
}
