//! Colour matching with the camera first: when a camera exposes white balance and exposure, the
//! matcher adjusts the camera until the picture is as close to the reference as the camera can get
//! it (cleaner than correcting afterwards: no clipping, no banding), then hands the remainder to
//! the software match from `studio-color`. While the camera is on air nothing is changed.
//!
//! The camera's controls come in unknown units and unknown directions (a higher "iris" value may
//! open or close it), so each axis is driven by a secant search: a small probe step, a measurement,
//! and from then on steps sized by the measured slope. Pictures given to [`HardwareMatch::step`]
//! must reflect the camera's current settings; [`HardwareMatch::step`] tells the caller to wait
//! while a change is still settling.

use studio_color::matcher::{analyse, Analysis, MatchConfig, MatchSession, MatchState};
use studio_color::{Grade, Picture};

use crate::control::*;

#[derive(Clone, Copy, Debug)]
pub struct HwConfig {
    /// Largest change of one control per step, as a fraction of its range.
    pub max_step_frac: f32,
    /// First probe step (fraction of range) when the control's effect is not known yet.
    pub probe_frac: f32,
    /// Exposure counts as matched within this many stops.
    pub exposure_tol_stops: f32,
    /// White balance counts as matched within this (natural log of the channel ratio).
    pub wb_tol: f32,
    /// Seconds a change needs before the picture reflects it.
    pub settle_s: f32,
    /// Give up on the camera after this many steps and leave the rest to software.
    pub max_steps: u32,
    pub software: MatchConfig,
}

