//! Live H.264 decoding: the size from a stream's parameter set (hand-built, so it runs
//! everywhere), then real streams through GStreamer (encoded by the codec the delay buffer uses).

use studio_core::time::Fps;
use studio_video::delay::SegmentCodec;
use studio_video::gstmedia::{GstSinks, H264SegmentCodec};
use studio_video::h264live::{sps_size, H264Decoder};
use studio_video::sources::TestPattern;

struct W(Vec<u8>, usize);
impl W {
    fn bit(&mut self, b: u32) {
        if self.1.is_multiple_of(8) {
            self.0.push(0);
        }
        if b == 1 {
            let i = self.0.len() - 1;
            self.0[i] |= 1 << (7 - self.1 % 8);
        }
        self.1 += 1;
    }
    fn bits(&mut self, v: u32, n: u32) {
        for k in (0..n).rev() {
            self.bit((v >> k) & 1);
        }
    }
    fn ue(&mut self, v: u32) {
        let x = v + 1;
        let len = 32 - x.leading_zeros();
        self.bits(0, len - 1);
        self.bits(x, len);
    }
}

/// A baseline-profile SPS for `w_mbs` x `h_mbs` macroblocks with optional bottom cropping.
fn sps(w_mbs: u32, h_mbs: u32, crop_bottom: u32) -> Vec<u8> {
    let mut b = W(Vec::new(), 0);
    b.bits(66, 8); // baseline
    b.bits(0, 8);
    b.bits(30, 8);
    b.ue(0); // sps id
    b.ue(0); // log2_max_frame_num - 4
    b.ue(2); // poc type 2
    b.ue(1); // refs
    b.bit(0);
    b.ue(w_mbs - 1);
    b.ue(h_mbs - 1);
    b.bit(1); // frame_mbs_only
    b.bit(1); // direct 8x8
    if crop_bottom > 0 {
        b.bit(1);
        b.ue(0);
        b.ue(0);
        b.ue(0);
        b.ue(crop_bottom);
    } else {
        b.bit(0);
    }
    b.bit(0); // no vui
    b.bit(1); // stop bit
    let mut out = vec![0, 0, 0, 1, 0x67];
    out.extend(b.0);
    out
}

#[test]
fn the_size_comes_from_the_parameter_set_including_cropping() {
    assert_eq!(sps_size(&sps(20, 12, 0)), Some((320, 192)));
    // 1080p is coded as 1088 lines and cropped by 4 units of 2 lines.
    assert_eq!(sps_size(&sps(120, 68, 4)), Some((1920, 1080)));
    assert_eq!(sps_size(&sps(80, 45, 0)), Some((1280, 720)));
    // Found after other NAL units, and not found where there is none.
    let mut stream = vec![0, 0, 0, 1, 0x09, 0xf0];
    stream.extend(sps(40, 23, 4));
    stream.extend([0, 0, 0, 1, 0x68, 0xce]);
    assert_eq!(sps_size(&stream), Some((640, 360)));
    assert_eq!(sps_size(&[0, 0, 0, 1, 0x65, 1, 2, 3]), None);
    assert_eq!(sps_size(&[]), None);
}

/// An Annex-B stream of `n` pictures at w x h from the real encoder.
fn stream(w: u32, h: u32, n: u64) -> Option<Vec<u8>> {
    let s = GstSinks::new(false)?;
    let mut codec = H264SegmentCodec::new(s.encoder().clone(), 25);
    let tp = TestPattern::new(w, h, Fps::F25);
    let frames: Vec<_> = (0..n).map(|i| tp.frame_number(i)).collect();
    let data = codec.encode(&frames).unwrap();
    let skip = 12 + 8 * n as usize;
    Some(data[skip..].to_vec())
}

fn newest_after(dec: &mut H264Decoder, ms: u64) -> Option<studio_video::Frame> {
    let mut got = None;
    for _ in 0..ms / 20 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        if let Some(f) = dec.latest() {
            got = Some(f);
        }
    }
    got
}

