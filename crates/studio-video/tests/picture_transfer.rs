//! Pictures to and from the GPU through buffers that are kept between them, and several pictures of one turn asked for before any
//! is waited for: every one comes back as it was sent, whatever was drawn over it since.

use studio_video::compositor::Compositor;
use studio_video::{gpu_for_tests, Frame};

fn picture(w: u32, h: u32, seed: u32) -> Frame {
    let px = (0..w * h)
        .flat_map(|i| {
            let v = i.wrapping_mul(2_654_435_761).wrapping_add(seed * 97);
            [v as u8, (v >> 8) as u8, (v >> 16) as u8, 255]
        })
        .collect();
    Frame::new(w, h, px, u64::from(seed))
}

#[test]
fn big_pictures_come_back_as_they_were_sent_through_reused_buffers() {
    let Some(gpu) = gpu_for_tests() else { return };
    let c = Compositor::new(gpu, 64, 36);
    // 1000 wide needs padded rows, 1024 does not; both are over the size that goes through a kept buffer.
    for (w, h) in [(1000, 600), (1024, 600)] {
        let img = c.upload(&picture(w, h, 0));
        for seed in 1..12 {
            let f = picture(w, h, seed);
            c.write(&img, &f);
            assert!(c.read(&img, f.pts) == f, "{w}x{h} picture {seed}");
        }
    }
}

#[test]
fn pictures_asked_for_together_are_each_the_one_that_was_there() {
    let Some(gpu) = gpu_for_tests() else { return };
    let c = Compositor::new(gpu, 64, 36);
    let img = c.upload(&picture(1000, 600, 1));
    let small = c.upload(&picture(64, 36, 9));
    for _ in 0..3 {
        let first = c.begin_read(&img, 1);
        c.write(&img, &picture(1000, 600, 2)); // over the first, before anyone waited
        let second = c.begin_read(&img, 2);
        let third = c.begin_read(&small, 9);
        c.wait();
        assert!(
            c.end_read(first) == {
                let mut f = picture(1000, 600, 1);
                f.pts = 1;
                f
            }
        );
        assert!(c.end_read(second) == picture(1000, 600, 2));
        assert!(c.end_read(third) == picture(64, 36, 9));
        c.write(&img, &picture(1000, 600, 1));
    }
}
