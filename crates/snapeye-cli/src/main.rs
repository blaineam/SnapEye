use clap::{Args, Parser, Subcommand, ValueEnum};
use snapeye_core::{
    frame_ops::compose,
    settings::{Destination, ImageFormat},
    vr::{eye_path, Eye, VrSelection},
    CaptureBackend, CaptureTarget, Frame, PickMode, Picked, Rect, Settings,
};
use snapeye_output::Delivered;
mod selftest;
mod trim_cmd;

use std::{
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, Mutex},
};

/// Screenshots and screen recording. This command line is also the test
/// harness for the capture backends.
#[derive(Parser)]
#[command(name = "snapeye", version)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// What this system can do (default).
    Doctor,
    /// List displays and capturable windows.
    List,
    /// Take a screenshot.
    Shot(ShotArgs),
    /// Record the screen, a window or an area to an MP4 video.
    Record(RecordArgs),
    /// Keep the last seconds of the screen in memory and save them to an MP4 on demand.
    Replay(ReplayArgs),
    /// List the programs whose sound can be recorded on its own (see `record --audio-app`).
    AudioApps,
    /// List the webcams this computer has.
    Cameras,
    /// Show the on-screen picker and print what was chosen (drag a region, or Space then click a window).
    Pick(PickArgs),
    /// Run in the background and take screenshots from the global hotkeys.
    Daemon,
    /// Check that capture is geometrically right on this machine's displays.
    Selftest(SelftestArgs),
    /// Cut a clip out of a recording (copies without re-encoding when it can).
    Trim(trim_cmd::TrimArgs),
    /// Print the default settings.
    Settings,
}

#[derive(Args)]
struct RecordArgs {
    /// Record what one eye of a SteamVR headset sees, lens-corrected: `left`, `right` or `both`
    /// (two files). SteamVR must be running.
    #[arg(long, conflicts_with_all = ["display", "window", "region", "pick"])]
    vr: Option<VrSelection>,
    /// Record one display by number (see `snapeye list`). Default: the main display.
    #[arg(long, conflicts_with_all = ["window", "region", "pick"])]
    display: Option<u32>,
    /// Record a window by id, or `active` for the focused one.
    #[arg(long, conflicts_with_all = ["region", "pick"])]
    window: Option<String>,
    /// Record a rectangle inside one display: x,y,width,height.
    #[arg(long, conflicts_with = "pick")]
    region: Option<Rect>,
    /// Choose the area on screen first.
    #[arg(long)]
    pick: bool,
    /// Stop after this many seconds. Default: until you press Enter.
    #[arg(long)]
    seconds: Option<f64>,
    /// Frames per second.
    #[arg(long, default_value_t = 60)]
    fps: u32,
    /// Leave the mouse pointer out of the video.
    #[arg(long)]
    no_cursor: bool,
    /// What to record the sound of: everything you hear, your microphone, both, or nothing.
    /// Default: everything you hear, skipped with a warning if there is no sound device.
    #[arg(long, value_enum)]
    audio: Option<AudioKind>,
    /// Overlay a webcam in a corner: `default`, a camera's name (see `snapeye cameras`), or
    /// `test` for a built-in test pattern.
    #[arg(long)]
    webcam: Option<String>,
    /// Which corner the webcam sits in.
    #[arg(long, value_enum, default_value = "br")]
    webcam_corner: CornerArg,
    /// Webcam overlay width as a fraction of the video width (0.05 to 0.5).
    #[arg(long, default_value_t = 0.2)]
    webcam_size: f32,
    /// Flip the webcam overlay left to right, like a mirror.
    #[arg(long)]
    webcam_mirror: bool,
    /// Also save the camera's own full-resolution video. Optionally give the file name; by
    /// default it goes next to the recording, ending in -webcam.mp4.
    #[arg(long, num_args = 0..=1, default_missing_value = "")]
    webcam_file: Option<String>,
    /// Clean up the microphone while recording (hum, hiss, a gentle gate and a leveller).
    #[arg(long)]
    clean_mic: bool,
    /// Shift the sound against the picture, in milliseconds (positive = later).
    #[arg(long, default_value_t = 0, allow_negative_numbers = true)]
    audio_offset_ms: i32,
    /// With `--audio both`, keep the two on separate tracks instead of mixing them.
    #[arg(long)]
    separate_tracks: bool,
    /// Use the software encoder even if a GPU encoder exists.
    #[arg(long)]
    software: bool,
    /// Record only one program's sound instead of everything you hear: its name (like
    /// `spotify`) or process id. See `snapeye audio-apps`.
    #[arg(long, value_name = "NAME|PID", conflicts_with = "audio")]
    audio_app: Option<String>,
    /// Live captions: listen to the sound being recorded with a local recogniser (Vosk) and write
    /// `.srt` and `.vtt` files beside the video. Needs the Vosk library and a speech model, named
    /// with `--captions-lib` and `--captions-model` or the `SNAPEYE_VOSK_LIB` and
    /// `SNAPEYE_VOSK_MODEL` environment variables. Speech is recognised on this computer; no sound
    /// or text is sent anywhere for captions.
    #[arg(long)]
    captions: bool,
    /// The Vosk library (`libvosk.dll`).
    #[arg(long, requires = "captions")]
    captions_lib: Option<PathBuf>,
    /// The unpacked Vosk speech model folder.
    #[arg(long, requires = "captions")]
    captions_model: Option<PathBuf>,
    /// Keep the caption showing now in this text file, for an overlay to show.
    #[arg(long, requires = "captions")]
    captions_live_file: Option<PathBuf>,
    /// Record the way that costs a running game the least: GPU encoder, one fixed frame rate,
    /// no mouse pointer or webcam, one audio track, low priority. Prints what it measured.
    #[arg(long)]
    game_mode: bool,
    /// Where to write the video. Default: the Desktop.
    #[arg(short, long)]
    output: Option<PathBuf>,
}