#[test]
fn a_stream_in_small_pieces_comes_out_as_pictures_and_a_new_size_restarts() {
    if !H264Decoder::available() {
        assert!(
            std::env::var("STUDIO_REQUIRE_GST").is_err(),
            "GStreamer is required here"
        );
        return;
    }
    let Some(a) = stream(320, 180, 40) else {
        return;
    };
    let mut dec = H264Decoder::new();
    // Packet-sized pieces, the way WebRTC delivers them.
    for (i, chunk) in a.chunks(1100).enumerate() {
        dec.push(chunk, 1_000 + i as u64).unwrap();
    }
    let f = newest_after(&mut dec, 3000).expect("a decoded picture");
    assert_eq!((f.width, f.height), (320, 180));
    assert!(f.pts >= 1_000, "stamped with the newest push time");
    // The test pattern's frame counter survives: the last pictures are late in the run.
    assert!(
        TestPattern::read_counter(&f) >= 20,
        "a late picture: {}",
        TestPattern::read_counter(&f)
    );

    // The sender changes resolution (a phone rotating): the decoder follows.
    let Some(b) = stream(160, 90, 30) else { return };
    for chunk in b.chunks(1100) {
        dec.push(chunk, 50_000).unwrap();
    }
    let f2 = newest_after(&mut dec, 3000).expect("a picture at the new size");
    assert_eq!((f2.width, f2.height), (160, 90));
}

#[test]
fn without_a_decoder_push_says_so_and_nothing_hangs() {
    if H264Decoder::available() {
        return;
    }
    let mut dec = H264Decoder::new();
    assert!(dec.push(&sps(20, 12, 0), 0).is_err());
    assert!(dec.latest().is_none());
}

// ---- the checked-in streams: the same tests on every OS ----

use studio_video::h264live::split_access_units;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name),
    )
    .unwrap()
}

/// Skips (saying why, loudly) where the machine has no H.264 decoder, such as a Windows Server
/// image without the codec pack; the job still proves the code compiles.
fn decoder_or_skip() -> bool {
    if H264Decoder::available() {
        return true;
    }
    assert!(
        std::env::var("STUDIO_REQUIRE_GST").is_err(),
        "an H.264 decoder is required here"
    );
    eprintln!("SKIPPED: no H.264 decoder on this machine (the Media Foundation decoder or GStreamer is missing)");
    false
}

#[test]
fn a_stream_splits_into_whole_access_units_without_losing_a_byte() {
    let all = fixture("bars_320x180.h264");
    let mut buf = all.clone();
    let aus = split_access_units(&mut buf);
    assert_eq!(
        aus.len(),
        19,
        "20 pictures: the last waits for the next start"
    );
    for au in &aus {
        assert!(au.starts_with(&[0, 0, 0, 1]) || au.starts_with(&[0, 0, 1]));
    }
    let mut again: Vec<u8> = aus.concat();
    again.extend(&buf);
    assert_eq!(again, all, "nothing lost, nothing added");
    // The same bytes arriving in odd pieces split the same way.
    let mut acc = Vec::new();
    let mut got = Vec::new();
    for chunk in all.chunks(333) {
        acc.extend_from_slice(chunk);
        got.extend(split_access_units(&mut acc));
    }
    assert_eq!(got, aus);
}

fn feed(dec: &mut H264Decoder, stream: &[u8], pts: u64) {
    for chunk in stream.chunks(1100) {
        dec.push(chunk, pts).unwrap();
    }
}

#[test]
fn the_checked_in_streams_decode_to_the_right_size_and_colours_and_a_size_change_restarts() {
    if !decoder_or_skip() {
        return;
    }
    let mut dec = H264Decoder::new();
    feed(&mut dec, &fixture("bars_320x180.h264"), 5_000);
    let f = newest_after(&mut dec, 4000).expect("a picture from the bars stream");
    assert_eq!((f.width, f.height), (320, 180));
    // SMPTE bars, upper part: grey on the left, red in the sixth bar.
    let grey = f.pixel(20, 20);
    assert!(
        grey[0] > 140 && grey[1] > 140 && grey[2] > 140,
        "grey bar: {grey:?}"
    );
    let red = f.pixel(320 * 11 / 14, 20);
    assert!(
        red[0] > 140 && red[1] < 70 && red[2] < 70,
        "red bar: {red:?}"
    );

    feed(&mut dec, &fixture("red_160x90.h264"), 9_000);
    let g = newest_after(&mut dec, 4000).expect("a picture at the new size");
    assert_eq!((g.width, g.height), (160, 90));
    let px = g.pixel(80, 45);
    assert!(px[0] > 180 && px[1] < 70 && px[2] < 70, "solid red: {px:?}");
}
