//! Sources, layers, transforms and scenes.

use serde::{Deserialize, Serialize};

use crate::luma::LumaKey;

/// Identifiers are short strings chosen by the app, stable across saves.
pub type Id = String;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SourceKind {
    Camera {
        device: String,
    },
    Screen {
        display: u32,
    },
    Window {
        title: String,
    },
    Ndi {
        name: String,
    },
    Phone {
        peer: String,
    },
    Image {
        path: String,
    },
    /// A video file with its sound, played on a cue (see `crate::media`). The range is
    /// `start_at_us` up to `end_at_us` (the end of the file when absent).
    Media {
        path: String,
        #[serde(default, rename = "loop", alias = "looped")]
        looped: bool,
        #[serde(default)]
        start_at_us: crate::time::Micros,
        #[serde(default)]
        end_at_us: Option<crate::time::Micros>,
        #[serde(default = "one")]
        volume: f32,
        /// Play the file's sound.
        #[serde(default = "yes")]
        audio: bool,
        #[serde(default)]
        on_end: crate::media::OnEnd,
        /// Start the clip each time a scene that shows it is taken to the program.
        #[serde(default = "yes")]
        play_on_take: bool,
    },
    Text {
        text: String,
    },
    Color {
        rgba: [u8; 4],
    },
    /// A picture the engine draws itself, by name: `pause_card` (the holding card) or
    /// `visualizer` (bars from the sound, for a show with no cameras).
    Generated {
        name: String,
    },
    /// The transparent lyrics and caption layer of a presentation (drawn by the slides engine).
    PresentationOverlay,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub id: Id,
    pub name: String,
    pub kind: SourceKind,
}