#[derive(Args)]
struct ReplayArgs {
    /// Keep this many seconds.
    #[arg(long, default_value_t = snapeye_core::replay::DEFAULT_SECONDS)]
    keep: u32,
    /// Run for this many seconds, save once at the end and quit. Default: keep running; press
    /// Enter to save, `q` then Enter to quit.
    #[arg(long = "for", value_name = "SECONDS", conflicts_with = "save_at")]
    run_for: Option<f64>,
    /// Save at these times (seconds after starting, like `8,14`), then quit after the last. The
    /// files are numbered. Shows that recording carries on after a save.
    #[arg(long, value_delimiter = ',', value_name = "SECONDS")]
    save_at: Vec<f64>,
    /// Keep one display by number (see `snapeye list`). Default: the main display.
    #[arg(long)]
    display: Option<u32>,
    /// Frames per second.
    #[arg(long, default_value_t = 60)]
    fps: u32,
    /// What to keep the sound of: everything you hear, your microphone, both, or nothing.
    #[arg(long, value_enum)]
    audio: Option<AudioKind>,
    /// Keep only one program's sound: its name or process id.
    #[arg(long, value_name = "NAME|PID", conflicts_with = "audio")]
    audio_app: Option<String>,
    /// Leave the mouse pointer out of the video.
    #[arg(long)]
    no_cursor: bool,
    /// With `--audio both`, keep the two on separate tracks instead of mixing them.
    #[arg(long)]
    separate_tracks: bool,
    /// Use the software encoder even if a GPU encoder exists.
    #[arg(long)]
    software: bool,
    /// Low-overhead set-up for running next to a game (see `record --game-mode`).
    #[arg(long)]
    game_mode: bool,
    /// Where to write the video (or, when saving more than once, the folder). Default: the Desktop.
    #[arg(short, long)]
    output: Option<PathBuf>,
}

#[derive(Args)]
struct PickArgs {
    /// Start in window mode instead of region mode.
    #[arg(long)]
    window: bool,
}

#[derive(Args)]
struct SelftestArgs {
    /// Fail unless exactly this many displays are in HDR mode.
    #[arg(long)]
    expect_hdr: Option<usize>,
    /// Fail unless this many displays are present.
    #[arg(long)]
    expect_displays: Option<usize>,
    /// Fail unless every display is at this scale (100, 125, 150...).
    #[arg(long)]
    expect_scale: Option<u32>,
    /// Fail unless the displays have these scales, in `snapeye list` order (like 150,100).
    #[arg(long, value_delimiter = ',')]
    expect_scales: Vec<u32>,
    /// Fail unless a display sits left of or above the primary.
    #[arg(long)]
    expect_negative_origin: bool,
    /// Also save each display's capture into this folder.
    #[arg(long)]
    save: Option<PathBuf>,
}

