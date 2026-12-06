//! Planning a video trim. A cut can copy the compressed pictures untouched (instant, no quality
//! loss) only when it starts on a keyframe: a later picture is stored as a change from an earlier
//! one, so a clip that begins mid-group has nothing to start from. Otherwise the clip is
//! re-encoded. The end may fall anywhere, because pictures only depend on earlier ones.
//!
//! All times are microseconds. The platform layer reports what the file holds ([`VideoInfo`]) and
//! carries out the [`TrimPlan`] chosen here, so the choice is testable on any OS.

use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq)]
pub struct VideoInfo {
    pub duration_us: u64,
    /// Frame rate as a fraction, 60/1 for 60 fps.
    pub fps_num: u32,
    pub fps_den: u32,
    /// Presentation time of every keyframe, ascending. May be empty if unknown.
    pub keyframes_us: Vec<u64>,
    pub width: u32,
    pub height: u32,
    pub audio_tracks: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrimRequest {
    pub start_us: u64,
    pub end_us: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// Copy the compressed video and audio: no re-encode.
    Copy,
    /// Decode and encode again (hardware where available).
    Reencode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrimPlan {
    pub method: Method,
    pub start_us: u64,
    pub end_us: u64,
}

impl TrimPlan {
    pub fn duration_us(&self) -> u64 {
        self.end_us - self.start_us
    }
}

impl VideoInfo {
    /// Length of one frame in microseconds (rounded).
    pub fn frame_us(&self) -> u64 {
        let num = u64::from(self.fps_num.max(1));
        (1_000_000 * u64::from(self.fps_den.max(1)) + num / 2) / num
    }

    /// Time of frame number `n`.
    pub fn frame_time(&self, n: u64) -> u64 {
        let num = u128::from(self.fps_num.max(1));
        ((u128::from(n) * 1_000_000 * u128::from(self.fps_den.max(1)) + num / 2) / num) as u64
    }

    /// The frame boundary nearest `t`.
    pub fn snap(&self, t_us: u64) -> u64 {
        let den = u128::from(self.fps_den.max(1)) * 1_000_000;
        let n = (u128::from(t_us) * u128::from(self.fps_num.max(1)) + den / 2) / den;
        self.frame_time(n as u64)
    }

    /// Number of whole frames in the file.
    pub fn frame_count(&self) -> u64 {
        let den = u128::from(self.fps_den.max(1)) * 1_000_000;
        ((u128::from(self.duration_us) * u128::from(self.fps_num.max(1))) / den) as u64
    }

    /// Latest keyframe at or before `t`.
    pub fn keyframe_before(&self, t_us: u64) -> u64 {
        self.keyframes_us
            .iter()
            .copied()
            .filter(|k| *k <= t_us)
            .max()
            .unwrap_or(0)
    }

    /// Earliest keyframe at or after `t`, if there is one.
    pub fn keyframe_after(&self, t_us: u64) -> Option<u64> {
        self.keyframes_us.iter().copied().find(|k| *k >= t_us)
    }
}

/// Decide how to cut `req` out of the file described by `info`.
pub fn plan(info: &VideoInfo, req: TrimRequest) -> Result<TrimPlan> {
    if info.duration_us == 0 {
        return Err(Error::Backend("the video is empty".into()));
    }
    let frame = info.frame_us();
    let end_cap = info.duration_us;
    let end = info.snap(req.end_us.min(end_cap)).min(end_cap);
    let start = info.snap(req.start_us);
    if start >= end || end - start < frame / 2 {
        return Err(Error::Backend(
            "the end of the clip must come after its start".into(),
        ));
    }
    // A keyframe within half a frame of the start is the start.
    let kf = info
        .keyframes_us
        .iter()
        .copied()
        .chain(Some(0))
        .min_by_key(|k| k.abs_diff(start))
        .unwrap_or(0);
    let on_key = kf.abs_diff(start) <= frame / 2;
    Ok(if on_key && kf < end {
        TrimPlan {
            method: Method::Copy,
            start_us: kf,
            end_us: end,
        }
    } else {
        TrimPlan {
            method: Method::Reencode,
            start_us: start,
            end_us: end,
        }
    })
}

/// The picture a moment lands on: the frame whose time is nearest, never past the last frame.
/// Returns its number and its time in microseconds, so a still is always a whole frame.
pub fn still_frame(info: &VideoInfo, t_us: u64) -> (u64, u64) {
    let last = info.frame_count().saturating_sub(1);
    let n = (t_us.min(info.duration_us) * u64::from(info.fps_num) + info.fps_den as u64 * 500_000)
        / (info.fps_den as u64 * 1_000_000);
    let n = n.min(last);
    (n, info.frame_time(n))
}

/// The names of `count` stills for a recording called `stem`, numbered in order from the first
/// free number: `Clip frame 01.png`, `Clip frame 02.png`, ... Never a name that is taken.
pub fn still_names(stem: &str, count: usize, exists: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut n = 1;
    while out.len() < count {
        let name = format!("{stem} frame {n:02}.png");
        if !exists(&name) {
            out.push(name);
        }
        n += 1;
    }
    out
}

/// `Clip.mp4` becomes `Clip trimmed.mp4` (then `Clip trimmed 2.mp4` when that is taken).
pub fn trimmed_name(file_name: &str, exists: impl Fn(&str) -> bool) -> String {
    crate::naming::suffixed_name(file_name, " trimmed", exists)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10 s at 30 fps, a keyframe every 2 s.
    fn info() -> VideoInfo {
        VideoInfo {
            duration_us: 10_000_000,
            fps_num: 30,
            fps_den: 1,
            keyframes_us: (0..5).map(|i| i * 2_000_000).collect(),
            width: 1920,
            height: 1080,
            audio_tracks: 1,
        }
    }

    fn req(s: u64, e: u64) -> TrimRequest {
        TrimRequest {
            start_us: s,
            end_us: e,
        }
    }

    #[test]
    fn frame_math_is_exact_for_ntsc_rates() {
        let i = VideoInfo {
            fps_num: 30000,
            fps_den: 1001,
            ..info()
        };
        assert_eq!(i.frame_us(), 33_367);
        assert_eq!(
            i.frame_time(30000),
            1_001_000_000,
            "30000 frames take exactly 1001 s"
        );
        assert_eq!(i.snap(1_001_000_000 + 10), 1_001_000_000);
    }

    #[test]
    fn start_on_a_keyframe_copies() {
        let p = plan(&info(), req(2_000_000, 7_000_000)).unwrap();
        assert_eq!(
            p,
            TrimPlan {
                method: Method::Copy,
                start_us: 2_000_000,
                end_us: 7_000_000
            }
        );
        assert_eq!(p.duration_us(), 5_000_000);
    }

    #[test]
    fn start_of_file_copies() {
        let p = plan(&info(), req(0, 3_000_000)).unwrap();
        assert_eq!(p.method, Method::Copy);
        assert_eq!(p.start_us, 0);
    }

    #[test]
    fn start_within_half_a_frame_of_a_keyframe_snaps_to_it() {
        let p = plan(&info(), req(2_000_000 + 10_000, 6_000_000)).unwrap();
        assert_eq!((p.method, p.start_us), (Method::Copy, 2_000_000));
    }

    #[test]
    fn start_between_keyframes_reencodes_from_the_exact_frame() {
        let p = plan(&info(), req(3_000_000, 6_000_000)).unwrap();
        assert_eq!(p.method, Method::Reencode);
        assert_eq!(p.start_us, 3_000_000);
        let p = plan(&info(), req(3_010_000, 6_000_000)).unwrap();
        assert_eq!(p.start_us, 3_000_000, "snapped to a frame boundary");
    }

    #[test]
    fn end_is_snapped_clamped_and_may_be_anywhere() {
        let p = plan(&info(), req(0, 99_000_000)).unwrap();
        assert_eq!(p.end_us, 10_000_000);
        let p = plan(&info(), req(0, 4_510_000)).unwrap();
        assert_eq!(
            (p.method, p.end_us),
            (Method::Copy, 4_500_000),
            "mid-GOP end still copies"
        );
    }

    #[test]
    fn empty_or_backwards_ranges_are_refused() {
        assert!(plan(&info(), req(5_000_000, 5_000_000)).is_err());
        assert!(plan(&info(), req(6_000_000, 5_000_000)).is_err());
        assert!(
            plan(&info(), req(5_000_000, 5_005_000)).is_err(),
            "under half a frame"
        );
        assert!(plan(
            &VideoInfo {
                duration_us: 0,
                ..info()
            },
            req(0, 1)
        )
        .is_err());
        assert!(
            plan(&info(), req(20_000_000, 30_000_000)).is_err(),
            "start past the end"
        );
    }

    #[test]
    fn unknown_keyframes_still_copy_from_the_start_and_reencode_elsewhere() {
        let i = VideoInfo {
            keyframes_us: vec![],
            ..info()
        };
        assert_eq!(plan(&i, req(0, 1_000_000)).unwrap().method, Method::Copy);
        assert_eq!(
            plan(&i, req(2_000_000, 4_000_000)).unwrap().method,
            Method::Reencode
        );
    }

    #[test]
    fn one_frame_clip_is_allowed() {
        let p = plan(&info(), req(3_000_000, 3_033_333)).unwrap();
        assert_eq!(p.duration_us(), 33_333);
    }

    #[test]
    fn keyframe_neighbours_for_the_snap_buttons() {
        let i = info();
        assert_eq!(i.keyframe_before(3_900_000), 2_000_000);
        assert_eq!(i.keyframe_after(3_900_000), Some(4_000_000));
        assert_eq!(i.keyframe_after(9_000_000), None);
        assert_eq!(i.frame_count(), 300);
    }

    #[test]
    fn names_never_overwrite() {
        let none = |_: &str| false;
        assert_eq!(trimmed_name("Clip.mp4", none), "Clip trimmed.mp4");
        let taken = ["Clip trimmed.mp4", "Clip trimmed 2.mp4"];
        let exists = |n: &str| taken.contains(&n);
        assert_eq!(trimmed_name("Clip.mp4", exists), "Clip trimmed 3.mp4");
        assert_eq!(
            trimmed_name("Clip trimmed.mp4", exists),
            "Clip trimmed 3.mp4",
            "no 'trimmed trimmed'"
        );
        assert_eq!(trimmed_name("noext", none), "noext trimmed");
    }

    /// A 10 s, 60 fps recording with a keyframe every 2 s (what the tray app records): 1 s to 3 s is
    /// 2 s, whether the start is a keyframe (copy) or not (re-encode from the exact frame).
    #[test]
    fn one_to_three_seconds_of_a_ten_second_sixty_fps_clip_is_two_seconds() {
        let long = VideoInfo {
            duration_us: 10_000_000,
            fps_num: 60,
            fps_den: 1,
            keyframes_us: (0..5).map(|i| i * 2_000_000).collect(),
            width: 1920,
            height: 1080,
            audio_tracks: 0,
        };
        let p = plan(&long, req(1_000_000, 3_000_000)).unwrap();
        assert_eq!(p.method, Method::Reencode);
        assert_eq!((p.start_us, p.end_us), (1_000_000, 3_000_000));
        assert_eq!(p.duration_us(), 2_000_000);
        // Frame boundaries of a 60 fps clip: 1 s is frame 60, 3 s is frame 180.
        let q = plan(&long, req(1_000_000 + 7_000, 3_000_000 - 5_000)).unwrap();
        assert_eq!((q.start_us, q.end_us), (1_000_000, 3_000_000));
        let k = plan(&long, req(2_000_000, 4_000_000)).unwrap();
        assert_eq!(k.method, Method::Copy);
        assert_eq!(k.duration_us(), 2_000_000);
        // Two points a frame apart (the state a page that never moved its playhead would send)
        // are a valid one-frame clip to the plan; the app refuses to save one that short.
        let f = plan(&long, req(0, 33_333)).unwrap();
        assert!(f.duration_us() < 250_000);
    }

    #[test]
    fn a_moment_lands_on_the_nearest_whole_frame() {
        let i = info(); // 30 fps, 10 s
        assert_eq!(still_frame(&i, 0), (0, 0));
        assert_eq!(still_frame(&i, 3_500_000), (105, 3_500_000));
        // Just under and over a frame boundary go to the nearest frame.
        assert_eq!(still_frame(&i, 3_500_000 + 10_000).0, 105);
        assert_eq!(still_frame(&i, 3_500_000 + 20_000).0, 106);
        // Past the end it is the last picture, not one that is not there.
        let (n, t) = still_frame(&i, 99_000_000);
        assert_eq!(n, 299);
        assert_eq!(t, i.frame_time(299));
    }

    #[test]
    fn stills_are_numbered_in_order_and_never_take_a_used_name() {
        let none = |_: &str| false;
        assert_eq!(
            still_names("Clip", 3, none),
            [
                "Clip frame 01.png",
                "Clip frame 02.png",
                "Clip frame 03.png"
            ]
        );
        let taken = |n: &str| n == "Clip frame 01.png" || n == "Clip frame 03.png";
        assert_eq!(
            still_names("Clip", 2, taken),
            ["Clip frame 02.png", "Clip frame 04.png"]
        );
    }
}
