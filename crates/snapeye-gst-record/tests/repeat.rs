//! A portal screen source sends one frame and then nothing while the desktop is still. The helper
//! must still hand the encoder a steady stream: one frame at once, then the last one again every
//! tick. The fake source here is a live test source that gives its first frame at once and the next
//! one a hundred seconds later.
#![cfg(unix)]

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn have_gstreamer() -> bool {
    ["videotestsrc", "appsink", "appsrc", "videorate", "filesink"]
        .iter()
        .all(|e| {
            Command::new("gst-inspect-1.0")
                .arg(e)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        })
}

#[test]
fn one_frame_then_silence_still_gives_a_steady_stream() {
    if !have_gstreamer() {
        eprintln!("skipped: GStreamer with the app plugin is not installed");
        return;
    }
    let out = std::env::temp_dir().join(format!("snapeye-repeat-{}.raw", std::process::id()));
    let description = format!(
        "videotestsrc name=pw is-live=true ! video/x-raw,width=320,height=240,framerate=1/100 ! videoconvert ! video/x-raw,format=I420 ! appsink name=cap sync=false async=false max-buffers=2 drop=true \
         appsrc name=feed is-live=true format=time do-timestamp=true block=false ! videoconvert ! videorate ! video/x-raw,width=320,height=240,framerate=30/1,format=I420 ! filesink location={}",
        out.display()
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_snapeye-gst-record"))
        .args(description.split_whitespace())
        .stdin(Stdio::null())
        .spawn()
        .expect("the helper starts");
    std::thread::sleep(Duration::from_secs(4));
    // SAFETY: signalling our own child process.
    unsafe {
        libc::kill(child.id() as i32, libc::SIGINT);
    }
    let stopped = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if stopped.elapsed() > Duration::from_secs(6) {
            let _ = child.kill();
            panic!("the helper did not finish after the stop");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let frames = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0) / (320 * 240 * 3 / 2);
    let _ = std::fs::remove_file(&out);
    assert!(status.success(), "the helper reported a failure: {status}");
    assert!(
        (100..=140).contains(&frames),
        "{frames} frames in a 4 s recording of a source that sent one (wanted about 120)"
    );
}
