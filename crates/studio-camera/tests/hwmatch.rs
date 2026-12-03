//! Hardware-first colour matching against simulated cameras whose pictures really depend on their
//! settings (white balance, exposure) and carry a known colour error.

use std::collections::BTreeMap;

use studio_camera::control::*;
use studio_camera::hwmatch::*;
use studio_color::space::delta_e_rgb8;
use studio_color::synth::{CameraModel, Scene};
use studio_color::{Grade, Picture};

const W: u32 = 128;
const H: u32 = 72;

#[derive(Clone, Copy, PartialEq)]
enum Wb {
    Gains,
    Kelvin,
    None,
}

#[derive(Clone, Copy, PartialEq)]
enum Ex {
    Time,
    /// Higher value is DARKER (like an ONVIF iris attenuation or a "gain reduction").
    InvertedBrightness,
    None,
}

struct Rig {
    scene: Scene,
    base: CameraModel,
    wb: Wb,
    ex: Ex,
    caps: Caps,
    values: BTreeMap<Control, Reading>,
    sets: Vec<(Control, f32, f32)>, // control, new value, range span
    auto_calls: Vec<(Control, bool)>,
}

impl Rig {
    fn new(base: CameraModel, wb: Wb, ex: Ex) -> Rig {
        let mut r = Rig {
            scene: Scene::studio(W, H),
            base,
            wb,
            ex,
            caps: Caps::default(),
            values: BTreeMap::new(),
            sets: vec![],
            auto_calls: vec![],
        };
        let rg = |min, max, step, default| Range {
            min,
            max,
            step,
            default,
        };
        match wb {
            Wb::Gains => {
                r.add(Control::WbRedGain, rg(0.0, 255.0, 1.0, 128.0), true);
                r.add(Control::WbBlueGain, rg(0.0, 255.0, 1.0, 128.0), true);
            }
            Wb::Kelvin => r.add(
                Control::WhiteBalance,
                rg(2800.0, 6500.0, 100.0, 4600.0),
                true,
            ),
            Wb::None => {}
        }
        match ex {
            Ex::Time => r.add(Control::Exposure, rg(1.0, 40.0, 0.5, 20.0), true),
            Ex::InvertedBrightness => r.add(Control::Brightness, rg(0.0, 100.0, 1.0, 50.0), false),
            Ex::None => {}
        }
        r
    }

    fn add(&mut self, c: Control, range: Range, auto: bool) {
        self.caps.controls.insert(c, Capability { range, auto });
        self.values.insert(
            c,
            Reading {
                value: range.default,
                auto,
            },
        );
    }

    /// What the camera's picture really is, given its settings.
    fn model(&self) -> CameraModel {
        let mut m = self.base;
        let v = |c: Control| self.values.get(&c).copied();
        match self.wb {
            Wb::Gains => {
                if let (Some(r), Some(b)) = (v(Control::WbRedGain), v(Control::WbBlueGain)) {
                    if !r.auto {
                        m.wb[0] *= r.value / 128.0;
                        m.wb[2] *= b.value / 128.0;
                    }
                }
            }
            Wb::Kelvin => {
                if let Some(k) = v(Control::WhiteBalance) {
                    if !k.auto {
                        let f = (k.value / 4600.0).powf(0.7); // a higher setting warms the picture
                        m.wb[0] *= f;
                        m.wb[2] /= f;
                    }
                }
            }
            Wb::None => {}
        }
        match self.ex {
            Ex::Time => {
                if let Some(e) = v(Control::Exposure) {
                    if !e.auto {
                        m.stops += (e.value / 20.0).log2();
                    }
                }
            }
            Ex::InvertedBrightness => {
                if let Some(b) = v(Control::Brightness) {
                    m.stops += (50.0 - b.value) / 40.0;
                }
            }
            Ex::None => {}
        }
        m
    }

    fn picture(&self) -> Vec<u8> {
        self.scene.shoot(&self.model())
    }
}

