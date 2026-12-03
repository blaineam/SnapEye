//! `snapeye selftest`: checks that capture is geometrically right on whatever
//! display setup this machine has (several monitors, negative origins,
//! scaling). It needs no human: every check compares captures with each other
//! or with the sizes the system reports.

use snapeye_core::{CaptureBackend, CaptureTarget, Frame, HdrHandling, Rect};

/// What the caller says the display setup should be, so a CI job can prove
/// the scenario it set up was really in effect.
#[derive(Default, Clone)]
pub struct Expect {
    pub monitors: Option<usize>,
    pub scale_percent: Option<u32>,
    /// Scale of each display in `snapeye list` order (mixed-DPI setups).
    pub scales: Vec<u32>,
    pub negative_origin: bool,
    /// Fail unless exactly this many displays are in HDR mode.
    pub hdr: Option<usize>,
}

pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

fn bounds(rects: &[Rect]) -> Rect {
    let x0 = rects.iter().map(|r| r.x).min().unwrap_or(0);
    let y0 = rects.iter().map(|r| r.y).min().unwrap_or(0);
    let x1 = rects
        .iter()
        .map(|r| r.x + r.width as i32)
        .max()
        .unwrap_or(0);
    let y1 = rects
        .iter()
        .map(|r| r.y + r.height as i32)
        .max()
        .unwrap_or(0);
    Rect::new(x0, y0, (x1 - x0) as u32, (y1 - y0) as u32)
}

/// Desktops change a little between captures (clock, cursor), so "the same"
/// means nearly every pixel matches.
const SAME_ENOUGH: f64 = 0.97;
const TOLERANCE: u8 = 12;

