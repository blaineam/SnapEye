//! Auto layout: the same armed/override rules as the auto-director, for layouts. Picture-in-picture
//! while a video or deck plays and back when it ends; a gallery sized to the feeds when nothing is
//! playing. A manual layout change holds it off for a while.

use studio_core::scene::Id;
use studio_core::time::{secs, Micros};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutRules {
    /// Layout while content (a video, a deck) is playing.
    pub playing_layout: Id,
    /// Layout when nothing is playing and there are fewer than two feeds.
    pub idle_layout: Id,
    /// With two or more feeds and nothing playing, use `gallery-N` instead of `idle_layout`.
    pub gallery_when_idle: bool,
    /// A layout stays at least this long before the next automatic change.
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
            min_hold_us: secs(3),
            override_hold_us: secs(15),
        }
    }
}

/// What the host knows about the show right now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutInputs {
    pub content_playing: bool,
    /// Camera and guest feeds available.
    pub feeds: usize,
}

#[derive(Clone, Debug)]
pub struct AutoLayout {
    rules: Option<LayoutRules>,
    armed: bool,
    override_until: Option<Micros>,
    last_change: Option<Micros>,
}

impl Default for AutoLayout {
    fn default() -> Self {
        AutoLayout {
            rules: None,
            armed: false,
            override_until: None,
            last_change: None,
        }
    }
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

    /// The layout wanted now.
    pub fn wanted(&self, inputs: &LayoutInputs) -> Option<Id> {
        let r = self.rules.as_ref()?;
        Some(if inputs.content_playing {
            r.playing_layout.clone()
        } else if r.gallery_when_idle && inputs.feeds >= 2 {
            format!("gallery-{}", inputs.feeds.min(16))
        } else {
            r.idle_layout.clone()
        })
    }

    /// The layout to switch to now, if any (`current` is what is showing).
    pub fn tick(&mut self, now: Micros, inputs: &LayoutInputs, current: Option<&Id>) -> Option<Id> {
        if !self.armed || self.overridden(now) {
            return None;
        }
        let want = self.wanted(inputs)?;
        if current == Some(&want) {
            return None;
        }
        let hold = self.rules.as_ref()?.min_hold_us;
        if self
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

    fn armed() -> AutoLayout {
        let mut a = AutoLayout::default();
        a.set_rules(Some(LayoutRules::default()));
        a.set_armed(true);
        a
    }
    fn id(s: &str) -> Option<Id> {
        Some(s.to_string())
    }

    #[test]
    fn unarmed_or_ruleless_does_nothing() {
        let mut a = AutoLayout::default();
        a.set_armed(true);
        assert_eq!(
            a.tick(
                0,
                &LayoutInputs {
                    content_playing: true,
                    feeds: 1
                },
                None
            ),
            None,
            "no rules"
        );
        let mut a = armed();
        a.set_armed(false);
        assert_eq!(
            a.tick(
                0,
                &LayoutInputs {
                    content_playing: true,
                    feeds: 1
                },
                None
            ),
            None
        );
    }

    #[test]
    fn pip_while_content_plays_and_back_when_it_ends() {
        let mut a = armed();
        let cur = id("full-cam1");
        assert_eq!(
            a.tick(
                secs(10),
                &LayoutInputs {
                    content_playing: true,
                    feeds: 1
                },
                cur.as_ref()
            ),
            id("pip-br")
        );
        let cur = id("pip-br");
        assert_eq!(
            a.tick(
                secs(11),
                &LayoutInputs {
                    content_playing: false,
                    feeds: 1
                },
                cur.as_ref()
            ),
            None,
            "held for the minimum"
        );
        assert_eq!(
            a.tick(
                secs(14),
                &LayoutInputs {
                    content_playing: false,
                    feeds: 1
                },
                cur.as_ref()
            ),
            id("full-cam1")
        );
    }

    #[test]
    fn a_gallery_sized_to_the_feeds_when_idle() {
        let mut a = armed();
        let w = a.wanted(&LayoutInputs {
            content_playing: false,
            feeds: 4,
        });
        assert_eq!(w, id("gallery-4"));
        assert_eq!(
            a.wanted(&LayoutInputs {
                content_playing: false,
                feeds: 40
            }),
            id("gallery-16")
        );
        a.set_rules(Some(LayoutRules {
            gallery_when_idle: false,
            ..LayoutRules::default()
        }));
        assert_eq!(
            a.wanted(&LayoutInputs {
                content_playing: false,
                feeds: 4
            }),
            id("full-cam1")
        );
    }

    #[test]
    fn already_showing_means_no_change() {
        let mut a = armed();
        let cur = id("pip-br");
        assert_eq!(
            a.tick(
                secs(10),
                &LayoutInputs {
                    content_playing: true,
                    feeds: 2
                },
                cur.as_ref()
            ),
            None
        );
    }

    #[test]
    fn a_manual_change_holds_it_off_then_it_resumes() {
        let mut a = armed();
        a.manual(secs(20));
        let inp = LayoutInputs {
            content_playing: true,
            feeds: 1,
        };
        let cur = id("side-by-side");
        assert!(a.overridden(secs(30)));
        assert_eq!(a.tick(secs(30), &inp, cur.as_ref()), None);
        assert_eq!(a.tick(secs(36), &inp, cur.as_ref()), id("pip-br"));
        let mut b = armed();
        b.manual(secs(20));
        b.resume();
        assert!(!b.overridden(secs(21)));
        assert_eq!(
            b.tick(secs(24), &inp, cur.as_ref()),
            id("pip-br"),
            "resume ends the hold but the minimum still applies"
        );
    }
}
