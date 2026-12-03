//! Transitions as pure functions from elapsed time to the numbers a compositor needs.
//!
//! Conventions: the outgoing scene is drawn first, then the incoming scene over it with the given
//! alpha; offsets are in canvas widths and heights; a dip colour overlay is drawn on top.

use serde::{Deserialize, Serialize};

use crate::time::Micros;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Transition {
    Cut,
    Fade {
        duration_us: Micros,
    },
    Dip {
        duration_us: Micros,
        color: [u8; 3],
    },
    /// The incoming scene pushes the outgoing one out of the frame, moving towards `direction`.
    Slide {
        duration_us: Micros,
        direction: Direction,
    },
    /// A soft edge starts at the side named by `direction` and sweeps across.
    Wipe {
        duration_us: Micros,
        direction: Direction,
        softness: f32,
    },
    /// A video with alpha plays over the switch; the scene changes at `cut_point_us`.
    Stinger {
        duration_us: Micros,
        cut_point_us: Micros,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mix {
    pub alpha: f32,
    pub dx: f32,
    pub dy: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DipOverlay {
    pub color: [u8; 3],
    pub alpha: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WipeEdge {
    pub direction: Direction,
    /// Position of the leading edge; see [`wipe_coverage`].
    pub edge: f32,
    pub softness: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StingerFrame {
    /// Which moment of the stinger video to show.
    pub position_us: Micros,
    /// True once the program should show the incoming scene.
    pub switched: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransitionFrame {
    /// 0 at the start, 1 when finished.
    pub progress: f32,
    pub outgoing: Mix,
    pub incoming: Mix,
    pub dip: Option<DipOverlay>,
    pub wipe: Option<WipeEdge>,
    pub stinger: Option<StingerFrame>,
    pub done: bool,
}

fn smooth(p: f32) -> f32 {
    p * p * (3.0 - 2.0 * p)
}

impl Transition {
    pub fn duration_us(&self) -> Micros {
        match self {
            Transition::Cut => 0,
            Transition::Fade { duration_us }
            | Transition::Dip { duration_us, .. }
            | Transition::Slide { duration_us, .. }
            | Transition::Wipe { duration_us, .. }
            | Transition::Stinger { duration_us, .. } => *duration_us,
        }
    }

    /// The parameters `elapsed` after the transition started.
    pub fn frame(&self, elapsed: Micros) -> TransitionFrame {
        let dur = self.duration_us();
        let done = dur == 0 || elapsed >= dur;
        let p = if dur == 0 {
            1.0
        } else {
            (elapsed.min(dur) as f32) / dur as f32
        };
        let still = Mix {
            alpha: 1.0,
            dx: 0.0,
            dy: 0.0,
        };
        let hidden = Mix {
            alpha: 0.0,
            dx: 0.0,
            dy: 0.0,
        };
        let mut f = TransitionFrame {
            progress: p,
            outgoing: if done { hidden } else { still },
            incoming: if done { still } else { hidden },
            dip: None,
            wipe: None,
            stinger: None,
            done,
        };
        if done {
            return f;
        }
        match self {
            Transition::Cut => {}
            Transition::Fade { .. } => f.incoming.alpha = p,
            Transition::Dip { color, .. } => {
                let (show_in, a) = if p < 0.5 {
                    (false, p * 2.0)
                } else {
                    (true, (1.0 - p) * 2.0)
                };
                if show_in {
                    f.outgoing = hidden;
                    f.incoming = still;
                }
                f.dip = Some(DipOverlay {
                    color: *color,
                    alpha: a,
                });
            }
            Transition::Slide { direction, .. } => {
                let e = smooth(p);
                let (ux, uy) = unit(*direction);
                f.outgoing = Mix {
                    alpha: 1.0,
                    dx: ux * e,
                    dy: uy * e,
                };
                f.incoming = Mix {
                    alpha: 1.0,
                    dx: -ux * (1.0 - e),
                    dy: -uy * (1.0 - e),
                };
            }
            Transition::Wipe {
                direction,
                softness,
                ..
            } => {
                let s = softness.clamp(0.0, 1.0);
                f.incoming = still;
                f.wipe = Some(WipeEdge {
                    direction: *direction,
                    edge: p * (1.0 + s),
                    softness: s,
                });
            }
            Transition::Stinger { cut_point_us, .. } => {
                let switched = elapsed >= *cut_point_us;
                if switched {
                    f.outgoing = hidden;
                    f.incoming = still;
                }
                f.stinger = Some(StingerFrame {
                    position_us: elapsed,
                    switched,
                });
            }
        }
        f
    }
}

/// Which way the *content* moves for a direction.
fn unit(d: Direction) -> (f32, f32) {
    match d {
        Direction::Left => (-1.0, 0.0),
        Direction::Right => (1.0, 0.0),
        Direction::Up => (0.0, -1.0),
        Direction::Down => (0.0, 1.0),
    }
}

/// How much of the incoming scene shows at canvas point (x, y), 0..=1.
pub fn wipe_coverage(w: &WipeEdge, x: f32, y: f32) -> f32 {
    let u = match w.direction {
        Direction::Left => x,
        Direction::Right => 1.0 - x,
        Direction::Up => y,
        Direction::Down => 1.0 - y,
    };
    if w.softness <= 0.0 {
        if u < w.edge {
            1.0
        } else {
            0.0
        }
    } else {
        ((w.edge - u) / w.softness).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::ms;

    fn all() -> Vec<Transition> {
        vec![
            Transition::Cut,
            Transition::Fade {
                duration_us: ms(500),
            },
            Transition::Dip {
                duration_us: ms(500),
                color: [0, 0, 0],
            },
            Transition::Slide {
                duration_us: ms(500),
                direction: Direction::Left,
            },
            Transition::Wipe {
                duration_us: ms(500),
                direction: Direction::Right,
                softness: 0.2,
            },
            Transition::Stinger {
                duration_us: ms(1000),
                cut_point_us: ms(400),
            },
        ]
    }

    #[test]
    fn every_transition_ends_on_the_incoming_scene_alone() {
        for t in all() {
            let f = t.frame(t.duration_us() + 1);
            assert!(f.done);
            assert_eq!(f.incoming.alpha, 1.0);
            assert_eq!(f.outgoing.alpha, 0.0);
            assert!(f.dip.is_none() && f.wipe.is_none() && f.stinger.is_none());
        }
    }

    #[test]
    fn every_transition_starts_on_the_outgoing_scene() {
        for t in all().into_iter().skip(1) {
            let f = t.frame(0);
            assert!(!f.done);
            assert_eq!(f.outgoing.alpha, 1.0, "{t:?}");
            assert!(
                f.incoming.alpha == 0.0
                    || f.incoming.dx.abs() == 1.0
                    || f.incoming.dy.abs() == 1.0
                    || f.wipe.is_some()
            );
        }
    }

    #[test]
    fn fade_is_linear() {
        let t = Transition::Fade {
            duration_us: ms(1000),
        };
        assert!((t.frame(ms(250)).incoming.alpha - 0.25).abs() < 1e-6);
    }

    #[test]
    fn dip_goes_to_colour_then_back() {
        let t = Transition::Dip {
            duration_us: ms(1000),
            color: [10, 20, 30],
        };
        let mid = t.frame(ms(500));
        assert_eq!(mid.dip.unwrap().alpha, 1.0, "full colour at the midpoint");
        assert_eq!(t.frame(ms(250)).outgoing.alpha, 1.0);
        assert_eq!(t.frame(ms(750)).incoming.alpha, 1.0);
        assert_eq!(t.frame(ms(750)).outgoing.alpha, 0.0);
        assert!((t.frame(ms(250)).dip.unwrap().alpha - 0.5).abs() < 1e-6);
    }

    #[test]
    fn slide_pushes_content_towards_the_direction() {
        let t = Transition::Slide {
            duration_us: ms(1000),
            direction: Direction::Left,
        };
        let f = t.frame(ms(500));
        assert!(f.outgoing.dx < 0.0 && f.incoming.dx > 0.0);
        assert!(
            (f.incoming.dx - f.outgoing.dx - 1.0).abs() < 1e-5,
            "they stay edge to edge"
        );
    }

    #[test]
    fn wipe_coverage_sweeps_from_nothing_to_everything() {
        let t = Transition::Wipe {
            duration_us: ms(1000),
            direction: Direction::Left,
            softness: 0.25,
        };
        let start = t.frame(1).wipe.unwrap();
        assert_eq!(wipe_coverage(&start, 0.5, 0.5), 0.0);
        let mid = t.frame(ms(500)).wipe.unwrap();
        assert_eq!(wipe_coverage(&mid, 0.0, 0.5), 1.0);
        assert_eq!(wipe_coverage(&mid, 1.0, 0.5), 0.0);
        let end = t.frame(ms(999)).wipe.unwrap();
        assert!(wipe_coverage(&end, 1.0, 0.5) > 0.99);
    }

    #[test]
    fn hard_wipe_is_a_step_and_direction_flips_the_side() {
        let w = WipeEdge {
            direction: Direction::Right,
            edge: 0.3,
            softness: 0.0,
        };
        assert_eq!(wipe_coverage(&w, 0.9, 0.0), 1.0);
        assert_eq!(wipe_coverage(&w, 0.1, 0.0), 0.0);
    }

    #[test]
    fn stinger_switches_at_its_cut_point() {
        let t = Transition::Stinger {
            duration_us: ms(1000),
            cut_point_us: ms(400),
        };
        assert!(!t.frame(ms(399)).stinger.unwrap().switched);
        let f = t.frame(ms(400));
        assert!(f.stinger.unwrap().switched);
        assert_eq!(f.incoming.alpha, 1.0);
        assert_eq!(f.stinger.unwrap().position_us, ms(400));
    }

    #[test]
    fn cut_is_instant_and_json_is_tagged() {
        assert!(Transition::Cut.frame(0).done);
        let j = serde_json::to_string(&Transition::Fade { duration_us: 5 }).unwrap();
        assert_eq!(j, r#"{"type":"fade","duration_us":5}"#);
    }
}