impl CameraControl for Rig {
    fn name(&self) -> String {
        "rig".into()
    }
    fn capabilities(&mut self) -> Result<Caps> {
        Ok(self.caps.clone())
    }
    fn get(&mut self, c: Control) -> Result<Reading> {
        self.values
            .get(&c)
            .copied()
            .ok_or(CamError::Unsupported(c.label()))
    }
    fn set(&mut self, c: Control, v: f32) -> Result<()> {
        let cap = *self
            .caps
            .controls
            .get(&c)
            .ok_or(CamError::Unsupported(c.label()))?;
        if !cap.range.contains(v) {
            return Err(CamError::OutOfRange {
                what: c.label(),
                min: cap.range.min,
                max: cap.range.max,
                got: v,
            });
        }
        self.sets.push((c, v, cap.range.max - cap.range.min));
        self.values.insert(
            c,
            Reading {
                value: v,
                auto: false,
            },
        );
        Ok(())
    }
    fn set_auto(&mut self, c: Control, on: bool) -> Result<()> {
        if !self.caps.has_auto(c) {
            return Err(CamError::Unsupported("auto"));
        }
        self.auto_calls.push((c, on));
        if let Some(r) = self.values.get_mut(&c) {
            r.auto = on;
        }
        Ok(())
    }
}

fn mean_de(a: &[u8], b: &[u8]) -> f32 {
    let n = a.len() / 4;
    (0..n)
        .map(|i| {
            delta_e_rgb8(
                [a[i * 4], a[i * 4 + 1], a[i * 4 + 2]],
                [b[i * 4], b[i * 4 + 1], b[i * 4 + 2]],
            )
        })
        .sum::<f32>()
        / n as f32
}

fn graded(g: &Grade, rgba: &[u8]) -> Vec<u8> {
    let mut v = rgba.to_vec();
    g.apply_buffer(&mut v);
    v
}

struct Run {
    de_before: f32,
    de_hw_only: f32,
    de_final: f32,
    outcomes: Vec<Outcome>,
    camera_sets_after_following: usize,
    steps_to_following: usize,
}

fn run(rig: &mut Rig, m: &mut HardwareMatch, seconds: f32) -> Run {
    let reference = rig.scene.shoot(&CameraModel::PERFECT);
    let de_before = mean_de(&rig.picture(), &reference);
    let mut outcomes = vec![];
    let (mut t, dt) = (0.0f32, 0.25f32);
    let mut de_hw_only = f32::NAN;
    let (mut following_at, mut sets_at_following) = (None, 0);
    while t < seconds {
        let tg = rig.picture();
        let o = m
            .step(
                rig,
                Picture::new(W, H, &reference),
                Picture::new(W, H, &tg),
                t,
                dt,
            )
            .expect("step");
        if matches!(o, Outcome::Following | Outcome::GaveUp(_)) && following_at.is_none() {
            following_at = Some(outcomes.len());
            sets_at_following = rig.sets.len();
            de_hw_only = mean_de(&rig.picture(), &reference);
        }
        outcomes.push(o);
        t += dt;
    }
    let de_final = mean_de(&graded(&m.grade(), &rig.picture()), &reference);
    Run {
        de_before,
        de_hw_only,
        de_final,
        camera_sets_after_following: rig.sets.len() - sets_at_following,
        steps_to_following: following_at.unwrap_or(usize::MAX),
        outcomes,
    }
}

fn software_only_de(base: CameraModel) -> f32 {
    let mut rig = Rig::new(base, Wb::None, Ex::None);
    let mut m = HardwareMatch::new(HwConfig::default());
    run(&mut rig, &mut m, 60.0).de_final
}

fn error() -> CameraModel {
    CameraModel {
        wb: [1.25, 1.0, 0.8],
        stops: 0.5,
        gamma: 1.1,
        black: 0.0,
        saturation: 0.85,
    }
}