pub fn run(backend: &mut dyn CaptureBackend, expect: Expect) -> Vec<Check> {
    let mut checks = Vec::new();
    let mut add = |name: &str, ok: bool, detail: String| {
        checks.push(Check {
            name: name.into(),
            ok,
            detail,
        });
    };

    let monitors = backend.monitors();
    add(
        "displays found",
        !monitors.is_empty(),
        format!("{} display(s)", monitors.len()),
    );
    if monitors.is_empty() {
        return checks;
    }
    for m in &monitors {
        add(
            &format!("display {} description", m.index),
            true,
            format!(
                "{}x{} at {},{}  scale {}%{}",
                m.rect.width,
                m.rect.height,
                m.rect.x,
                m.rect.y,
                m.scale_percent,
                if m.primary { "  primary" } else { "" }
            ),
        );
    }
    if let Some(n) = expect.monitors {
        add(
            "expected display count",
            monitors.len() == n,
            format!("wanted {n}, found {}", monitors.len()),
        );
    }
    if let Some(s) = expect.scale_percent {
        let ok = monitors.iter().all(|m| m.scale_percent == s);
        add(
            "expected display scale",
            ok,
            format!(
                "wanted {s}%, found {:?}",
                monitors.iter().map(|m| m.scale_percent).collect::<Vec<_>>()
            ),
        );
    }
    if !expect.scales.is_empty() {
        let found: Vec<u32> = monitors.iter().map(|m| m.scale_percent).collect();
        add(
            "expected per-display scales",
            found == expect.scales,
            format!("wanted {:?}, found {found:?}", expect.scales),
        );
    }
    if expect.negative_origin {
        let ok = monitors.iter().any(|m| m.rect.x < 0 || m.rect.y < 0);
        add(
            "a display sits at a negative position",
            ok,
            "left of or above the primary".into(),
        );
    }

    let hdr_displays: Vec<_> = monitors.iter().filter(|m| m.hdr).collect();
    if let Some(n) = expect.hdr {
        add(
            "expected HDR display count",
            hdr_displays.len() == n,
            format!("wanted {n}, found {}", hdr_displays.len()),
        );
    }

    // Each display's capture must be exactly its reported size in physical
    // pixels. This is what catches missing DPI awareness.
    let mut per_monitor: Vec<(Rect, Option<Frame>)> = Vec::new();
    for m in &monitors {
        match backend.capture_still(&CaptureTarget::Screen {
            monitor: Some(m.index),
        }) {
            Ok(f) => {
                add(
                    &format!("display {} size", m.index),
                    (f.width, f.height) == (m.rect.width, m.rect.height),
                    format!(
                        "captured {}x{}, display is {}x{}",
                        f.width, f.height, m.rect.width, m.rect.height
                    ),
                );
                per_monitor.push((m.rect, Some(f)));
            }
            Err(e) => {
                add(
                    &format!("display {} capture", m.index),
                    false,
                    e.to_string(),
                );
                per_monitor.push((m.rect, None));
            }
        }
    }

    let rects: Vec<Rect> = monitors.iter().map(|m| m.rect).collect();
    let all = bounds(&rects);
    let union = backend.capture_still(&CaptureTarget::Screen { monitor: None });
    let union = match union {
        Ok(f) => {
            add(
                "all displays size",
                (f.width, f.height) == (all.width, all.height),
                format!(
                    "captured {}x{}, desktop is {}x{}",
                    f.width, f.height, all.width, all.height
                ),
            );
            Some(f)
        }
        Err(e) => {
            add("all displays capture", false, e.to_string());
            None
        }
    };

    // The stitched desktop must agree with each display captured alone.
    if let Some(u) = &union {
        for (i, (rect, frame)) in per_monitor.iter().enumerate() {
            let Some(frame) = frame else { continue };
            let crop = u.crop(Rect::new(
                rect.x - all.x,
                rect.y - all.y,
                rect.width,
                rect.height,
            ));
            let sim = crop.map(|c| c.similarity(frame, TOLERANCE)).unwrap_or(0.0);
            add(
                &format!("display {i} sits where the stitched desktop says"),
                sim >= SAME_ENOUGH,
                format!("{:.1}% of pixels match", sim * 100.0),
            );
        }
    }

    // A region straddling the edge between displays, and one hanging off the
    // desktop. Both compare against the stitched desktop.
    if let Some(u) = &union {
        let mut probes = Vec::new();
        // Across the seam of two displays that touch side by side, at a height
        // both cover.
        let mut by_x: Vec<_> = monitors.iter().collect();
        by_x.sort_by_key(|m| m.rect.x);
        for pair in by_x.windows(2) {
            let (l, r) = (pair[0].rect, pair[1].rect);
            let top = l.y.max(r.y);
            let bottom = (l.y + l.height as i32).min(r.y + r.height as i32);
            if l.x + l.width as i32 == r.x && bottom - top >= 170 {
                probes.push((
                    "a region across two displays",
                    Rect::new(r.x - 100, top + 10, 200, 150),
                ));
                break;
            }
        }
        let home = monitors
            .iter()
            .find(|m| m.primary)
            .unwrap_or(&monitors[0])
            .rect;
        probes.push((
            "a region inside one display",
            Rect::new(home.x + 20, home.y + 20, 160, 120),
        ));
        for (name, region) in probes {
            let got = backend.capture_still(&CaptureTarget::Region { rect: region });
            match got {
                Ok(f) => {
                    let expected = u.crop(Rect::new(
                        region.x - all.x,
                        region.y - all.y,
                        region.width,
                        region.height,
                    ));
                    let sim = expected.map(|c| c.similarity(&f, TOLERANCE)).unwrap_or(0.0);
                    add(
                        name,
                        (f.width, f.height) == (region.width, region.height) && sim >= SAME_ENOUGH,
                        format!(
                            "{}x{} at {}, {:.1}% match",
                            f.width,
                            f.height,
                            region,
                            sim * 100.0
                        ),
                    );
                }
                Err(e) => add(name, false, e.to_string()),
            }
        }
        // Hanging off the top-left corner of the left-most display (the
        // desktop's own corner can be dead space between displays): the right
        // size, and black wherever no display is.
        let lead = monitors
            .iter()
            .min_by_key(|m| (m.rect.x, m.rect.y))
            .map(|m| m.rect);
        if let Some(lead) = lead {
            let off = Rect::new(lead.x - 40, lead.y - 30, 100, 80);
            let outside = Rect::new(lead.x - 40, lead.y - 30, 40, 30);
            let empty = !rects.iter().any(|r| r.intersect(&outside).is_some());
            match backend.capture_still(&CaptureTarget::Region { rect: off }) {
                Ok(f) => {
                    let black = !empty
                        || f.crop(Rect::new(0, 0, 40, 30)).is_some_and(|c| {
                            c.to_rgba()
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0)
                        });
                    add(
                        "a region hanging off a display's edge",
                        (f.width, f.height) == (off.width, off.height) && black,
                        format!("{}x{}, outside part black: {black}", f.width, f.height),
                    );
                }
                Err(e) => add(
                    "a region hanging off a display's edge",
                    false,
                    e.to_string(),
                ),
            }
        }
    }

    // HDR: a tone-mapped capture of ordinary desktop content must look like the
    // system's own SDR conversion, and must not come out black or washed out.
    for m in &hdr_displays {
        let target = CaptureTarget::Screen {
            monitor: Some(m.index),
        };
        let mapped = backend.capture_still(&target);
        backend.set_hdr_handling(HdrHandling::SystemSdr);
        let system = backend.capture_still(&target);
        backend.set_hdr_handling(HdrHandling::ToneMap);
        match (mapped, system) {
            (Ok(a), Ok(b)) => {
                let sim = a.similarity(&b, 24);
                add(
                    &format!(
                        "display {} in HDR matches the system's SDR conversion",
                        m.index
                    ),
                    sim >= 0.90,
                    format!(
                        "{:.1}% of pixels within tolerance, SDR white {} nits",
                        sim * 100.0,
                        m.sdr_white_nits
                    ),
                );
                let mean = mean_brightness(&a);
                add(
                    &format!("display {} in HDR is not black", m.index),
                    mean > 8.0,
                    format!("mean brightness {mean:.0} of 255"),
                );
            }
            (Err(e), _) | (_, Err(e)) => add(
                &format!("display {} HDR capture", m.index),
                false,
                e.to_string(),
            ),
        }
    }

    // The focused window, if there is one.
    if let Some(w) = backend.windows().into_iter().find(|w| w.active) {
        match backend.capture_still(&CaptureTarget::Window { id: w.id }) {
            Ok(f) => {
                let dw = f.width.abs_diff(w.rect.width);
                let dh = f.height.abs_diff(w.rect.height);
                add(
                    "active window size",
                    dw <= 24 && dh <= 24,
                    format!(
                        "captured {}x{}, frame is {}x{}",
                        f.width, f.height, w.rect.width, w.rect.height
                    ),
                );
            }
            Err(e) => add("active window capture", false, e.to_string()),
        }
    }
    checks
}

