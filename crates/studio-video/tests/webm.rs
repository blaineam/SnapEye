//! The WebM (VP9 and Opus) fallback for a machine with no H.264 encoder: the choice (pure), then
//! a real file with sound written, decoded back, and named and described as WebM.

use studio_core::audio_track::AudioBlock;
use studio_core::time::Fps;
use studio_video::gstmedia::{
    decode_audio, encoder_candidates, mux_webm_pipeline, write_pipeline, GstIso, GstSinks,
};
use studio_video::record::{AudioFormat, SinkFactory};
use studio_video::rerender::IsoReader;
use studio_video::sources::TestPattern;

#[test]
fn webm_is_chosen_only_when_there_is_no_h264_encoder() {
    // A minimal install: base and good plugins only.
    let minimal = |e: &str| matches!(e, "vp9enc" | "webmmux" | "opusenc");
    let c = encoder_candidates(&minimal, false, false);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].element, "vp9enc");
    assert!(c[0].is_webm());
    // Without the WebM muxer it is not offered.
    let no_mux = |e: &str| e == "vp9enc";
    assert!(encoder_candidates(&no_mux, false, false).is_empty());
    // With an H.264 encoder that comes first; VP9 is the last resort.
    let with_x264 = |e: &str| matches!(e, "x264enc" | "vp9enc" | "webmmux");
    let c = encoder_candidates(&with_x264, false, false);
    assert_eq!(c[0].element, "x264enc");
    assert_eq!(c.last().unwrap().element, "vp9enc");
    // The pipelines.
    let webm = &encoder_candidates(&minimal, false, false)[0];
    let line = write_pipeline(std::path::Path::new("/t/a.webm"), 320, 180, 25, webm).join(" ");
    assert!(line.contains("vp9enc") && line.contains("webmmux") && !line.contains("mp4mux"));
    let mux = mux_webm_pipeline(
        std::path::Path::new("/t/v.webm"),
        std::path::Path::new("/t/a.raw"),
        48_000,
        2,
        std::path::Path::new("/t/o.webm"),
    )
    .join(" ");
    assert!(mux.contains("matroskademux") && mux.contains("opusenc") && mux.contains("webmmux"));
}

#[test]
fn a_webm_file_with_sound_is_written_named_described_and_read_back() {
    let Some(mut sinks) = GstSinks::webm() else {
        assert!(
            std::env::var("STUDIO_REQUIRE_GST").is_err(),
            "GStreamer with vp9enc and webmmux is required here"
        );
        return;
    };
    assert_eq!(sinks.extension(), "webm");
    assert!(sinks.note().unwrap().contains("WebM"));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.webm");
    let tp = TestPattern::new(160, 90, Fps::F25);
    let mut sink = sinks
        .create_av(
            &path,
            160,
            90,
            Fps::F25,
            Some(AudioFormat {
                rate: 48_000,
                channels: 2,
            }),
        )
        .unwrap();
    for n in 0..50 {
        sink.write(&tp.frame_number(n)).unwrap();
    }
    for i in 0..200u64 {
        let samples: Vec<f32> = (0..480)
            .flat_map(|k| {
                let t = (i * 480 + k) as f32 / 48_000.0;
                let v = 0.4 * (2.0 * std::f32::consts::PI * 440.0 * t).sin();
                [v, v]
            })
            .collect();
        sink.write_audio(&AudioBlock {
            at_us: i * 10_000,
            rate: 48_000,
            channels: 2,
            samples,
        })
        .unwrap();
    }
    assert_eq!(sink.finish().unwrap(), 50);
    // Pictures back, in order.
    let mut iso = GstIso::open(&path, 160, 90, Fps::F25).unwrap();
    let f = iso.frame_at(1_000_000).expect("a picture at 1 s");
    let n = TestPattern::read_counter(&f);
    assert!((24..=26).contains(&n), "picture {n} at 1 s");
    // Sound back: about two seconds of the tone.
    let audio = decode_audio(&path, 48_000, 2).expect("the sound");
    let secs = audio.len() as f64 / 2.0 / 48_000.0;
    assert!((secs - 2.0).abs() < 0.1, "{secs} s of sound");
    let peak = audio.iter().fold(0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.2, "the tone is there: peak {peak}");
}