#[derive(Args)]
struct ShotArgs {
    /// Capture what one eye of a SteamVR headset sees, lens-corrected: `left`, `right` or `both`
    /// (two pictures). SteamVR must be running.
    #[arg(long, conflicts_with_all = ["display", "window", "region", "pick"])]
    vr: Option<VrSelection>,
    /// Capture one display by number (see `snapeye list`). Default: every display.
    #[arg(long, conflicts_with_all = ["window", "region"])]
    display: Option<u32>,
    /// Capture a window by id (see `snapeye list`), or `active` for the focused one.
    #[arg(long, conflicts_with = "region")]
    window: Option<String>,
    /// Capture a rectangle of the desktop: x,y,width,height.
    #[arg(long)]
    region: Option<Rect>,
    /// Choose on screen instead: `region` to drag an area, `window` to click a window.
    #[arg(long, value_enum, conflicts_with_all = ["display", "window", "region"])]
    pick: Option<PickKind>,
    /// Where to put it. Default: the Desktop.
    #[arg(long, value_enum)]
    to: Option<Dest>,
    /// Folder to save into (implies --to folder).
    #[arg(long, conflicts_with = "output")]
    folder: Option<PathBuf>,
    /// Write to exactly this file instead (format from the extension).
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Image format when saving with a generated name.
    #[arg(long, value_enum)]
    format: Option<Format>,
}

#[derive(Clone, Copy, ValueEnum)]
enum CornerArg {
    Tl,
    Tr,
    Bl,
    Br,
}

#[derive(Clone, Copy, ValueEnum)]
enum AudioKind {
    None,
    System,
    Mic,
    Both,
}

#[derive(Clone, Copy, ValueEnum)]
enum PickKind {
    Region,
    Window,
}

#[derive(Clone, Copy, ValueEnum)]
enum Dest {
    Desktop,
    Clipboard,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Png,
    Jpg,
    Webp,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command.unwrap_or(Command::Doctor) {
        Command::Doctor => doctor(),
        Command::List => list(),
        Command::Shot(a) => shot(a),
        Command::Record(a) => record(a),
        Command::Replay(a) => replay(a),
        Command::AudioApps => audio_apps(),
        Command::Cameras => cameras(),
        Command::Pick(a) => pick(a),
        Command::Daemon => daemon(),
        Command::Trim(a) => trim_cmd::trim(a),
        Command::Selftest(a) => run_selftest(a),
        Command::Settings => {
            println!("{:#?}", Settings::default());
            Ok(())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("snapeye: {e}");
            ExitCode::FAILURE
        }
    }
}

type Res = Result<(), Box<dyn std::error::Error>>;

fn doctor() -> Res {
    let backend = snapeye_platform::default_backend();
    let c = backend.capabilities();
    println!(
        "SnapEye {} — backend: {}",
        env!("CARGO_PKG_VERSION"),
        backend.name()
    );
    for (label, on) in [
        ("screen", c.screen),
        ("window", c.window),
        ("region", c.region),
        ("video", c.video),
        ("system audio", c.system_audio),
        ("microphone", c.microphone),
        ("webcam", c.webcam),
        ("replay buffer", c.replay),
        ("one app's sound", c.app_audio),
        ("global hotkeys", c.global_hotkeys),
        ("VR headset", c.vr),
    ] {
        println!("  {label:<15}{}", if on { "yes" } else { "no" });
    }
    if c.vr {
        match backend.vr_status() {
            snapeye_core::vr::VrStatus::Ready { headset } => {
                println!("  VR now:        ready ({headset})")
            }
            snapeye_core::vr::VrStatus::Unavailable(why) => println!("  VR now:        {why}"),
        }
    }
    for n in c.notes {
        println!("  note: {n}");
    }
    Ok(())
}

fn list() -> Res {
    let backend = snapeye_platform::default_backend();
    println!("Displays:");
    for m in backend.monitors() {
        println!(
            "  {}  {}  {}x{} at {},{}  scale {}%{}{}",
            m.index,
            m.name,
            m.rect.width,
            m.rect.height,
            m.rect.x,
            m.rect.y,
            m.scale_percent,
            if m.primary { "  (primary)" } else { "" },
            if m.hdr {
                format!("  HDR (SDR white {} nits)", m.sdr_white_nits)
            } else {
                String::new()
            }
        );
    }
    println!(
        "Fullscreen: {}",
        match backend.fullscreen_app() {
            snapeye_core::FullscreenApp::None => "none",
            snapeye_core::FullscreenApp::Composed => "composed (capturable)",
            snapeye_core::FullscreenApp::Exclusive => "exclusive (not capturable)",
        }
    );
    println!("Windows:");
    for w in backend.windows() {
        println!(
            "  {:<12}{}  {}x{} at {},{}  {}",
            w.id,
            if w.active { "*" } else { " " },
            w.rect.width,
            w.rect.height,
            w.rect.x,
            w.rect.y,
            w.title
        );
    }
    Ok(())
}