fn mean_brightness(f: &Frame) -> f64 {
    let rgba = f.to_rgba();
    let px = rgba.as_chunks::<4>().0;
    if px.is_empty() {
        return 0.0;
    }
    let sum: u64 = px
        .iter()
        .map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2]))
        .sum();
    sum as f64 / (px.len() as f64 * 3.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapeye_core::{Capabilities, Error, MonitorInfo, PixelFormat, Result, WindowInfo};

    /// A fake desktop whose pixel colour is a function of its position, so any
    /// geometry mistake shows up as a mismatch.
    struct Fake {
        monitors: Vec<MonitorInfo>,
        /// Make captures one pixel too narrow, like a DPI bug would.
        off_by_one: bool,
    }

    fn pixel(x: i32, y: i32) -> [u8; 4] {
        [
            (x * 7 + y * 3) as u8,
            (x * 5 + y * 11) as u8,
            (x + y * 13) as u8,
            255,
        ]
    }

    fn render(r: Rect, desktop: &[Rect]) -> Frame {
        let mut f = Frame::black(r.width, r.height, PixelFormat::Bgra8, 0);
        for y in 0..r.height as i32 {
            for x in 0..r.width as i32 {
                let (vx, vy) = (r.x + x, r.y + y);
                if desktop
                    .iter()
                    .any(|d| d.intersect(&Rect::new(vx, vy, 1, 1)).is_some())
                {
                    let i = (y as usize * r.width as usize + x as usize) * 4;
                    f.data[i..i + 4].copy_from_slice(&pixel(vx, vy));
                }
            }
        }
        f
    }

    impl CaptureBackend for Fake {
        fn name(&self) -> &'static str {
            "fake"
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities::default()
        }
        fn capture_still(&mut self, t: &CaptureTarget) -> Result<Frame> {
            let desktop: Vec<Rect> = self.monitors.iter().map(|m| m.rect).collect();
            let rect = match t {
                CaptureTarget::Screen { monitor: Some(i) } => self.monitors[*i as usize].rect,
                CaptureTarget::Screen { monitor: None } => bounds(&desktop),
                CaptureTarget::Region { rect } => *rect,
                CaptureTarget::Window { .. } | CaptureTarget::VrEye { .. } => {
                    Rect::new(100, 100, 300, 200)
                }
            };
            let rect = if self.off_by_one {
                Rect::new(rect.x, rect.y, rect.width - 1, rect.height)
            } else {
                rect
            };
            Ok(render(rect, &desktop))
        }
        fn monitors(&self) -> Vec<MonitorInfo> {
            self.monitors.clone()
        }
        fn windows(&self) -> Vec<WindowInfo> {
            vec![WindowInfo {
                id: 1,
                title: "w".into(),
                rect: Rect::new(100, 100, 300, 200),
                active: true,
            }]
        }
    }

    fn two_monitors() -> Vec<MonitorInfo> {
        let mk = |index, x, y, w, h, primary| MonitorInfo {
            index,
            name: format!("D{index}"),
            rect: Rect::new(x, y, w, h),
            primary,
            scale_percent: 150,
            hdr: false,
            sdr_white_nits: 80,
        };
        // A second display to the left, so it has a negative x.
        vec![
            mk(0, -640, 40, 640, 480, false),
            mk(1, 0, 0, 800, 600, true),
        ]
    }

    #[test]
    fn a_correct_backend_passes_everything() {
        let mut b = Fake {
            monitors: two_monitors(),
            off_by_one: false,
        };
        let expect = Expect {
            monitors: Some(2),
            scale_percent: Some(150),
            scales: vec![150, 150],
            hdr: Some(0),
            negative_origin: true,
        };
        let checks = run(&mut b, expect);
        let failed: Vec<_> = checks
            .iter()
            .filter(|c| !c.ok)
            .map(|c| (&c.name, &c.detail))
            .collect();
        assert!(failed.is_empty(), "{failed:?}");
        assert!(checks.len() > 8);
    }

    #[test]
    fn an_offset_layout_with_dead_space_passes() {
        // The CI layout: a smaller display to the left and 120 px lower, so the
        // desktop's top-left corner is dead space no display covers.
        let mk = |index, x, y, w, h, primary| MonitorInfo {
            index,
            name: format!("D{index}"),
            rect: Rect::new(x, y, w, h),
            primary,
            scale_percent: 100,
            hdr: false,
            sdr_white_nits: 80,
        };
        let mut b = Fake {
            monitors: vec![
                mk(0, -800, 120, 800, 600, false),
                mk(1, 0, 0, 1024, 768, true),
            ],
            off_by_one: false,
        };
        let checks = run(
            &mut b,
            Expect {
                monitors: Some(2),
                negative_origin: true,
                ..Default::default()
            },
        );
        let failed: Vec<_> = checks
            .iter()
            .filter(|c| !c.ok)
            .map(|c| (&c.name, &c.detail))
            .collect();
        assert!(failed.is_empty(), "{failed:?}");
        assert!(checks
            .iter()
            .any(|c| c.name.contains("across two displays")));
    }

    #[test]
    fn a_size_bug_is_caught() {
        let mut b = Fake {
            monitors: two_monitors(),
            off_by_one: true,
        };
        let checks = run(&mut b, Expect::default());
        assert!(checks.iter().any(|c| !c.ok && c.name.contains("size")));
    }

    #[test]
    fn wrong_scenario_is_reported() {
        let mut b = Fake {
            monitors: two_monitors(),
            off_by_one: false,
        };
        let checks = run(
            &mut b,
            Expect {
                monitors: Some(3),
                scale_percent: Some(100),
                ..Default::default()
            },
        );
        let bad: Vec<_> = checks
            .iter()
            .filter(|c| !c.ok)
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(bad, ["expected display count", "expected display scale"]);
    }

    #[test]
    fn unsupported_backend_fails_cleanly() {
        struct None_;
        impl CaptureBackend for None_ {
            fn name(&self) -> &'static str {
                "none"
            }
            fn capabilities(&self) -> Capabilities {
                Capabilities::default()
            }
            fn capture_still(&mut self, _: &CaptureTarget) -> Result<Frame> {
                Err(Error::Unsupported("no"))
            }
        }
        let checks = run(&mut None_, Expect::default());
        assert_eq!(checks.len(), 1);
        assert!(!checks[0].ok);
    }
}