fn check(wb: Wb, ex: Ex) {
    let base = error();
    let mut rig = Rig::new(base, wb, ex);
    let mut m = HardwareMatch::new(HwConfig::default());
    let r = run(&mut rig, &mut m, 90.0);
    let soft = software_only_de(base);
    eprintln!("{wb:?}/{ex:?}: before {:.2}, camera only {:.2}, camera+software {:.2}, software only {:.2}, steps {}", r.de_before, r.de_hw_only, r.de_final, soft, r.steps_to_following,
        wb = match wb { Wb::Gains => "gains", Wb::Kelvin => "kelvin", Wb::None => "nowb" }, ex = match ex { Ex::Time => "time", Ex::InvertedBrightness => "inverted", Ex::None => "noex" });
    assert!(
        r.steps_to_following < 30,
        "the camera converges in a bounded number of steps: {}",
        r.steps_to_following
    );
    assert!(
        r.de_hw_only < r.de_before * 0.6,
        "the camera alone gets much closer: {} -> {}",
        r.de_before,
        r.de_hw_only
    );
    assert!(
        r.de_final < 1.6,
        "camera plus software ends close: {}",
        r.de_final
    );
    assert!(
        r.de_final <= soft + 0.35,
        "and is no worse than software alone ({} vs {})",
        r.de_final,
        soft
    );
    assert_eq!(
        r.camera_sets_after_following, 0,
        "once the camera is done it is left alone"
    );
    assert_eq!(m.stage(), Stage::Software);
    // Bounded steps: no change over 15% of the control's range.
    let mut last: BTreeMap<Control, f32> = BTreeMap::new();
    for (c, v, span) in &rig.sets {
        if let Some(p) = last.get(c) {
            assert!(
                (v - p).abs() <= 0.15 * span + 0.03 * span,
                "{c:?} jumped {} of {span}",
                (v - p).abs()
            );
        }
        last.insert(*c, *v);
    }
    // Auto modes were switched off to take over, and come back on release.
    assert!(rig.auto_calls.iter().all(|(_, on)| !on));
    m.release(&mut rig).unwrap();
    assert!(
        rig.values
            .values()
            .zip(rig.caps.controls.values())
            .all(|(v, c)| !c.auto || v.auto),
        "autos restored"
    );
}

#[test]
fn red_and_blue_gains_and_exposure_time() {
    check(Wb::Gains, Ex::Time);
}

#[test]
fn colour_temperature_and_exposure_time() {
    check(Wb::Kelvin, Ex::Time);
}

#[test]
fn an_exposure_control_that_works_backwards_is_learned() {
    check(Wb::Gains, Ex::InvertedBrightness);
}

#[test]
fn a_camera_with_no_controls_is_matched_in_software_alone() {
    let base = error();
    let mut rig = Rig::new(base, Wb::None, Ex::None);
    let mut m = HardwareMatch::new(HwConfig::default());
    let r = run(&mut rig, &mut m, 60.0);
    assert!(rig.sets.is_empty() && rig.auto_calls.is_empty());
    assert!(
        matches!(&r.outcomes[0], Outcome::GaveUp(m) if m.contains("no white balance or exposure")),
        "{:?}",
        r.outcomes[0]
    );
    assert!(
        r.de_final < r.de_before * 0.5,
        "{} -> {}",
        r.de_before,
        r.de_final
    );
    assert!(!m.grade().is_identity());
}