fn resolve_target(backend: &dyn CaptureBackend, a: &ShotArgs) -> Result<CaptureTarget, String> {
    if let Some(rect) = a.region {
        return Ok(CaptureTarget::Region { rect });
    }
    if let Some(w) = &a.window {
        return window_target(backend, w);
    }
    Ok(CaptureTarget::Screen { monitor: a.display })
}

fn window_target(backend: &dyn CaptureBackend, which: &str) -> Result<CaptureTarget, String> {
    if which == "active" {
        let w = backend
            .windows()
            .into_iter()
            .find(|w| w.active)
            .ok_or("no window has focus")?;
        return Ok(CaptureTarget::Window { id: w.id });
    }
    let id = which.parse().map_err(|_| {
        format!("window must be a number from `snapeye list`, or `active`: {which:?}")
    })?;
    Ok(CaptureTarget::Window { id })
}

/// Where to put one eye's picture when a name was given: the name as is for one eye, with
/// the eye added when both are taken so the two can't overwrite each other.
fn vr_output(base: &std::path::Path, eye: Eye, both: bool) -> PathBuf {
    if both {
        eye_path(base, eye)
    } else {
        base.to_path_buf()
    }
}

fn shot_vr(a: &ShotArgs, selection: VrSelection) -> Res {
    let mut backend = snapeye_platform::default_backend();
    let eyes = selection.eyes();
    for eye in &eyes {
        let frame = backend.capture_still(&CaptureTarget::VrEye { eye: *eye })?;
        println!("captured {eye} eye {}x{}", frame.width, frame.height);
        if let Some(path) = &a.output {
            let path = vr_output(path, *eye, eyes.len() > 1);
            let format = match path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_lowercase)
                .as_deref()
            {
                Some("jpg" | "jpeg") => ImageFormat::Jpeg,
                Some("webp") => ImageFormat::Webp,
                _ => ImageFormat::Png,
            };
            std::fs::write(&path, snapeye_output::encode(&frame, format)?)?;
            println!("saved {}", path.display());
            continue;
        }
        let mut settings = Settings::default();
        if let Some(f) = a.format {
            settings.image_format = match f {
                Format::Png => ImageFormat::Png,
                Format::Jpg => ImageFormat::Jpeg,
                Format::Webp => ImageFormat::Webp,
            };
        }
        if let Some(folder) = &a.folder {
            settings.destination = Destination::Folder;
            settings.folder = Some(folder.clone());
        } else if let Some(Dest::Clipboard) = a.to {
            settings.destination = Destination::Clipboard;
        }
        match snapeye_output::deliver(&frame, &settings)? {
            Delivered::File(p) => println!("saved {}", p.display()),
            Delivered::Clipboard => println!("copied to the clipboard"),
        }
    }
    Ok(())
}

fn shot(a: ShotArgs) -> Res {
    if let Some(selection) = a.vr {
        return shot_vr(&a, selection);
    }
    let mut backend = snapeye_platform::default_backend();
    let frame = if let Some(kind) = a.pick {
        let mode = match kind {
            PickKind::Region => PickMode::Region,
            PickKind::Window => PickMode::Window,
        };
        match capture_picked(backend.as_mut(), mode)? {
            Some(f) => f,
            None => {
                println!("cancelled");
                return Ok(());
            }
        }
    } else {
        let target = resolve_target(backend.as_ref(), &a)?;
        backend.capture_still(&target)?
    };
    println!("captured {}x{}", frame.width, frame.height);

    if let Some(path) = &a.output {
        let format = match path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_lowercase)
            .as_deref()
        {
            Some("jpg" | "jpeg") => ImageFormat::Jpeg,
            Some("webp") => ImageFormat::Webp,
            _ => ImageFormat::Png,
        };
        std::fs::write(path, snapeye_output::encode(&frame, format)?)?;
        println!("saved {}", path.display());
        return Ok(());
    }

    let mut settings = Settings::default();
    if let Some(f) = a.format {
        settings.image_format = match f {
            Format::Png => ImageFormat::Png,
            Format::Jpg => ImageFormat::Jpeg,
            Format::Webp => ImageFormat::Webp,
        };
    }
    if let Some(folder) = a.folder {
        settings.destination = Destination::Folder;
        settings.folder = Some(folder);
    } else if let Some(Dest::Clipboard) = a.to {
        settings.destination = Destination::Clipboard;
    }
    match snapeye_output::deliver(&frame, &settings)? {
        Delivered::File(p) => println!("saved {}", p.display()),
        Delivered::Clipboard => println!("copied to the clipboard"),
    }
    Ok(())
}

