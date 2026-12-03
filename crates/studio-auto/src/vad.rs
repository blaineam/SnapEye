//! Voice-activity detection per microphone: a level goes in, "speaking" comes out, with
//! hysteresis so a breath or a cough does not flicker the director.

use studio_core::time::Micros;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VadConfig {
    /// Level (dBFS) that starts counting as speech.
    pub on_db: f32,
    /// Level the signal must fall below to start counting as silence. Below `on_db`.
    pub off_db: f32,
    /// Speech must stay above `on_db` this long before it counts.
    pub attack_us: Micros,
    /// Silence must last this long before speech is over (bridges the gaps between words).
    pub release_us: Micros,
}

impl Default for VadConfig {
    fn default() -> Self {
        VadConfig {
            on_db: -40.0,
            off_db: -48.0,
            attack_us: 150_000,
            release_us: 700_000,
        }
    }
}

impl VadConfig {
    pub fn is_valid(&self) -> bool {
        self.off_db < self.on_db
    }
}

/// Root-mean-square level of a block in dBFS (-120 for silence).
pub fn rms_dbfs(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return -120.0;
    }
    let ms = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    if ms <= 1e-12 {
        -120.0
    } else {
        (10.0 * ms.log10()).max(-120.0)
    }
}

#[derive(Clone, Debug)]
pub struct Vad {
    cfg: VadConfig,
    speaking: bool,
    above_since: Option<Micros>,
    below_since: Option<Micros>,
}

/// A change of state and when speech really began or ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub speaking: bool,
    pub at: Micros,
}

impl Vad {
    pub fn new(cfg: VadConfig) -> Self {
        Vad {
            cfg,
            speaking: false,
            above_since: None,
            below_since: None,
        }
    }

    pub fn speaking(&self) -> bool {
        self.speaking
    }

    /// Feed the level at time `now`; returns a change when the state flips. The reported time is
    /// when the level first crossed, not when the delay elapsed.
    pub fn update(&mut self, now: Micros, level_db: f32) -> Option<Change> {
        if !self.speaking {
            self.below_since = None;
            if level_db >= self.cfg.on_db {
                let since = *self.above_since.get_or_insert(now);
                if now.saturating_sub(since) >= self.cfg.attack_us {
                    self.speaking = true;
                    self.above_since = None;
                    return Some(Change {
                        speaking: true,
                        at: since,
                    });
                }
            } else {
                self.above_since = None;
            }
        } else {
            self.above_since = None;
            if level_db < self.cfg.off_db {
                let since = *self.below_since.get_or_insert(now);
                if now.saturating_sub(since) >= self.cfg.release_us {
                    self.speaking = false;
                    self.below_since = None;
                    return Some(Change {
                        speaking: false,
                        at: since,
                    });
                }
            } else {
                self.below_since = None;
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(vad: &mut Vad, levels: &[(u64, f32)]) -> Vec<Change> {
        levels
            .iter()
            .filter_map(|&(ms, db)| vad.update(ms * 1000, db))
            .collect()
    }

    #[test]
    fn rms_levels() {
        assert_eq!(rms_dbfs(&[]), -120.0);
        assert_eq!(rms_dbfs(&[0.0; 64]), -120.0);
        assert!((rms_dbfs(&[1.0; 64]) - 0.0).abs() < 1e-4);
        assert!((rms_dbfs(&[0.1; 64]) + 20.0).abs() < 1e-3);
    }

    #[test]
    fn a_short_blip_is_not_speech() {
        let mut v = Vad::new(VadConfig::default());
        let ch = run(
            &mut v,
            &[
                (0, -60.0),
                (100, -20.0),
                (150, -20.0),
                (200, -60.0),
                (1000, -60.0),
            ],
        );
        assert!(ch.is_empty());
    }

    #[test]
    fn speech_starts_after_the_attack_and_is_dated_to_the_crossing() {
        let mut v = Vad::new(VadConfig::default());
        let ch = run(
            &mut v,
            &[(0, -60.0), (100, -20.0), (200, -20.0), (300, -20.0)],
        );
        assert_eq!(
            ch,
            [Change {
                speaking: true,
                at: 100_000
            }]
        );
        assert!(v.speaking());
    }

    #[test]
    fn gaps_between_words_do_not_end_speech() {
        let mut v = Vad::new(VadConfig::default());
        run(&mut v, &[(0, -20.0), (200, -20.0)]);
        assert!(v.speaking());
        let ch = run(
            &mut v,
            &[(300, -70.0), (500, -70.0), (700, -20.0), (800, -20.0)],
        );
        assert!(ch.is_empty() && v.speaking());
    }

    #[test]
    fn speech_ends_after_the_release() {
        let mut v = Vad::new(VadConfig::default());
        run(&mut v, &[(0, -20.0), (200, -20.0)]);
        let ch = run(&mut v, &[(300, -70.0), (600, -70.0), (1100, -70.0)]);
        assert_eq!(
            ch,
            [Change {
                speaking: false,
                at: 300_000
            }]
        );
    }

    #[test]
    fn the_hysteresis_band_holds_the_state() {
        let mut v = Vad::new(VadConfig::default());
        run(&mut v, &[(0, -20.0), (200, -20.0)]);
        // -44 is below "on" but above "off": still speaking, however long it lasts.
        let ch = run(&mut v, &[(300, -44.0), (2000, -44.0), (5000, -44.0)]);
        assert!(ch.is_empty() && v.speaking());
        // and the same level never starts speech from silence
        let mut s = Vad::new(VadConfig::default());
        assert!(run(&mut s, &[(0, -44.0), (2000, -44.0)]).is_empty() && !s.speaking());
    }

    #[test]
    fn config_validity() {
        assert!(VadConfig::default().is_valid());
        assert!(!VadConfig {
            on_db: -50.0,
            off_db: -40.0,
            ..Default::default()
        }
        .is_valid());
    }
}
