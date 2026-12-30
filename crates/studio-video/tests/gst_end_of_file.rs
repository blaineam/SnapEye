//! A file must hold every picture that was written to it, however starved the machine is when
//! it ends. GStreamer's VideoToolbox encoder can lose the pictures still in its output queue at
//! the end of the stream (its drain pauses the output thread before that thread has taken the
//! last one off); the writer sends spare copies of the last picture for the loss to fall on and
//! cuts them off again. This test ends many files at once while busy threads starve the machine,
//! the condition that lost a picture about one file in a hundred before.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use studio_core::time::Fps;
use studio_video::frame::Frame;
use studio_video::gstmedia::{mp4_sample_count, GstSinks};
use studio_video::record::SinkFactory;

const PICTURES: u64 = 4;
const FILES_AT_ONCE: usize = 8;
const ROUNDS: usize = 40;

#[test]
fn files_ended_on_a_starved_machine_keep_every_picture() {
    let Some(mut sinks) = GstSinks::new(false) else {
        assert!(
            std::env::var("STUDIO_REQUIRE_GST").is_err(),
            "GStreamer is required here"
        );
        return;
    };
    let busy = Arc::new(AtomicBool::new(true));
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let burners: Vec<_> = (0..cores * 3)
        .map(|_| {
            let busy = busy.clone();
            std::thread::spawn(move || {
                let mut x = 1u64;
                while busy.load(Ordering::Relaxed) {
                    x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
                    std::hint::black_box(x);
                }
            })
        })
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let (w, h) = (1280u32, 720u32);
    let mut bad = Vec::new();
    for round in 0..ROUNDS {
        let mut files = Vec::new();
        for k in 0..FILES_AT_ONCE {
            let path = dir.path().join(format!("r{round}k{k}.mp4"));
            let mut sink = sinks.create(&path, w, h, Fps::F30).unwrap();
            for n in 0..PICTURES {
                let shade = (n * 40) as u8;
                let f = Frame::new(
                    w,
                    h,
                    vec![shade; w as usize * h as usize * 4],
                    Fps::F30.time_of(n),
                );
                sink.write(&f).unwrap();
            }
            files.push((path, sink));
        }
        // End them together: this is the moment the encoders drain at once.
        let enders: Vec<_> = files
            .into_iter()
            .map(|(path, sink)| std::thread::spawn(move || (path, sink.finish())))
            .collect();
        for e in enders {
            let (path, done) = e.join().unwrap();
            match done {
                Ok(n) if n == PICTURES && mp4_sample_count(&path) == Some(PICTURES) => {}
                other => bad.push(format!(
                    "{}: {:?}, {:?} pictures held",
                    path.display(),
                    other,
                    mp4_sample_count(&path)
                )),
            }
            let _ = std::fs::remove_file(&path);
        }
    }
    busy.store(false, Ordering::Relaxed);
    for b in burners {
        let _ = b.join();
    }
    assert!(
        bad.is_empty(),
        "{} files lost pictures: {bad:#?}",
        bad.len()
    );
}
