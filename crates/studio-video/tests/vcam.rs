//! The program reaching the virtual camera's ring through the output set.
#![cfg(feature = "vcam")]

use std::time::Instant;

use studio_vcam::{Consumer, ReadOutcome, Ring, Session, VcamConfig, VcamFormat};
use studio_video::outputs::{OutputRole, OutputSet, VcamOutput};
use studio_video::Frame;

#[test]
fn presented_pictures_arrive_in_the_ring_letterboxed_and_as_bgra() {
    let fmt = VcamFormat {
        width: 320,
        height: 180,
        fps: 30,
    };
    let ring = Ring::in_memory(3, VcamFormat::MAX, fmt);
    let mut reader = Consumer::new(ring.clone());
    let session = Session::start(
        ring,
        VcamConfig {
            format: fmt,
            ..VcamConfig::default()
        },
        Instant::now(),
    )
    .unwrap();
    let mut set = OutputSet::default();
    set.add(OutputRole::Program, Box::new(VcamOutput::new(session)));
    // A 4:3 red picture into a 16:9 camera: black bars left and right, BGRA order.
    let f = Frame::solid(160, 120, [255, 0, 0, 255], 0);
    set.present(OutputRole::Program, &f);
    let mut buf = Vec::new();
    let out = reader.read_latest(&mut buf);
    let ReadOutcome::Frame { format, .. } = out else {
        panic!("no frame: {out:?}")
    };
    assert_eq!((format.width, format.height), (320, 180));
    assert_eq!(buf.len(), 320 * 180 * 4);
    let px = |x: usize, y: usize| &buf[(y * 320 + x) * 4..(y * 320 + x) * 4 + 4];
    assert_eq!(
        px(160, 90),
        &[0, 0, 255, 255],
        "red, as BGRA, in the middle"
    );
    assert_eq!(px(2, 90)[..3], [0, 0, 0], "a black bar at the side");
}
