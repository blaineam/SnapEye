//! `snapeye trim`: inspect a recording and cut a piece out of it. The same code the app's trim
//! window uses, so CI can test it on a real recording.

use clap::Args;
use snapeye_core::trim::{plan, Method, TrimRequest};
use std::path::PathBuf;

#[derive(Args)]
pub struct TrimArgs {
    /// The recording (an MP4).
    file: PathBuf,
    /// Where the clip starts, in seconds.
    #[arg(long, default_value_t = 0.0)]
    start: f64,
    /// Where the clip ends, in seconds. Default: the end of the video.
    #[arg(long)]
    end: Option<f64>,
    /// Where to write the clip. Default: next to the original, with " trimmed" in the name.
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Only describe the video and the cut; write nothing.
    #[arg(long)]
    info: bool,
    /// Save the picture at this moment (seconds) as a full-size PNG next to the recording; repeat
    /// for several. Nothing is trimmed when this is used.
    #[arg(long)]
    still: Vec<f64>,
}

fn us(seconds: f64) -> u64 {
    (seconds.max(0.0) * 1e6).round() as u64
}

pub fn trim(a: TrimArgs) -> Result<(), Box<dyn std::error::Error>> {
    let info = snapeye_platform::inspect_video(&a.file)?;
    println!(
        "video: {}x{}, {}/{} fps, {:.3}s, {} audio track(s)",
        info.width,
        info.height,
        info.fps_num,
        info.fps_den,
        info.duration_us as f64 / 1e6,
        info.audio_tracks
    );
    if !a.still.is_empty() {
        let dir = a.file.parent().map(PathBuf::from).unwrap_or_default();
        let stem = a
            .file
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut times: Vec<u64> = a.still.iter().map(|s| us(*s)).collect();
        times.sort_unstable();
        let names = snapeye_core::trim::still_names(&stem, times.len(), |n| dir.join(n).exists());
        for (t, name) in times.iter().zip(names) {
            let (n, at) = snapeye_core::trim::still_frame(&info, *t);
            let frame = snapeye_platform::extract_frame(&a.file, at)?;
            let png = snapeye_output::encode(&frame, snapeye_core::settings::ImageFormat::Png)?;
            std::fs::write(dir.join(&name), png)?;
            println!(
                "still: {} (frame {n} at {:.3}s, {}x{})",
                dir.join(&name).display(),
                at as f64 / 1e6,
                frame.width,
                frame.height
            );
        }
        return Ok(());
    }
    let list: Vec<String> = info
        .keyframes_us
        .iter()
        .map(|k| format!("{:.3}", *k as f64 / 1e6))
        .collect();
    println!("keyframes: {}", list.join(" "));
    let p = plan(
        &info,
        TrimRequest {
            start_us: us(a.start),
            end_us: a.end.map_or(info.duration_us, us),
        },
    )?;
    println!(
        "plan: {} start={:.3} end={:.3} length={:.3}",
        match p.method {
            Method::Copy => "copy",
            Method::Reencode => "reencode",
        },
        p.start_us as f64 / 1e6,
        p.end_us as f64 / 1e6,
        p.duration_us() as f64 / 1e6
    );
    if a.info {
        return Ok(());
    }
    let out = match a.output {
        Some(o) => o,
        None => {
            let dir = a.file.parent().map(PathBuf::from).unwrap_or_default();
            let name = a.file.file_name().map(|n| n.to_string_lossy().into_owned());
            let name = snapeye_core::trim::trimmed_name(&name.unwrap_or_default(), |n| {
                dir.join(n).exists()
            });
            dir.join(name)
        }
    };
    let started = std::time::Instant::now();
    snapeye_platform::trim_video(&a.file, &out, &p)?;
    println!(
        "trimmed to {} in {:.1}s",
        out.display(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}
