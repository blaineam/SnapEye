//! Decibels and linear gain.

/// The floor: anything quieter reads as silence.
pub const MIN_DB: f32 = -100.0;

pub fn db_to_gain(db: f32) -> f32 {
    if db <= MIN_DB {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

pub fn gain_to_db(gain: f32) -> f32 {
    if gain <= 0.0 {
        MIN_DB
    } else {
        (20.0 * gain.log10()).max(MIN_DB)
    }
}

/// Constant-power pan law: -1 is hard left, 0 is centre (-3 dB each side), 1 is hard right.
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (a.cos(), a.sin())
}

/// A bounded curve that is exactly linear below `knee` and approaches ±1 above it, so a peak
/// squashes smoothly instead of clipping harshly. Continuous, monotone and never beyond ±1.
pub fn soft_clip(x: f32, knee: f32) -> f32 {
    let knee = knee.clamp(0.0, 0.99);
    let a = x.abs();
    if a <= knee {
        x
    } else {
        x.signum() * (knee + (1.0 - knee) * ((a - knee) / (1.0 - knee)).tanh())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_gain_round_trip() {
        for db in [-60.0f32, -20.0, -6.0, 0.0, 6.0, 12.0] {
            assert!((gain_to_db(db_to_gain(db)) - db).abs() < 1e-3, "{db}");
        }
        assert_eq!(db_to_gain(-100.0), 0.0);
        assert_eq!(gain_to_db(0.0), MIN_DB);
        assert!((db_to_gain(-6.0206) - 0.5).abs() < 1e-4);
    }

    #[test]
    fn pan_law_keeps_power_constant() {
        for i in -10..=10 {
            let (l, r) = pan_gains(i as f32 / 10.0);
            assert!((l * l + r * r - 1.0).abs() < 1e-5);
        }
        let (l, r) = pan_gains(0.0);
        assert!((l - r).abs() < 1e-6 && (gain_to_db(l) + 3.01).abs() < 0.01);
        assert!(pan_gains(-1.0).1.abs() < 1e-6 && pan_gains(1.0).0.abs() < 1e-6);
    }

    #[test]
    fn soft_clip_is_linear_below_the_knee_and_bounded_above() {
        for x in [-0.7f32, -0.1, 0.0, 0.3, 0.8] {
            assert_eq!(soft_clip(x, 0.8), x);
        }
        for x in [0.9f32, 1.0, 2.0, 50.0, 1e9] {
            let y = soft_clip(x, 0.8);
            assert!(y > 0.8 && y <= 1.0, "{x} -> {y}");
            assert_eq!(soft_clip(-x, 0.8), -y, "odd symmetric");
        }
    }

    #[test]
    fn soft_clip_is_monotone_and_continuous() {
        let mut last = -2.0;
        for i in -400..=400 {
            let y = soft_clip(i as f32 / 100.0, 0.7);
            assert!(y >= last);
            assert!((y - last).abs() < 0.05 || last == -2.0);
            last = y;
        }
    }
}