impl Default for HwConfig {
    fn default() -> Self {
        HwConfig {
            max_step_frac: 0.15,
            probe_frac: 0.04,
            exposure_tol_stops: 0.07,
            wb_tol: 0.03,
            settle_s: 0.5,
            max_steps: 40,
            software: MatchConfig::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Not started.
    Idle,
    /// Adjusting the camera.
    Camera,
    /// The camera is as good as it gets; software follows.
    Software,
    /// Held (locked, or the camera is on air).
    Held,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// A change is still settling; send a fresh picture after the wait.
    Waiting,
    /// Camera controls were changed.
    Adjusted(Vec<(Control, f32)>),
    /// The camera settings are final; the software grade is now being followed.
    Following,
    /// Nothing may change (locked or on air).
    Held,
    /// The camera never converged (or had nothing to adjust); software does the rest.
    GaveUp(String),
}

struct Secant {
    last: Option<(f32, f32)>,
    slope: Option<f32>,
}

impl Secant {
    fn new() -> Self {
        Secant {
            last: None,
            slope: None,
        }
    }

    /// Next value for `x` given the error measured there (zero is the goal).
    fn next(&mut self, x: f32, err: f32, range: Range, cfg: &HwConfig) -> f32 {
        let span = (range.max - range.min).max(1e-6);
        if let Some((lx, le)) = self.last {
            if (x - lx).abs() >= 0.02 * span {
                let s = (err - le) / (x - lx);
                if s.is_finite() && s.abs() > 1e-9 {
                    self.slope = Some(s);
                }
            }
        }
        self.last = Some((x, err));
        let step = match self.slope {
            Some(s) => -0.85 * err / s,
            None => {
                let p = cfg.probe_frac * span;
                if x + p > range.max {
                    -p
                } else {
                    p
                }
            }
        };
        let lim = cfg.max_step_frac * span;
        range.snap(x + step.clamp(-lim, lim))
    }
}

struct Axis {
    control: Control,
    sec: Secant,
    /// Whether the camera had this control on auto before we took over.
    was_auto: Option<bool>,
}

pub struct HardwareMatch {
    cfg: HwConfig,
    stage: Stage,
    axes: Vec<Axis>,
    session: MatchSession,
    steps: u32,
    last_change_s: f32,
    locked: bool,
    on_air: bool,
    held_by_air: bool,
    inited: bool,
    /// What the last analysis said (exposed to the UI as the remaining difference).
    pub last: Option<Analysis>,
}

impl HardwareMatch {
    pub fn new(cfg: HwConfig) -> HardwareMatch {
        HardwareMatch {
            session: MatchSession::new(cfg.software),
            cfg,
            stage: Stage::Idle,
            axes: vec![],
            steps: 0,
            last_change_s: f32::NEG_INFINITY,
            locked: false,
            on_air: false,
            held_by_air: false,
            inited: false,
            last: None,
        }
    }

    pub fn stage(&self) -> Stage {
        if self.locked || self.on_air {
            Stage::Held
        } else {
            self.stage
        }
    }

    /// The software correction to apply to the camera's picture (identity until the camera is done).
    pub fn grade(&self) -> Grade {
        if self.stage == Stage::Software || self.session.state() != MatchState::Idle {
            self.session.grade()
        } else {
            Grade::identity()
        }
    }

    pub fn session(&self) -> &MatchSession {
        &self.session
    }

    /// Freeze everything: camera settings and software grade.
    pub fn lock(&mut self) {
        self.locked = true;
        self.session.lock();
    }

    pub fn unlock(&mut self) {
        self.locked = false;
        if !self.on_air {
            self.session.unlock();
        }
    }

    pub fn is_locked(&self) -> bool {
        self.locked
    }

    /// Tell the matcher the camera is on air (or not). On air, nothing is changed: not the camera,
    /// not the grade; going off air resumes unless the match was locked by hand.
    pub fn set_on_air(&mut self, on_air: bool) {
        if on_air == self.on_air {
            return;
        }
        self.on_air = on_air;
        if on_air {
            self.held_by_air = self.session.state() == MatchState::Locked;
            self.session.lock();
        } else if !self.locked && !self.held_by_air {
            self.session.unlock();
        }
    }

    pub fn reset(&mut self) {
        let was_locked = self.locked;
        *self = HardwareMatch::new(self.cfg);
        self.locked = was_locked;
    }

    fn init(&mut self, cam: &mut dyn CameraControl, caps: &Caps) -> Result<()> {
        self.axes.clear();
        let has = |c| caps.supports(c);
        let mut want: Vec<Control> = vec![];
        if has(Control::WbRedGain) && has(Control::WbBlueGain) {
            want.push(Control::WbRedGain);
            want.push(Control::WbBlueGain);
        } else if has(Control::WhiteBalance) {
            want.push(Control::WhiteBalance);
        }
        for c in [Control::Exposure, Control::Gain, Control::Brightness] {
            if has(c) {
                want.push(c);
                break;
            }
        }
        for c in want {
            let was_auto = if caps.has_auto(c) {
                cam.get(c).ok().map(|r| r.auto)
            } else {
                None
            };
            if was_auto == Some(true) {
                // Take the control off auto, or the camera fights every change.
                cam.set_auto(c, false)?;
            }
            self.axes.push(Axis {
                control: c,
                sec: Secant::new(),
                was_auto,
            });
        }
        self.inited = true;
        Ok(())
    }

    /// Give the camera its automatic modes back (when matching is switched off).
    pub fn release(&mut self, cam: &mut dyn CameraControl) -> Result<()> {
        for a in &self.axes {
            if a.was_auto == Some(true) {
                cam.set_auto(a.control, true)?;
            }
        }
        self.axes.clear();
        self.inited = false;
        self.stage = Stage::Idle;
        Ok(())
    }

    /// One measurement. `now_s` is any steadily increasing clock in seconds, `dt` the time since
    /// the previous call (for the software smoothing).
    pub fn step(
        &mut self,
        cam: &mut dyn CameraControl,
        reference: Picture<'_>,
        target: Picture<'_>,
        now_s: f32,
        dt: f32,
    ) -> Result<Outcome> {
        if self.locked || self.on_air {
            return Ok(Outcome::Held);
        }
        if !self.inited {
            let caps = cam.capabilities()?;
            self.init(cam, &caps)?;
            self.stage = Stage::Camera;
        }
        if self.stage == Stage::Software {
            self.session.update(reference, target, dt);
            return Ok(Outcome::Following);
        }
        if now_s < self.last_change_s + self.cfg.settle_s {
            return Ok(Outcome::Waiting);
        }
        let a = analyse(reference, target, 2);
        self.last = Some(a);
        if self.axes.is_empty() {
            self.stage = Stage::Software;
            self.session.update(reference, target, dt);
            return Ok(Outcome::GaveUp(
                "this camera has no white balance or exposure control".into(),
            ));
        }
        let ln = |v: f32| v.max(1e-3).ln();
        let mut changes = vec![];
        let mut converged = true;
        let caps = cam.capabilities()?;
        for ax in &mut self.axes {
            let (err, tol) = match ax.control {
                Control::WbRedGain => (-ln(a.wb_ratio[0]), self.cfg.wb_tol),
                Control::WbBlueGain => (-ln(a.wb_ratio[2]), self.cfg.wb_tol),
                // Kelvin: the red-to-blue balance the picture still needs.
                Control::WhiteBalance => {
                    (-(ln(a.wb_ratio[0]) - ln(a.wb_ratio[2])), self.cfg.wb_tol)
                }
                _ => (-a.exposure_stops, self.cfg.exposure_tol_stops),
            };
            if err.abs() <= tol {
                continue;
            }
            converged = false;
            let range = caps
                .range(ax.control)
                .ok_or(CamError::Unsupported(ax.control.label()))?;
            let x = cam.get(ax.control)?.value;
            let nx = ax.sec.next(x, err, range, &self.cfg);
            if (nx - x).abs() > f32::EPSILON {
                cam.set(ax.control, nx)?;
                changes.push((ax.control, nx));
            }
        }
        if converged {
            self.stage = Stage::Software;
            self.session.update(reference, target, dt);
            return Ok(Outcome::Following);
        }
        self.steps += 1;
        if self.steps >= self.cfg.max_steps {
            self.stage = Stage::Software;
            return Ok(Outcome::GaveUp(format!(
                "the camera did not settle after {} adjustments",
                self.steps
            )));
        }
        if changes.is_empty() {
            // Every axis is at a limit: nothing more the camera can do.
            self.stage = Stage::Software;
            return Ok(Outcome::GaveUp(
                "the camera's controls are at their limits".into(),
            ));
        }
        self.last_change_s = now_s;
        Ok(Outcome::Adjusted(changes))
    }
}
