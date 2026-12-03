//! WebVTT and SRT files.

use crate::cue::{Cue, Micros};

fn parts(us: Micros) -> (u64, u64, u64, u64) {
    let ms = us / 1000;
    (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

fn vtt_time(us: Micros) -> String {
    let (h, m, s, ms) = parts(us);
    format!("{h:02}:{m:02}:{s:02}.{ms:03}")
}

fn srt_time(us: Micros) -> String {
    let (h, m, s, ms) = parts(us);
    format!("{h:02}:{m:02}:{s:02},{ms:03}")
}

/// Text safe for a cue: no blank lines (they end a cue) and, for WebVTT, escaped `&` and `<`.
fn body(text: &str, vtt: bool) -> String {
    let t: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let t = t.join("\n");
    if vtt {
        t.replace('&', "&amp;").replace('<', "&lt;")
    } else {
        t
    }
}

/// Final cues only, in time order.
fn finals(cues: &[Cue]) -> Vec<&Cue> {
    let mut v: Vec<&Cue> = cues
        .iter()
        .filter(|c| !c.provisional && !body(&c.text, false).is_empty())
        .collect();
    v.sort_by_key(|c| c.start_us);
    v
}

pub fn to_vtt(cues: &[Cue]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for c in finals(cues) {
        out += &format!(
            "{} --> {}\n{}\n\n",
            vtt_time(c.start_us),
            vtt_time(c.end_us),
            body(&c.text, true)
        );
    }
    out
}

pub fn to_srt(cues: &[Cue]) -> String {
    let mut out = String::new();
    for (i, c) in finals(cues).iter().enumerate() {
        out += &format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            srt_time(c.start_us),
            srt_time(c.end_us),
            body(&c.text, false)
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample() -> Vec<Cue> {
        let c = |id, s, e, t: &str, p| Cue {
            id,
            start_us: s,
            end_us: e,
            text: t.into(),
            provisional: p,
        };
        vec![
            c(
                2,
                3_725_500_000,
                3_728_000_000,
                "Second hour\nstarts here",
                false,
            ),
            c(1, 1_000_000, 2_400_000, "Good morning & welcome", false),
            c(3, 5_000_000, 6_000_000, "never shown", true),
            c(4, 7_000_000, 8_000_000, "a <b> tag\n\n", false),
        ]
    }

    #[test]
    fn vtt_matches_the_golden_file() {
        assert_eq!(
            to_vtt(&sample()),
            include_str!("../tests/golden/sample.vtt")
        );
    }

    #[test]
    fn srt_matches_the_golden_file() {
        assert_eq!(
            to_srt(&sample()),
            include_str!("../tests/golden/sample.srt")
        );
    }

    #[test]
    fn no_cues_is_a_valid_empty_file() {
        assert_eq!(to_vtt(&[]), "WEBVTT\n\n");
        assert_eq!(to_srt(&[]), "");
    }

    #[test]
    fn times_roll_over_hours_minutes_and_seconds() {
        assert_eq!(vtt_time(3_725_500_000), "01:02:05.500");
        assert_eq!(srt_time(59_999_000), "00:00:59,999");
    }
}

/// Write `<recording>.vtt` and `<recording>.srt` beside a recording (`clip.mp4` gets `clip.vtt`
/// and `clip.srt`). Returns the two paths.
pub fn write_sidecars(
    recording: &std::path::Path,
    cues: &[Cue],
) -> std::io::Result<(std::path::PathBuf, std::path::PathBuf)> {
    let (vtt, srt) = (
        recording.with_extension("vtt"),
        recording.with_extension("srt"),
    );
    std::fs::write(&vtt, to_vtt(cues))?;
    std::fs::write(&srt, to_srt(cues))?;
    Ok((vtt, srt))
}

#[cfg(test)]
mod sidecar_tests {
    use super::*;

    #[test]
    fn sidecars_land_beside_the_recording() {
        let d = std::env::temp_dir().join(format!("sidecar-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let rec = d.join("Screen Recording.mp4");
        let cue = Cue {
            id: 1,
            start_us: 0,
            end_us: 1_000_000,
            text: "Hi".into(),
            provisional: false,
        };
        let (v, s) = write_sidecars(&rec, &[cue]).unwrap();
        assert_eq!(v.file_name().unwrap(), "Screen Recording.vtt");
        assert!(std::fs::read_to_string(s)
            .unwrap()
            .contains("00:00:00,000 --> 00:00:01,000"));
        let _ = std::fs::remove_dir_all(d);
    }
}
