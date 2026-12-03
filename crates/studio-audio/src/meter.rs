//! Level meters: instantaneous peak and RMS, plus a peak hold that falls at a steady rate.

use crate::db::{gain_to_db, MIN_DB};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Levels {
    pub peak_db: f32,
    pub rms_db: f32,
    pub hold_db: f32,
}

#[derive(Clone, Debug)]
pub struct Meter {
    hold_db: f32,
    last: Levels,
    /// How fast the held peak falls, dB per second.
    pub fall_db_per_s: f32,
}

impl Default for Meter {
    fn default() -> Self {
        Meter {
            hold_db: MIN_DB,
            last: Levels {
                peak_db: MIN_DB,
                rms_db: MIN_DB,
                hold_db: MIN_DB,
            },
            fall_db_per_s: 20.0,
        }
    }
}

impl Meter {
    /// Measure one block that lasted `dt_s` seconds.
    pub fn update(&mut self, block: &[f32], dt_s: f32) -> Levels {
        let peak = block.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let rms = if block.is_empty() {
            0.0
        } else {
            (block.iter().map(|s| s * s).sum::<f32>() / block.len() as f32).sqrt()
        };
        let peak_db = gain_to_db(peak);
        self.hold_db = peak_db
            .max(self.hold_db - self.fall_db_per_s * dt_s)
            .max(MIN_DB);
        self.last = Levels {
            peak_db,
            rms_db: gain_to_db(rms),
            hold_db: self.hold_db,
        };
        self.last
    }

    pub fn levels(&self) -> Levels {
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_reads_the_floor() {
        let l = Meter::default().update(&[0.0; 64], 0.01);
        assert_eq!((l.peak_db, l.rms_db), (MIN_DB, MIN_DB));
    }

    #[test]
    fn a_full_scale_square_wave() {
        let block: Vec<f32> = (0..64)
            .map(|i| if i % 2 == 0 { 1.0 } else { -1.0 })
            .collect();
        let l = Meter::default().update(&block, 0.01);
        assert!(l.peak_db.abs() < 1e-4 && l.rms_db.abs() < 1e-4);
    }

    #[test]
    fn a_half_scale_sine_is_minus_six_peak_and_three_less_rms() {
        let block: Vec<f32> = (0..4800)
            .map(|i| 0.5 * (i as f32 * std::f32::consts::TAU / 48.0).sin())
            .collect();
        let l = Meter::default().update(&block, 0.1);
        assert!((l.peak_db + 6.02).abs() < 0.05, "{l:?}");
        assert!((l.rms_db + 9.03).abs() < 0.05, "{l:?}");
    }

    #[test]
    fn the_hold_falls_steadily_after_a_peak() {
        let mut m = Meter::default();
        m.update(&[1.0], 0.0);
        let after = m.update(&[0.0], 0.5);
        assert!((after.hold_db + 10.0).abs() < 1e-3, "{after:?}");
        assert_eq!(after.peak_db, MIN_DB);
        assert_eq!(m.update(&[0.0], 100.0).hold_db, MIN_DB);
    }
}