/// A rectangle in canvas units: 0,0 is the top left and 1,1 the bottom right.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const FULL: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    };

    /// A picture-in-picture box of `fraction` of the canvas width, `margin` from the edges, shown
    /// with the on-screen aspect `aspect` (width over height) on a 16:9 canvas.
    pub fn pip(corner: Corner, fraction: f32, aspect: f32, margin: f32) -> Rect {
        Rect::pip_on(corner, fraction, aspect, margin, 16.0 / 9.0)
    }

    /// As [`Rect::pip`] on a canvas whose width over height is `canvas_aspect`. Rectangles are in
    /// canvas units (0 to 1 each way), so a box that looks `aspect` wide on screen is
    /// `w * canvas_aspect / aspect` of the canvas height: dividing by `aspect` alone (the old
    /// arithmetic) made a 16:9 box 3.2:1 on a 16:9 canvas.
    pub fn pip_on(
        corner: Corner,
        fraction: f32,
        aspect: f32,
        margin: f32,
        canvas_aspect: f32,
    ) -> Rect {
        let w = fraction.clamp(0.05, 1.0);
        let h = (w * canvas_aspect.max(0.1) / aspect.max(0.1)).min(1.0);
        let x = match corner {
            Corner::TopLeft | Corner::BottomLeft => margin,
            _ => 1.0 - margin - w,
        };
        let y = match corner {
            Corner::TopLeft | Corner::TopRight => margin,
            _ => 1.0 - margin - h,
        };
        Rect { x, y, w, h }
    }

    pub fn intersect(&self, o: &Rect) -> Option<Rect> {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        (x1 > x0 && y1 > y0).then_some(Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        })
    }

    /// Pixel box `(x, y, w, h)` on a canvas of the given size.
    pub fn to_pixels(&self, width: u32, height: u32) -> (i32, i32, u32, u32) {
        let (fw, fh) = (width as f32, height as f32);
        (
            (self.x * fw).round() as i32,
            (self.y * fh).round() as i32,
            (self.w * fw).round().max(0.0) as u32,
            (self.h * fh).round().max(0.0) as u32,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// How much to trim from each side of the source, as a fraction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Crop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// How a source's own picture is stood up before any layout uses it: turned (clockwise, any
/// angle), mirrored and trimmed. It follows the source into every scene, so a camera that arrives
/// on its side is put right once. The crop is of the source's own picture (before turning).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Orientation {
    #[serde(default)]
    pub turn_deg: f32,
    #[serde(default)]
    pub crop: Crop,
    #[serde(default)]
    pub mirror: bool,
}

impl Orientation {
    pub fn is_default(&self) -> bool {
        *self == Orientation::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub rect: Rect,
    #[serde(default)]
    pub rotation_deg: f32,
    #[serde(default)]
    pub crop: Crop,
    #[serde(default)]
    pub mirror: bool,
}

impl Transform {
    pub fn full() -> Self {
        Transform {
            rect: Rect::FULL,
            rotation_deg: 0.0,
            crop: Crop::default(),
            mirror: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub source: Id,
    pub transform: Transform,
    #[serde(default = "one")]
    pub opacity: f32,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub luma_key: Option<LumaKey>,
}

fn one() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}

impl Layer {
    pub fn full(source: &str) -> Self {
        Layer {
            source: source.into(),
            transform: Transform::full(),
            opacity: 1.0,
            visible: true,
            luma_key: None,
        }
    }
}

/// A scene is layers, bottom first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub id: Id,
    pub name: String,
    pub layers: Vec<Layer>,
}

impl Scene {
    /// The source the edit list credits for this scene: the bottom visible layer.
    pub fn primary_source(&self) -> Option<&Id> {
        self.layers.iter().find(|l| l.visible).map(|l| &l.source)
    }

    /// Problems that would stop the scene rendering as intended.
    pub fn problems(&self, sources: &[Source]) -> Vec<String> {
        let mut out = Vec::new();
        for l in &self.layers {
            if !sources.iter().any(|s| s.id == l.source) {
                out.push(format!("layer uses unknown source '{}'", l.source));
            }
            if !(0.0..=1.0).contains(&l.opacity) {
                out.push(format!("opacity of '{}' is outside 0..1", l.source));
            }
            if l.transform.rect.w <= 0.0 || l.transform.rect.h <= 0.0 {
                out.push(format!("layer '{}' has no size", l.source));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pip_sits_in_its_corner() {
        let r = Rect::pip(Corner::BottomRight, 0.25, 16.0 / 9.0, 0.02);
        assert!((r.x + r.w - 0.98).abs() < 1e-6);
        assert!((r.y + r.h - 0.98).abs() < 1e-6);
        let r = Rect::pip(Corner::TopLeft, 0.25, 16.0 / 9.0, 0.02);
        assert_eq!((r.x, r.y), (0.02, 0.02));
    }

    /// The owner's report: the corner picture was 25% x 14% of a 16:9 canvas, 3.2:1 on screen.
    #[test]
    fn pip_looks_the_aspect_it_asks_for_on_any_canvas() {
        for canvas in [16.0f32 / 9.0, 9.0 / 16.0, 1.0, 4.0 / 3.0] {
            for aspect in [16.0f32 / 9.0, 4.0 / 3.0] {
                let r = Rect::pip_on(Corner::BottomRight, 0.3, aspect, 0.02, canvas);
                if r.h < 1.0 {
                    let on_screen = (r.w * canvas) / r.h;
                    assert!(
                        (on_screen - aspect).abs() < 1e-4,
                        "{canvas} {aspect} {on_screen}"
                    );
                }
            }
        }
        let r = Rect::pip(Corner::BottomRight, 0.3, 16.0 / 9.0, 0.02);
        assert!(
            (r.w - 0.3).abs() < 1e-6 && (r.h - 0.3).abs() < 1e-6,
            "{r:?}"
        );
    }

    #[test]
    fn pixels_and_intersection() {
        assert_eq!(Rect::FULL.to_pixels(1920, 1080), (0, 0, 1920, 1080));
        let a = Rect {
            x: 0.0,
            y: 0.0,
            w: 0.5,
            h: 0.5,
        };
        let b = Rect {
            x: 0.25,
            y: 0.25,
            w: 0.5,
            h: 0.5,
        };
        assert_eq!(
            a.intersect(&b),
            Some(Rect {
                x: 0.25,
                y: 0.25,
                w: 0.25,
                h: 0.25
            })
        );
        assert_eq!(
            a.intersect(&Rect {
                x: 0.6,
                y: 0.6,
                w: 0.1,
                h: 0.1
            }),
            None
        );
    }

    #[test]
    fn problems_are_reported() {
        let sources = vec![Source {
            id: "cam1".into(),
            name: "Cam 1".into(),
            kind: SourceKind::Camera { device: "0".into() },
        }];
        let mut s = Scene {
            id: "s".into(),
            name: "S".into(),
            layers: vec![Layer::full("cam1"), Layer::full("ghost")],
        };
        s.layers[0].opacity = 2.0;
        assert_eq!(s.problems(&sources).len(), 2);
        assert_eq!(s.primary_source().map(String::as_str), Some("cam1"));
    }

    #[test]
    fn json_round_trip_with_defaults() {
        let l: Layer = serde_json::from_str(
            r#"{"source":"a","transform":{"rect":{"x":0,"y":0,"w":1,"h":1}}}"#,
        )
        .unwrap();
        assert!(l.visible && l.opacity == 1.0 && l.luma_key.is_none());
    }
}
