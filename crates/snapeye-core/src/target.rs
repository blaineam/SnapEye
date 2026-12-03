use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

/// A rectangle in physical pixels of the virtual desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Build a rect from two arbitrary drag corners (any direction).
    pub fn from_corners(a: (i32, i32), b: (i32, i32)) -> Self {
        let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
        let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
        Self::new(x0, y0, (x1 - x0) as u32, (y1 - y0) as u32)
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Clamp into `bounds`; returns None if nothing remains.
    pub fn intersect(&self, bounds: &Rect) -> Option<Rect> {
        let x0 = self.x.max(bounds.x);
        let y0 = self.y.max(bounds.y);
        let x1 = (self.x + self.width as i32).min(bounds.x + bounds.width as i32);
        let y1 = (self.y + self.height as i32).min(bounds.y + bounds.height as i32);
        (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
    }
}

impl FromStr for Rect {
    type Err = String;

    /// `x,y,width,height`, for example `100,50,800,600` (x and y may be negative).
    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("expected x,y,width,height (like 100,50,800,600), got {s:?}");
        let parts: Vec<&str> = s.split(',').map(str::trim).collect();
        let [x, y, w, h] = parts.as_slice() else {
            return Err(bad());
        };
        let r = Rect::new(
            x.parse().map_err(|_| bad())?,
            y.parse().map_err(|_| bad())?,
            w.parse().map_err(|_| bad())?,
            h.parse().map_err(|_| bad())?,
        );
        if r.is_empty() {
            return Err("the region needs a width and height above zero".into());
        }
        Ok(r)
    }
}

impl fmt::Display for Rect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{},{}x{}", self.x, self.y, self.width, self.height)
    }
}

/// What the user wants to capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CaptureTarget {
    /// One monitor, or every monitor stitched together when `None`.
    Screen { monitor: Option<u32> },
    /// A single window by platform handle (HWND / X11 id / portal token).
    Window { id: u64 },
    /// A user-drawn region of the virtual desktop.
    Region { rect: Rect },
    /// What one eye of a VR headset sees, lens-corrected (SteamVR).
    VrEye { eye: crate::vr::Eye },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_any_direction() {
        let r = Rect::from_corners((100, 80), (10, 20));
        assert_eq!(r, Rect::new(10, 20, 90, 60));
    }

    #[test]
    fn parses_regions() {
        assert_eq!("10,20,300,400".parse(), Ok(Rect::new(10, 20, 300, 400)));
        assert_eq!(" -5, 0,10,10".parse(), Ok(Rect::new(-5, 0, 10, 10)));
        assert!("1,2,3".parse::<Rect>().is_err());
        assert!("1,2,0,4".parse::<Rect>().is_err());
        assert!("a,b,c,d".parse::<Rect>().is_err());
    }

    #[test]
    fn intersect_clamps_and_rejects() {
        let screen = Rect::new(0, 0, 1920, 1080);
        assert_eq!(
            Rect::new(1900, 1000, 100, 100).intersect(&screen),
            Some(Rect::new(1900, 1000, 20, 80))
        );
        assert_eq!(Rect::new(2000, 0, 10, 10).intersect(&screen), None);
    }
}
