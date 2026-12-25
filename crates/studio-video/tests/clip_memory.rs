//! A clip's decoded pictures are held in memory ahead of the position; the number kept follows the picture's size so a 4K clip
//! never holds hundreds of megabytes (the phone stops its cameras when the system warns about memory).

use studio_video::clip::{video_ahead_for, video_head_for};

fn bytes(w: u32, h: u32, n: usize) -> usize {
    w as usize * h as usize * 4 * n
}

#[test]
fn a_clips_pictures_held_ahead_stay_within_a_memory_budget_at_every_size() {
    // Up to 1080p the usual twelve and eight; above it fewer, but never fewer than playing needs.
    assert_eq!(video_ahead_for(1920, 1080), 12);
    assert_eq!(video_head_for(1920, 1080), 8);
    assert_eq!(
        video_ahead_for(1080, 1920),
        12,
        "a portrait clip is the same size in memory"
    );
    assert_eq!(video_ahead_for(320, 180), 12);
    for (w, h) in [(3840u32, 2160u32), (2160, 3840), (4096, 2304)] {
        let (a, hd) = (video_ahead_for(w, h), video_head_for(w, h));
        assert!(
            a >= 4 && hd >= 3,
            "{w}x{h}: {a} ahead, {hd} head is too few to play"
        );
        assert!(
            bytes(w, h, a) + bytes(w, h, hd) <= 330 << 20,
            "{w}x{h}: {} MB held",
            (bytes(w, h, a) + bytes(w, h, hd)) >> 20
        );
    }
    // The old fixed 12 + 8 at 4K was 660 MB.
    assert!(bytes(3840, 2160, 12 + 8) > 600 << 20);
    assert!(video_ahead_for(3840, 2160) < 12);
    // A size of nothing (a decoder that did not say) does not divide by zero.
    assert_eq!(video_ahead_for(0, 0), 12);
}
