//! A decoded video (any `IsoReader`) plays as a looping motion background.
use studio_slides::motion::MotionSource;
use studio_slides_out::video_motion::VideoMotion;
use studio_video::frame::Frame as VFrame;
use studio_video::rerender::MemoryIso;

#[test]
fn a_video_reader_loops_as_a_motion_source_and_reuses_the_last_picture() {
    // a 1-second clip of four pictures, 250 ms apart
    let frames: Vec<VFrame> = (0..4u64)
        .map(|i| VFrame::solid(8, 8, [(i * 60) as u8, 0, 0, 255], i * 250_000))
        .collect();
    let m = VideoMotion::new(MemoryIso::new(frames), 1000);
    assert_eq!(m.duration_ms(), 1000);
    let red = |ms| m.frame_at(ms).unwrap().rgba[0];
    assert_eq!(red(0), 0);
    assert_eq!(red(300), 60);
    assert_eq!(red(900), 180);
    assert_eq!(red(1_300), 60, "loops");
    let a = m.frame_at(1_300).unwrap();
    let b = m.frame_at(1_300).unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&a, &b),
        "the same instant is not decoded twice"
    );
    // works as a shared trait object
    let shared: std::sync::Arc<dyn MotionSource> = std::sync::Arc::new(m);
    assert!(shared.frame_at(10).is_some());
}
