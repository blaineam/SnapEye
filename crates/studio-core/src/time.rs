//! Time in whole microseconds, frame rates and timecode.

use serde::{Deserialize, Serialize};

/// Microseconds on the show clock (zero is when the show or recording started).
pub type Micros = u64;

pub const fn ms(n: u64) -> Micros {
    n * 1_000
}
pub const fn secs(n: u64) -> Micros {
    n * 1_000_000
}

/// A frame rate as a fraction, so 29.97 is exactly 30000/1001.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fps {
    pub num: u32,
    pub den: u32,
}

impl Fps {
    pub const F24: Fps = Fps { num: 24, den: 1 };
    pub const F25: Fps = Fps { num: 25, den: 1 };
    pub const F30: Fps = Fps { num: 30, den: 1 };
    pub const F29_97: Fps = Fps {
        num: 30000,
        den: 1001,
    };
    pub const F50: Fps = Fps { num: 50, den: 1 };
    pub const F60: Fps = Fps { num: 60, den: 1 };

    /// The whole number of frames per timecode second (29.97 counts 30).
    pub fn nominal(&self) -> u32 {
        (self.num + self.den / 2) / self.den.max(1)
    }

    /// The frame number nearest to `t`.
    pub fn frame_at(&self, t: Micros) -> u64 {
        let den = self.den as u128 * 1_000_000;
        ((t as u128 * self.num as u128 + den / 2) / den) as u64
    }

    /// The time at which frame `n` starts (rounded to a microsecond).
    pub fn time_of(&self, n: u64) -> Micros {
        let num = self.num.max(1) as u128;
        ((n as u128 * self.den as u128 * 1_000_000 + num / 2) / num) as u64
    }

    /// Snap a time to the nearest frame boundary.
    pub fn snap(&self, t: Micros) -> Micros {
        self.time_of(self.frame_at(t))
    }

    /// Drop-frame timecode exists for 29.97 only here.
    pub fn supports_drop_frame(&self) -> bool {
        *self == Fps::F29_97
    }

    /// `HH:MM:SS:FF` (`;` before the frames in drop-frame) for a frame count.
    pub fn timecode(&self, frames: u64, drop_frame: bool) -> String {
        let nominal = self.nominal() as u64;
        let drop = drop_frame && self.supports_drop_frame();
        let mut n = frames;
        if drop {
            let d = n / 17982;
            let m = n % 17982;
            n += 18 * d + if m >= 2 { 2 * ((m - 2) / 1798) } else { 0 };
        }
        let ff = n % nominal;
        let ss = (n / nominal) % 60;
        let mm = (n / (nominal * 60)) % 60;
        let hh = n / (nominal * 3600);
        let sep = if drop { ';' } else { ':' };
        format!("{hh:02}:{mm:02}:{ss:02}{sep}{ff:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        for fps in [Fps::F24, Fps::F25, Fps::F29_97, Fps::F60] {
            for n in [0u64, 1, 29, 1000, 107_892] {
                assert_eq!(fps.frame_at(fps.time_of(n)), n, "{fps:?} {n}");
            }
        }
    }

    #[test]
    fn timecode_non_drop() {
        assert_eq!(Fps::F25.timecode(25 * 3661 + 3, false), "01:01:01:03");
    }

    #[test]
    fn drop_frame_skips_two_frames_each_minute_except_the_tenth() {
        let f = Fps::F29_97;
        assert_eq!(f.timecode(1799, true), "00:00:59;29");
        assert_eq!(f.timecode(1800, true), "00:01:00;02");
        assert_eq!(f.timecode(17982, true), "00:10:00;00");
        assert_eq!(f.timecode(17982 + 1799, true), "00:10:59;29");
        assert_eq!(f.timecode(1800, false), "00:01:00:00");
    }

    #[test]
    fn snap_lands_on_a_frame() {
        let t = Fps::F30.snap(1_000_017);
        assert_eq!(Fps::F30.frame_at(t), 30);
    }
}