#[test]
fn nothing_changes_while_the_camera_is_on_air_or_the_match_is_locked() {
    let mut rig = Rig::new(error(), Wb::Gains, Ex::Time);
    let mut m = HardwareMatch::new(HwConfig::default());
    let reference = rig.scene.shoot(&CameraModel::PERFECT);
    let (mut t, dt) = (0.0f32, 0.25f32);
    // Get partway: a few camera steps.
    let mut n = 0;
    while n < 2 {
        assert!(t < 60.0, "the camera never needed adjusting");
        let tg = rig.picture();
        if matches!(
            m.step(
                &mut rig,
                Picture::new(W, H, &reference),
                Picture::new(W, H, &tg),
                t,
                dt
            )
            .unwrap(),
            Outcome::Adjusted(_)
        ) {
            n += 1;
        }
        t += dt;
    }
    let sets_before = rig.sets.len();
    let grade_before = m.grade();
    m.set_on_air(true);
    assert_eq!(m.stage(), Stage::Held);
    for _ in 0..80 {
        let tg = rig.picture();
        assert_eq!(
            m.step(
                &mut rig,
                Picture::new(W, H, &reference),
                Picture::new(W, H, &tg),
                t,
                dt
            )
            .unwrap(),
            Outcome::Held
        );
        t += dt;
    }
    assert_eq!(rig.sets.len(), sets_before, "no camera change on air");
    assert_eq!(m.grade(), grade_before, "no grade change on air");
    // Off air it carries on and finishes.
    m.set_on_air(false);
    let mut following = false;
    for _ in 0..200 {
        let tg = rig.picture();
        let o = m
            .step(
                &mut rig,
                Picture::new(W, H, &reference),
                Picture::new(W, H, &tg),
                t,
                dt,
            )
            .unwrap();
        t += dt;
        if o == Outcome::Following {
            following = true;
        }
    }
    assert!(following, "it carries on and finishes after going off air");
    // A hand lock survives going on and off air.
    m.lock();
    let g = m.grade();
    m.set_on_air(true);
    m.set_on_air(false);
    assert!(m.is_locked());
    let tg = graded(
        &Grade::identity(),
        &Rig::new(
            CameraModel {
                stops: -1.0,
                ..error()
            },
            Wb::None,
            Ex::None,
        )
        .picture(),
    );
    for _ in 0..40 {
        assert_eq!(
            m.step(
                &mut rig,
                Picture::new(W, H, &reference),
                Picture::new(W, H, &tg),
                t,
                dt
            )
            .unwrap(),
            Outcome::Held
        );
        t += dt;
    }
    assert_eq!(m.grade(), g);
    m.unlock();
    assert!(!m.is_locked());
}

#[test]
fn a_change_is_given_time_to_settle_before_it_is_measured() {
    let mut rig = Rig::new(error(), Wb::Gains, Ex::Time);
    let mut m = HardwareMatch::new(HwConfig::default());
    let reference = rig.scene.shoot(&CameraModel::PERFECT);
    let tg = rig.picture();
    let o = m
        .step(
            &mut rig,
            Picture::new(W, H, &reference),
            Picture::new(W, H, &tg),
            0.0,
            0.1,
        )
        .unwrap();
    assert!(matches!(o, Outcome::Adjusted(_)));
    let n = rig.sets.len();
    let o = m
        .step(
            &mut rig,
            Picture::new(W, H, &reference),
            Picture::new(W, H, &tg),
            0.2,
            0.1,
        )
        .unwrap();
    assert_eq!(o, Outcome::Waiting);
    assert_eq!(rig.sets.len(), n, "nothing sent while waiting");
}

#[test]
fn a_camera_that_cannot_reach_the_reference_gives_up_without_oscillating() {
    // Exposure control that does nothing: the matcher must stop, not search forever.
    let mut rig = Rig::new(error(), Wb::None, Ex::Time);
    rig.base.stops = 0.5;
    let mut m = HardwareMatch::new(HwConfig {
        max_steps: 12,
        ..HwConfig::default()
    });
    // Make the exposure control inert by pinning the effect: (override model by zero slope)
    rig.ex = Ex::None;
    let r = run(&mut rig, &mut m, 60.0);
    assert!(r.steps_to_following <= 26, "{}", r.steps_to_following);
    assert!(rig.sets.len() <= 13);
    assert_eq!(m.stage(), Stage::Software);
    assert!(r.de_final < r.de_before, "software still helps");
}