/// Show the picker and capture what was chosen. A region is cut from the frozen
/// desktop the user was looking at; a window is captured fresh. `None` if cancelled.
fn capture_picked(
    backend: &mut dyn CaptureBackend,
    mode: PickMode,
) -> Result<Option<Frame>, Box<dyn std::error::Error>> {
    let outcome = backend.pick(mode)?;
    Ok(match outcome.picked {
        Picked::Cancelled => None,
        Picked::Region(rect) => Some(compose(&outcome.frozen, rect)?),
        Picked::Window(id) => Some(backend.capture_still(&CaptureTarget::Window { id })?),
    })
}

type SharedRecording = Arc<Mutex<Option<Box<dyn snapeye_core::recording::Recording>>>>;

/// Stop and finish whatever recording is in `shared`, once, and say what was saved.
fn finish_shared(shared: &SharedRecording) {
    let taken = shared.lock().ok().and_then(|mut g| g.take());
    if let Some(r) = taken {
        match r.stop() {
            Ok(summary) => print_summary(&summary),
            Err(e) => eprintln!("snapeye: {e}"),
        }
    }
}

fn cameras() -> Res {
    let backend = snapeye_platform::default_backend();
    let list = backend.cameras();
    if list.is_empty() {
        println!("no cameras found (use `--webcam test` to try the overlay with a built-in test pattern)");
    }
    for c in list {
        println!("{}", c.name);
    }
    Ok(())
}

/// `<recording>-webcam.mp4` next to `<recording>.mp4`.
fn webcam_path_for(recording: &std::path::Path) -> PathBuf {
    let stem = recording
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    recording.with_file_name(format!("{stem}-webcam.mp4"))
}

fn print_summary(s: &snapeye_core::recording::RecordingSummary) {
    if let Some(w) = &s.webcam {
        println!("webcam: {w}");
    }
    if let Some(p) = &s.webcam_file {
        println!(
            "webcam file: {}{}",
            p.display(),
            if s.webcam_frames_dropped > 0 {
                format!(" ({} frames dropped)", s.webcam_frames_dropped)
            } else {
                String::new()
            }
        );
    }
    println!(
        "recorded {:.1}s, {} frames ({} skipped), {}x{} at {} fps, {}",
        s.duration.as_secs_f64(),
        s.frames,
        s.dropped,
        s.width,
        s.height,
        s.fps,
        s.encoder
    );
    for warning in &s.warnings {
        eprintln!("snapeye: {warning}");
    }
    if s.audio_tracks.is_empty() {
        println!("no audio");
    } else {
        println!(
            "audio: {} track{} ({}){}",
            s.audio_tracks.len(),
            if s.audio_tracks.len() == 1 { "" } else { "s" },
            s.audio_tracks.join(", "),
            if s.audio_silence_ms > 0 {
                format!(
                    ", {} ms of silence added to keep in time",
                    s.audio_silence_ms
                )
            } else {
                String::new()
            }
        );
    }
    println!("saved {}", s.path.display());
}

