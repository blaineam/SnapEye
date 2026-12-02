use clap::{Args, Parser, Subcommand, ValueEnum};
use snapeye_core::{
    frame_ops::compose,
    settings::{Destination, ImageFormat},
    CaptureBackend, CaptureTarget, Frame, PickMode, Picked, Rect, Settings,
};
use snapeye_output::Delivered;
mod selftest;

use std::{path::PathBuf, process::ExitCode};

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
    /// Show the on-screen picker and print what was chosen (drag a region, or Space then click a window).
    Pick(PickArgs),
    /// Run in the background and take screenshots from the global hotkeys.
    Daemon,
    /// Check that capture is geometrically right on this machine's displays.
    Selftest(SelftestArgs),
    /// Print the default settings.
    Settings,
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
        Command::Pick(a) => pick(a),
        Command::Daemon => daemon(),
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
        ("global hotkeys", c.global_hotkeys),
    ] {
        println!("  {label:<15}{}", if on { "yes" } else { "no" });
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

fn shot(a: ShotArgs) -> Res {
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
    println!("({} record needs video, which isn't built yet.)", hk.record);
    let mut backend = snapeye_platform::default_backend();
    while let Some(id) = listener.next() {
        let frame = match id {
            SCREEN => backend
                .capture_still(&CaptureTarget::Screen { monitor: None })
                .map(Some)
                .map_err(|e| e.to_string()),
            REGION => capture_picked(backend.as_mut(), PickMode::Region).map_err(|e| e.to_string()),
            WINDOW => capture_picked(backend.as_mut(), PickMode::Window).map_err(|e| e.to_string()),
            RECORD => {
                eprintln!("snapeye: recording isn't built yet");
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
