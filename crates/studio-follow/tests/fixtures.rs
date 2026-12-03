//! Original, invented song structures for tests (no real songs: nothing is bundled).
#![allow(dead_code)]
use studio_follow::{Section, SectionKind::*};

pub fn song_a(group: u32, base: &str) -> Vec<Section> {
    let id = |s: &str| format!("{base}-{s}");
    vec![
        Section::new(
            &id("v1"),
            Verse,
            group,
            &[
                "Morning light on the quiet hill",
                "Gentle wind and the waters still",
                "Every shadow bows to the dawn",
                "Rising up as the night is gone",
            ],
        ),
        Section::new(
            &id("c"),
            Chorus,
            group,
            &[
                "Lift your voice for the lantern bright",
                "Carry the flame through the longest night",
                "We will sing till the mountains hear",
                "Hope is here and the sky is clear",
            ],
        ),
        Section::new(
            &id("v2"),
            Verse,
            group,
            &[
                "Open doors in the silver rain",
                "Every heart has a homeward lane",
                "Footsteps echo on stones of gold",
                "Stories older than we are told",
            ],
        ),
        Section::new(
            &id("c2"),
            Chorus,
            group,
            &[
                "Lift your voice for the lantern bright",
                "Carry the flame through the longest night",
                "We will sing till the mountains hear",
                "Hope is here and the sky is clear",
            ],
        ),
        Section::new(
            &id("b"),
            Bridge,
            group,
            &[
                "Rivers rise and the valleys call",
                "Bring the weary and bring them all",
                "Hold the door and the table wide",
                "Nobody waits on the other side",
            ],
        ),
        Section::new(
            &id("c3"),
            Chorus,
            group,
            &[
                "Lift your voice for the lantern bright",
                "Carry the flame through the longest night",
                "We will sing till the mountains hear",
                "Hope is here and the sky is clear",
            ],
        ),
    ]
}

pub fn song_b(group: u32, base: &str) -> Vec<Section> {
    let id = |s: &str| format!("{base}-{s}");
    vec![
        Section::new(
            &id("v1"),
            Verse,
            group,
            &[
                "Harbour lights across the bay",
                "Fishing boats are sailing away",
                "Salt and rope and the morning tide",
                "Nothing here that we need to hide",
            ],
        ),
        Section::new(
            &id("c"),
            Chorus,
            group,
            &[
                "Anchor down in the deep blue sea",
                "Steady hands and a heart set free",
                "Every wave is a song we know",
                "Carry us home where the lanterns glow",
            ],
        ),
        Section::new(
            &id("v2"),
            Verse,
            group,
            &[
                "Weathered maps and a faded chart",
                "Every road leads back to the heart",
                "Gulls are calling the evening in",
                "Where the quiet and the ocean begin",
            ],
        ),
    ]
}