fn record(a: RecordArgs) -> Res {
    use snapeye_core::recording::RecordOptions;
    let mut backend = snapeye_platform::default_backend();
    let eyes: Vec<Eye> = a.vr.map(|v| v.eyes()).unwrap_or_default();
    let target = if let Some(eye) = eyes.first() {
        CaptureTarget::VrEye { eye: *eye }
    } else if a.pick {
        let outcome = backend.pick(PickMode::Region)?;
        match outcome.picked {
            Picked::Region(rect) => CaptureTarget::Region { rect },
            _ => {
                println!("cancelled");
                return Ok(());
            }
        }
    } else if let Some(rect) = a.region {
        CaptureTarget::Region { rect }
    } else if let Some(w) = &a.window {
        window_target(backend.as_ref(), w)?
    } else {
        CaptureTarget::Screen { monitor: a.display }
    };
    let path = match &a.output {
        Some(p) => p.clone(),
        None => snapeye_output::new_file_path(&Settings::default(), "mp4")?,
    };
    let options = RecordOptions {
        fps: a.fps,
        show_cursor: !a.no_cursor,
        hardware_encode: !a.software,
        audio_app: a
            .audio_app
            .as_deref()
            .and_then(snapeye_core::recording::AudioApp::parse),
        system_audio: a.audio_app.is_none()
            && matches!(
                a.audio.unwrap_or(AudioKind::System),
                AudioKind::System | AudioKind::Both
            ),
        microphone: matches!(a.audio, Some(AudioKind::Mic | AudioKind::Both)),
        // Only an explicit --audio is strict about the device being there.
        audio_optional: a.audio.is_none(),
        separate_tracks: a.separate_tracks,
        audio_offset_ms: a.audio_offset_ms,
        clean_microphone: a.clean_mic,
        webcam: a
            .webcam
            .as_deref()
            .map(|name| snapeye_core::camera::WebcamOptions {
                camera: snapeye_core::camera::CameraChoice::parse(name),
                corner: match a.webcam_corner {
                    CornerArg::Tl => snapeye_core::settings::Corner::TopLeft,
                    CornerArg::Tr => snapeye_core::settings::Corner::TopRight,
                    CornerArg::Bl => snapeye_core::settings::Corner::BottomLeft,
                    CornerArg::Br => snapeye_core::settings::Corner::BottomRight,
                },
                size_fraction: a.webcam_size,
                mirror: a.webcam_mirror,
                separate_file: a.webcam_file.as_ref().map(|f| {
                    if f.is_empty() {
                        webcam_path_for(&path)
                    } else {
                        PathBuf::from(f)
                    }
                }),
            }),
        ..Default::default()
    };
    let mut options = options;
    let captions = if a.captions {
        let made = match (&a.captions_lib, &a.captions_model) {
            (Some(lib), Some(model)) => snapeye_captions::LiveCaptions::from_vosk(lib, model),
            _ => snapeye_captions::LiveCaptions::from_env(),
        };
        let c = made.map_err(|e| {
            format!("live captions need the Vosk library and a speech model ({e}); see --help")
        })?;
        options.audio_tap = Some(c.tap());
        Some(c)
    } else {
        None
    };
    if a.game_mode {
        snapeye_core::game::apply(
            &mut options,
            &snapeye_core::game::GameModeSettings {
                enabled: true,
                fps: a.fps,
            },
        );
        println!(
            "game mode: GPU encoder first, {} fps, no pointer or webcam, low priority",
            options.fps
        );
    }
    // Both eyes: one file each, started together; the first is stopped if the second won't start.
    let mut recordings = Vec::new();
    if eyes.len() > 1 {
        for eye in &eyes {
            let file = eye_path(&path, *eye);
            match backend.start_recording(&CaptureTarget::VrEye { eye: *eye }, &file, &options) {
                Ok(r) => {
                    println!("recording the {eye} eye to {} ...", file.display());
                    recordings.push(r);
                }
                Err(e) => {
                    for r in recordings {
                        let _ = r.stop();
                    }
                    return Err(e.into());
                }
            }
        }
    } else {
        recordings.push(backend.start_recording(&target, &path, &options)?);
        println!("recording to {} ...", path.display());
    }
    let shared: Vec<SharedRecording> = recordings
        .into_iter()
        .map(|r| Arc::new(Mutex::new(Some(r))))
        .collect();
    // The caption showing now, for an overlay to read.
    let live_stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    if let (Some(c), Some(file)) = (&captions, &a.captions_live_file) {
        let (c, file, stop) = (c.clone(), file.clone(), live_stop.clone());
        let started = std::time::Instant::now();
        std::thread::spawn(move || {
            while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                let now_us = started.elapsed().as_micros() as u64;
                let _ = std::fs::write(&file, c.current_text(now_us));
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        });
    }
    // Ctrl+C finishes the file instead of leaving an unplayable one.
    let for_handler = shared.clone();
    snapeye_platform::on_interrupt(Box::new(move || {
        for s in &for_handler {
            finish_shared(s);
        }
        std::process::exit(0);
    }));
    match a.seconds {
        Some(s) => std::thread::sleep(std::time::Duration::from_secs_f64(s.max(0.0))),
        None => {
            println!("press Enter to stop (or Ctrl+C)");
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
        }
    }
    // What the recording cost, measured before stopping so the stop itself is not counted.
    let cost = shared.first().and_then(|s| {
        s.lock()
            .ok()
            .and_then(|g| g.as_ref().and_then(|r| r.overhead()))
    });
    for s in &shared {
        finish_shared(s);
    }
    live_stop.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Some(c) = &captions {
        match c.finish(&path) {
            Ok((srt, vtt, n)) => println!(
                "captions: {n} caption(s), saved {} and {}",
                srt.display(),
                vtt.display()
            ),
            Err(e) => eprintln!("snapeye: could not save the captions: {e}"),
        }
    }
    if let Some(o) = cost {
        println!("overhead: {}", o.line());
    }
    Ok(())
}

