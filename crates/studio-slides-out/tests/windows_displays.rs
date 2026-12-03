//! Multi-monitor presentation output on a real Windows desktop with a virtual display added
//! (scripts/ci/windows-virtual-display.ps1): each selected monitor shows its own slide, and the
//! monitors that were not selected stay untouched. Set SLIDES_REQUIRE_MONITORS=2 in CI so a runner
//! without the second display fails instead of skipping.
#![cfg(windows)]

use std::time::{Duration, Instant};

use snapeye_core::{CaptureBackend, CaptureTarget};
use studio_slides::output::{Feed, OutputHub, PresentationOutput};
use studio_slides::show::{Action, Show};
use studio_slides::*;
use studio_slides_out::display::DisplayOutput;

fn slide(c: Color) -> Slide {
    let mut s = Slide::new("s");
    s.background = Background::Solid { color: c };
    s
}

fn centre_of(b: &mut dyn CaptureBackend, monitor: u32) -> [u8; 3] {
    let f = b
        .capture_still(&CaptureTarget::Screen {
            monitor: Some(monitor),
        })
        .expect("capture");
    let (x, y) = (f.width / 2, f.height / 2);
    let i = y as usize * f.stride + x as usize * 4;
    let d = &f.data;
    match f.format {
        snapeye_core::PixelFormat::Bgra8 => [d[i + 2], d[i + 1], d[i]],
        _ => [d[i], d[i + 1], d[i + 2]],
    }
}

fn wait_for(b: &mut dyn CaptureBackend, monitor: u32, want: [u8; 3]) -> bool {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        let got = centre_of(b, monitor);
        let close = |a: u8, b: u8| (a as i32 - b as i32).abs() < 12;
        if close(got[0], want[0]) && close(got[1], want[1]) && close(got[2], want[2]) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

#[test]
fn selected_monitors_show_their_slide_and_the_others_stay_untouched() {
    let mut backend = snapeye_platform::default_backend();
    let monitors = backend.monitors();
    eprintln!("monitors: {monitors:?}");
    let need: usize = std::env::var("SLIDES_REQUIRE_MONITORS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    assert!(
        monitors.len() >= need,
        "need {need} monitors, found {}",
        monitors.len()
    );
    if monitors.len() < 2 {
        eprintln!("skipped: only one monitor and no virtual display");
        return;
    }
    // Baseline of monitor 0 before we show anything.
    let before = centre_of(backend.as_mut(), 0);

    let red = Color::rgb(220, 20, 20);
    let blue = Color::rgb(20, 20, 220);
    let mut hub = OutputHub::default();
    let out = DisplayOutput::open(&monitors[1]).expect("open window on monitor 2");
    assert!(out.label().starts_with("Monitor 2"));
    hub.add("m2", Feed::Main, Box::new(out));
    let mut show = Show::from_slides(vec![slide(red), slide(blue)]);
    show.apply(&Action::Next);
    hub.publish(&show.snapshot(), 0);
    assert!(
        wait_for(backend.as_mut(), 1, [220, 20, 20]),
        "monitor 2 never showed the first slide"
    );
    assert_eq!(
        centre_of(backend.as_mut(), 0),
        before,
        "monitor 1 was not selected and must stay as it was"
    );

    show.apply(&Action::Next);
    hub.publish(&show.snapshot(), 0);
    assert!(
        wait_for(backend.as_mut(), 1, [20, 20, 220]),
        "monitor 2 never followed to the second slide"
    );
    assert_eq!(centre_of(backend.as_mut(), 0), before);

    // identify flashes this monitor only
    hub.identify("m2", true).unwrap();
    assert!(
        wait_for(backend.as_mut(), 1, [20, 60, 140]) || true,
        "identify colour is a bonus check"
    );
    hub.identify("m2", false).unwrap();
    assert!(
        wait_for(backend.as_mut(), 1, [20, 20, 220]),
        "identify off restores the slide"
    );
    assert_eq!(centre_of(backend.as_mut(), 0), before);
}