fn audio_apps() -> Res {
    let backend = snapeye_platform::default_backend();
    let apps = backend.audio_apps();
    if apps.is_empty() {
        println!("no programs found (or this system can't record one program's sound)");
    }
    for a in apps {
        println!(
            "  {:<8}{:<28}{}",
            a.pid,
            a.name,
            if a.playing { "playing" } else { "" }
        );
    }
    Ok(())
}

fn replay(a: ReplayArgs) -> Res {
    use snapeye_core::recording::{AudioApp, RecordOptions};
    let mut backend = snapeye_platform::default_backend();
    let mut options = RecordOptions {
        fps: a.fps,
        show_cursor: !a.no_cursor,
        hardware_encode: !a.software,
        audio_app: a.audio_app.as_deref().and_then(AudioApp::parse),
        system_audio: a.audio_app.is_none()
            && matches!(
                a.audio.unwrap_or(AudioKind::System),
                AudioKind::System | AudioKind::Both
            ),
        microphone: matches!(a.audio, Some(AudioKind::Mic | AudioKind::Both)),
        audio_optional: a.audio.is_none() && a.audio_app.is_none(),
        separate_tracks: a.separate_tracks,
        ..Default::default()
    };
    if a.game_mode {
        snapeye_core::game::apply(
            &mut options,
            &snapeye_core::game::GameModeSettings {
                enabled: true,
                fps: a.fps,
            },
        );
    }
    let target = CaptureTarget::Screen { monitor: a.display };
    let buffer = backend.start_replay(&target, &options, a.keep)?;
    println!("replay buffer running: keeping the last {} seconds", a.keep);
    let save = |to: Option<&PathBuf>, number: Option<usize>| -> Res {
        let path = match to {
            Some(p) if p.extension().is_some() => match number {
                // Several saves in one run: name-1.mp4, name-2.mp4
                Some(i) => {
                    let stem = p
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    p.with_file_name(format!("{stem}-{i}.mp4"))
                }
                None => p.clone(),
            },
            Some(dir) => {
                let s = Settings {
                    folder: Some(dir.clone()),
                    destination: Destination::Folder,
                    ..Settings::default()
                };
                snapeye_output::new_file_path(&s, "mp4")?
            }
            None => snapeye_output::new_file_path(&Settings::default(), "mp4")?,
        };
        let s = buffer.save(&path, None)?;
        println!(
            "replay: {:.1}s, {}x{} at {} fps, {} pieces, audio {}",
            s.duration.as_secs_f64(),
            s.width,
            s.height,
            s.fps,
            s.segments,
            if s.audio_tracks.is_empty() {
                "none".to_owned()
            } else {
                s.audio_tracks.join(", ")
            }
        );
        for w in &s.warnings {
            eprintln!("snapeye: {w}");
        }
        println!("saved {}", s.path.display());
        Ok(())
    };
    let times: Vec<f64> = if a.save_at.is_empty() {
        a.run_for.into_iter().collect()
    } else {
        a.save_at.clone()
    };
    if !times.is_empty() {
        let started = std::time::Instant::now();
        for (i, t) in times.iter().enumerate() {
            let due = std::time::Duration::from_secs_f64(t.max(0.0));
            std::thread::sleep(due.saturating_sub(started.elapsed()));
            println!("buffered {:.1}s", buffer.buffered().as_secs_f64());
            save(a.output.as_ref(), (times.len() > 1).then_some(i + 1))?;
        }
    } else {
        {
            println!("press Enter to save the replay, q then Enter to quit");
            loop {
                let mut line = String::new();
                if std::io::stdin().read_line(&mut line).unwrap_or(0) == 0 || line.trim() == "q" {
                    break;
                }
                if let Err(e) = save(a.output.as_ref(), None) {
                    eprintln!("snapeye: {e}");
                }
            }
        }
    }
    buffer.stop();
    Ok(())
}

fn pick(a: PickArgs) -> Res {
    let mut backend = snapeye_platform::default_backend();
    let mode = if a.window {
        PickMode::Window
    } else {
        PickMode::Region
    };
    match backend.pick(mode)?.picked {
        Picked::Cancelled => println!("cancelled"),
        Picked::Region(r) => println!("region {r}"),
        Picked::Window(id) => {
            let title = backend
                .windows()
                .into_iter()
                .find(|w| w.id == id)
                .map(|w| w.title)
                .unwrap_or_default();
            println!("window {id} {title}");
        }
    }
    Ok(())
}

fn run_selftest(a: SelftestArgs) -> Res {
    let mut backend = snapeye_platform::default_backend();
    let checks = selftest::run(
        backend.as_mut(),
        selftest::Expect {
            monitors: a.expect_displays,
            scale_percent: a.expect_scale,
            scales: a.expect_scales,
            negative_origin: a.expect_negative_origin,
            hdr: a.expect_hdr,
        },
    );
    let mut failed = 0;
    for c in &checks {
        println!(
            "{}  {}: {}",
            if c.ok { "ok  " } else { "FAIL" },
            c.name,
            c.detail
        );
        failed += usize::from(!c.ok);
    }
    if let Some(dir) = a.save {
        std::fs::create_dir_all(&dir)?;
        for m in backend.monitors() {
            if let Ok(f) = backend.capture_still(&CaptureTarget::Screen {
                monitor: Some(m.index),
            }) {
                let bytes = snapeye_output::encode(&f, ImageFormat::Png)?;
                std::fs::write(dir.join(format!("display-{}.png", m.index)), bytes)?;
            }
        }
        if let Ok(f) = backend.capture_still(&CaptureTarget::Screen { monitor: None }) {
            std::fs::write(
                dir.join("all-displays.png"),
                snapeye_output::encode(&f, ImageFormat::Png)?,
            )?;
        }
    }
    if failed > 0 {
        return Err(format!("{failed} of {} checks failed", checks.len()).into());
    }
    println!("all {} checks passed", checks.len());
    Ok(())
}

fn daemon() -> Res {
    const SCREEN: u32 = 1;
    const REGION: u32 = 2;
    const WINDOW: u32 = 3;
    const RECORD: u32 = 4;
    let settings = Settings::default();
    let hk = &settings.hotkeys;
    let listener = snapeye_platform::listen_hotkeys(&[
        (SCREEN, hk.screen.clone()),
        (REGION, hk.region.clone()),
        (WINDOW, hk.window.clone()),
        (RECORD, hk.record.clone()),
    ])?;
    println!(
        "SnapEye is listening. {} screen, {} drag an area, {} pick a window. Ctrl+C to quit.",
        hk.screen, hk.region, hk.window
    );
    println!(
        "{} starts and stops a recording of the main display.",
        hk.record
    );
    let mut backend = snapeye_platform::default_backend();
    let recording: SharedRecording = Arc::new(Mutex::new(None));
    let for_handler = recording.clone();
    snapeye_platform::on_interrupt(Box::new(move || {
        finish_shared(&for_handler);
        std::process::exit(0);
    }));
    while let Some(id) = listener.next() {
        let frame = match id {
            SCREEN => backend
                .capture_still(&CaptureTarget::Screen { monitor: None })
                .map(Some)
                .map_err(|e| e.to_string()),
            REGION => capture_picked(backend.as_mut(), PickMode::Region).map_err(|e| e.to_string()),
            WINDOW => capture_picked(backend.as_mut(), PickMode::Window).map_err(|e| e.to_string()),
            RECORD => {
                let running = recording.lock().ok().is_some_and(|g| g.is_some());
                match running {
                    true => finish_shared(&recording),
                    false => {
                        let started = snapeye_output::new_file_path(&settings, "mp4")
                            .map_err(|e| e.to_string())
                            .and_then(|p| {
                                let opts = snapeye_core::recording::RecordOptions {
                                    fps: settings.video.fps,
                                    show_cursor: settings.video.show_cursor,
                                    hardware_encode: settings.video.hardware_encode,
                                    system_audio: settings.video.audio.system_audio,
                                    microphone: settings.video.audio.microphone,
                                    audio_optional: true,
                                    ..Default::default()
                                };
                                backend
                                    .start_recording(
                                        &CaptureTarget::Screen { monitor: None },
                                        &p,
                                        &opts,
                                    )
                                    .map(|r| (r, p))
                                    .map_err(|e| e.to_string())
                            });
                        match started {
                            Ok((r, p)) => {
                                println!(
                                    "recording to {} (press the shortcut again to stop)",
                                    p.display()
                                );
                                if let Ok(mut g) = recording.lock() {
                                    *g = Some(r);
                                }
                            }
                            Err(e) => eprintln!("snapeye: {e}"),
                        }
                    }
                }
                continue;
            }
            _ => continue,
        };
        match frame {
            Ok(Some(f)) => match snapeye_output::deliver(&f, &settings) {
                Ok(Delivered::File(p)) => println!("saved {}", p.display()),
                Ok(Delivered::Clipboard) => println!("copied to the clipboard"),
                Err(e) => eprintln!("snapeye: {e}"),
            },
            Ok(None) => println!("cancelled"),
            Err(e) => eprintln!("snapeye: {e}"),
        }
    }
    Ok(())
}
