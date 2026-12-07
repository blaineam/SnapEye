//! The presentation surface: the slides, lyrics and reference text of `design/STUDIO-UI.md`
//! "Presentation presses" on the real engine. It owns the project library and the playlist, builds
//! the `Show` from them and installs it into the shared [`PilotHost`], so the autopilot
//! (`PilotSurface`) and the screens step the very same show.
//!
//! State: one item `{"kind":"presentation", ...}`. Ids stay internal; every playlist item carries
//! `kind` and `kindLabel` (see `studio_slides::kind_label`), and stage roles `role` and `roleLabel`.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use serde_json::{json, Value};
use studio_core::time::Micros;
use studio_core::ui::{PressError, StateView, Surface};
use studio_pilot::host::PilotHost;
use studio_pilot::Mode;
use studio_slides::output::{Feed, OutputHub, PresentationOutput, StageLayout, StageRole};
use studio_slides::project::{Library, UserBible};
use studio_slides::show::{Action, Event, Layers, Show};
use studio_slides::*;

fn refuse(m: impl Into<String>) -> PressError {
    PressError::Refused(m.into())
}

/// A look as the page edits it: a name, a font family hint, a background and a text colour.
#[derive(Clone, Debug)]
struct UiLook {
    id: String,
    name: String,
    font: String,
    bg: String,
    color: String,
}

impl UiLook {
    fn to_look(&self) -> Look {
        let mut l = Look::plain(&self.name);
        if let Some(c) = Color::parse_hex(&self.bg) {
            l.background = Background::Solid { color: c };
        }
        if let Some(c) = Color::parse_hex(&self.color) {
            l.text_color = c;
        }
        l
    }
}

#[derive(Clone, Debug)]
struct Item {
    id: String,
    item: PlaylistItem,
    name: String,
}

/// Makes the real output when an operator turns it on (a native screen, an NDI sender, a Cast
/// device). Shells register these for what only they can reach.
pub type OutputMaker = Box<dyn FnMut() -> Result<Box<dyn PresentationOutput>, String> + Send>;

/// A screen a shell registered for the whole process (see [`register_screen`]).
struct Screen {
    id: String,
    name: String,
    kind: String,
    content: String,
    maker: Arc<Mutex<OutputMaker>>,
}

static SCREENS: Mutex<Vec<Screen>> = Mutex::new(Vec::new());

/// A shell registers a screen it can reach (an external display, a window on another monitor, an NDI
/// or Cast sink of its own). The page lists it under `name`; turning it on calls `maker`, which returns
/// the output (see [`PresentationOutput`]); turning it off drops that output. Safe to call before or
/// after the host starts, from any thread; replacing an `id` replaces the registration.
pub fn register_screen(id: &str, name: &str, kind: &str, content: &str, maker: OutputMaker) {
    if let Ok(mut s) = SCREENS.lock() {
        s.retain(|x| x.id != id);
        s.push(Screen {
            id: id.into(),
            name: name.into(),
            kind: kind.into(),
            content: content.into(),
            maker: Arc::new(Mutex::new(maker)),
        });
    }
}

/// A screen went away (the display was unplugged, the window closed).
pub fn unregister_screen(id: &str) {
    if let Ok(mut s) = SCREENS.lock() {
        s.retain(|x| x.id != id);
    }
}

/// What the page lists for an output.
pub struct OutputSpec {
    pub id: String,
    pub name: String,
    /// `display`, `browser`, `ndi`, `cast` or `airplay`.
    pub kind: String,
    pub address: Option<String>,
    /// Shown instead of a switch when the output cannot be used here.
    pub unavailable: Option<String>,
}

struct OutputSlot {
    spec: OutputSpec,
    on: bool,
    content: String,
    role: Option<String>,
    identify: bool,
    error: Option<String>,
    maker: Option<OutputMaker>,
    cast: Option<studio_slides_out::cast::CastDevice>,
    note: Option<String>,
    /// Came from [`register_screen`].
    global: bool,
}

/// The newest picture of the program layer, shared between the hub's output and the compositor source.
#[derive(Default)]
struct ProgramSlot {
    version: u64,
    frame: Option<studio_slides::Frame>,
    size: (u32, u32),
}

type SharedProgram = Arc<Mutex<ProgramSlot>>;

struct ProgramOutput(SharedProgram);

impl PresentationOutput for ProgramOutput {
    fn label(&self) -> String {
        "Program layer".into()
    }
    fn size(&self) -> (u32, u32) {
        self.0.lock().map_or((1280, 720), |s| s.size)
    }
    fn present(
        &mut self,
        frame: &studio_slides::Frame,
        _seq: u64,
    ) -> Result<(), studio_slides::output::OutputError> {
        if let Ok(mut s) = self.0.lock() {
            s.version += 1;
            s.frame = Some(frame.clone());
        }
        Ok(())
    }
}

/// The presentation as a compositor source (`SourceKind::PresentationOverlay`): lyrics over camera
/// (mode `lower`, transparent), the whole slide (`full`) or a slide a luma key sits over (`luma`).
pub struct ProgramSource {
    slot: SharedProgram,
    seen: u64,
}

impl studio_video::sources::VideoSource for ProgramSource {
    fn poll(&mut self, now: Micros) -> Option<studio_video::frame::Frame> {
        let s = self.slot.lock().ok()?;
        if s.version == self.seen {
            return None;
        }
        self.seen = s.version;
        let f = s.frame.as_ref()?;
        Some(studio_video::frame::Frame::new(
            f.width,
            f.height,
            f.rgba.clone(),
            now,
        ))
    }
    fn size(&self) -> Option<(u32, u32)> {
        self.slot.lock().ok().map(|s| s.size)
    }
    fn describe(&self) -> String {
        "Presentation".into()
    }
}

/// NDI sends a steady stream: the slide is sent again every 100 ms between changes.
struct SharedNdi(Arc<Mutex<studio_slides_out::ndi::NdiOutput>>);

impl PresentationOutput for SharedNdi {
    fn label(&self) -> String {
        self.0.lock().map_or_else(|_| "NDI".into(), |n| n.label())
    }
    fn size(&self) -> (u32, u32) {
        self.0.lock().map_or((1920, 1080), |n| n.size())
    }
    fn present(
        &mut self,
        frame: &studio_slides::Frame,
        seq: u64,
    ) -> Result<(), studio_slides::output::OutputError> {
        match self.0.lock() {
            Ok(mut n) => n.present(frame, seq),
            Err(_) => Err(studio_slides::output::OutputError::Closed),
        }
    }
}

fn make_ndi() -> Result<Box<dyn PresentationOutput>, String> {
    let rt = studio_io::ndi::NdiRuntime::load().map_err(|e| {
        format!("NDI is not available: {e}. Install the NDI runtime from ndi.video (free) and try again.")
    })?;
    let out = studio_slides_out::ndi::NdiOutput::new(&rt, "SnapEye Slides", (1920, 1080))
        .map_err(|e| format!("NDI could not start: {e}"))?;
    let shared = Arc::new(Mutex::new(out));
    let weak = Arc::downgrade(&shared);
    std::thread::spawn(move || {
        while let Some(n) = weak.upgrade() {
            if let Ok(mut n) = n.lock() {
                let _ = n.keepalive();
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    });
    Ok(Box::new(SharedNdi(shared)))
}

/// The outputs and stage layouts, shared by the surface and the engine's tick.
pub struct Outputs {
    hub: OutputHub,
    slots: Vec<OutputSlot>,
    stage: StageLayout,
    roles: Vec<(StageRole, StageLayout)>,
    browser: Option<studio_slides_out::browser::BrowserServer>,
    /// The pictures a Chromecast fetches over the network.
    cast_pictures: Option<studio_slides_out::browser::BrowserServer>,
    lan: String,
    /// Minutes east of UTC, sent by the page (it knows the time zone) for the stage clock.
    utc_offset_min: i64,
    program_on: bool,
    program_mode: String,
    program: SharedProgram,
    program_sources: std::collections::HashSet<String>,
}

impl Outputs {
    fn new() -> Self {
        let mut o = Outputs {
            hub: OutputHub::default(),
            slots: vec![],
            stage: StageLayout::default(),
            roles: [
                StageRole::WorshipLeader,
                StageRole::Preacher,
                StageRole::Band,
                StageRole::Tech,
            ]
            .into_iter()
            .map(|r| (r, StageLayout::for_role(r)))
            .collect(),
            browser: None,
            cast_pictures: None,
            lan: lan_address(),
            utc_offset_min: 0,
            program_on: false,
            program_mode: "lower".into(),
            program: Arc::new(Mutex::new(ProgramSlot {
                size: (1280, 720),
                ..Default::default()
            })),
            program_sources: Default::default(),
        };
        for (id, name, content) in [
            (
                "browser-slides",
                "Browser: slides (this computer)",
                "slides",
            ),
            ("browser-stage", "Browser: presenter view", "stage"),
        ] {
            o.slots.push(OutputSlot {
                spec: OutputSpec {
                    id: id.into(),
                    name: name.into(),
                    kind: "browser".into(),
                    address: None,
                    unavailable: None,
                },
                on: false,
                content: content.into(),
                role: None,
                identify: false,
                error: None,
                maker: None,
                cast: None,
                note: None,
                global: false,
            });
        }
        if let studio_slides_out::airplay::Availability::Unavailable { reason } =
            studio_slides_out::airplay::availability()
        {
            o.slots.push(OutputSlot {
                spec: OutputSpec {
                    id: "airplay".into(),
                    name: "AirPlay".into(),
                    kind: "airplay".into(),
                    address: None,
                    unavailable: Some(format!(
                        "{reason} {}",
                        studio_slides_out::airplay::ALTERNATIVES
                    )),
                },
                on: false,
                content: "slides".into(),
                role: None,
                identify: false,
                error: None,
                maker: None,
                cast: None,
                note: None,
                global: false,
            });
        }
        // Phones and tablets cannot load the NDI runtime, so there is no NDI output to offer.
        if studio_io::ndi::available() {
            o.slots.push(OutputSlot {
                spec: OutputSpec {
                    id: "ndi".into(),
                    name: "NDI: SnapEye Slides".into(),
                    kind: "ndi".into(),
                    address: None,
                    unavailable: None,
                },
                on: false,
                content: "slides".into(),
                role: None,
                identify: false,
                error: None,
                maker: Some(Box::new(make_ndi)),
                cast: None,
                note: None,
                global: false,
            });
        }
        o
    }

    fn feed_for(&self, content: &str, role: &Option<String>) -> Feed {
        match content {
            "stage" => Feed::Stage(
                role.as_deref()
                    .and_then(role_of)
                    .and_then(|r| self.roles.iter().find(|(x, _)| *x == r))
                    .map_or_else(|| self.stage.clone(), |(_, l)| l.clone()),
            ),
            "key" => Feed::Key,
            _ => Feed::Main,
        }
    }

    fn make(&mut self, at: usize) -> Result<Box<dyn PresentationOutput>, String> {
        if let Some(m) = self.slots[at].maker.as_mut() {
            return m();
        }
        if self.slots[at].spec.kind == "browser" {
            if self.browser.is_none() {
                let s = studio_slides_out::browser::BrowserServer::start(
                    0,
                    &studio_slides_out::browser::new_token(),
                )
                .map_err(|e| format!("The browser output could not start: {e}"))?;
                self.browser = Some(s);
            }
            let view = if self.slots[at].content == "stage" {
                "stage"
            } else {
                "slides"
            };
            let s = self.browser.as_ref().expect("started");
            self.slots[at].spec.address = Some(s.url("127.0.0.1", view));
            return Ok(Box::new(s.output(view, (1280, 720))));
        }
        if let Some(dev) = self.slots[at].cast.clone() {
            return self.make_cast(at, &dev);
        }
        Err("This output is not available on this computer".into())
    }

    fn make_cast(
        &mut self,
        at: usize,
        dev: &studio_slides_out::cast::CastDevice,
    ) -> Result<Box<dyn PresentationOutput>, String> {
        use studio_slides_out::{cast, cast_auth};
        if self.cast_pictures.is_none() {
            let s = studio_slides_out::browser::BrowserServer::start_for_cast(
                &studio_slides_out::browser::new_token(),
            )
            .map_err(|e| format!("The picture server could not start: {e}"))?;
            self.cast_pictures = Some(s);
        }
        let tls = cast::connect_tls(
            std::net::SocketAddr::new(dev.addr, dev.port),
            std::time::Duration::from_secs(5),
        )
        .map_err(|e| format!("{} did not answer: {e}", dev.name))?;
        let (session, outcome) =
            cast_auth::open_authenticated(tls, &cast_auth::AuthConfig::default())
                .map_err(|e| format!("{} could not be used: {e}", dev.name))?;
        self.slots[at].note = Some(match outcome {
            cast_auth::AuthOutcome::Verified => "Verified Chromecast".into(),
            cast_auth::AuthOutcome::SignatureOnly => {
                "Answered like a Chromecast (maker not checked)".into()
            }
            cast_auth::AuthOutcome::NotChecked => "Not checked".into(),
            cast_auth::AuthOutcome::NoAnswer => "Did not prove it is a Chromecast".into(),
            cast_auth::AuthOutcome::Failed(why) => format!("Could not be checked: {why}"),
        });
        let s = self.cast_pictures.as_ref().expect("started");
        let key: String = dev
            .id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        let (view, next_view) = (format!("cast-{key}"), format!("cast-{key}-next"));
        let out = cast::CastOutput::start_preloading(
            &dev.name,
            session,
            s.output(&view, (1280, 720)),
            s.frame_url(&self.lan, &view),
            s.output(&next_view, (1280, 720)),
            s.frame_url(&self.lan, &next_view),
        );
        Ok(Box::new(out))
    }

    /// Put the slot's real output into the hub, or take it out.
    fn apply(&mut self, at: usize) {
        let id = self.slots[at].spec.id.clone();
        self.hub.remove(&id);
        self.slots[at].error = None;
        if !self.slots[at].on {
            return;
        }
        match self.make(at) {
            Ok(out) => {
                let feed = self.feed_for(&self.slots[at].content, &self.slots[at].role);
                self.hub.add(&id, feed, out);
            }
            Err(e) => {
                self.slots[at].on = false;
                self.slots[at].error = Some(e);
            }
        }
    }

    /// Bring the outputs in line with the screens shells registered for the process.
    fn sync_screens(&mut self) {
        let Ok(list) = SCREENS.lock() else {
            return;
        };
        let known: Vec<String> = self
            .slots
            .iter()
            .filter(|s| s.global)
            .map(|s| s.spec.id.clone())
            .collect();
        for id in known {
            if !list.iter().any(|x| x.id == id) {
                if let Some(at) = self.slots.iter().position(|s| s.spec.id == id) {
                    self.hub.remove(&id);
                    self.slots.remove(at);
                }
            }
        }
        for s in list.iter() {
            match self.slots.iter_mut().find(|x| x.spec.id == s.id) {
                Some(x) if x.global => {
                    x.spec.name = s.name.clone();
                }
                Some(_) => {}
                None => {
                    let maker = s.maker.clone();
                    self.slots.push(OutputSlot {
                        spec: OutputSpec {
                            id: s.id.clone(),
                            name: s.name.clone(),
                            kind: s.kind.clone(),
                            address: None,
                            unavailable: None,
                        },
                        on: false,
                        content: s.content.clone(),
                        role: None,
                        identify: false,
                        error: None,
                        maker: Some(Box::new(move || match maker.lock() {
                            Ok(mut m) => m(),
                            Err(_) => Err("The screen is not available".into()),
                        })),
                        cast: None,
                        note: None,
                        global: true,
                    });
                }
            }
        }
    }

    fn apply_program(&mut self) {
        self.hub.remove("program");
        if self.program_on {
            let feed = if self.program_mode == "lower" {
                Feed::Fill
            } else {
                Feed::Main
            };
            self.hub.add(
                "program",
                feed,
                Box::new(ProgramOutput(self.program.clone())),
            );
        }
    }

    fn refeed(&mut self) {
        for i in 0..self.slots.len() {
            if self.slots[i].on {
                let feed = self.feed_for(&self.slots[i].content, &self.slots[i].role);
                self.hub.set_feed(&self.slots[i].spec.id, feed);
            }
        }
    }
}

fn role_of(id: &str) -> Option<StageRole> {
    serde_json::from_value(Value::String(id.into())).ok()
}

fn role_id(r: StageRole) -> String {
    serde_json::to_value(r)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The address other devices on this network reach this computer at (no packet is sent).
fn lan_address() -> String {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("192.0.2.1:9")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "localhost".into())
}

/// Called from the engine's tick: step the show's timers and redraw every output that changed.
#[derive(Clone)]
pub struct PresentationTicker {
    host: Arc<Mutex<PilotHost>>,
    outputs: Arc<Mutex<Outputs>>,
}

impl PresentationTicker {
    /// A compositor source reading the program layer (the engine adds one per overlay source).
    pub fn program_source(&self) -> ProgramSource {
        ProgramSource {
            slot: self
                .outputs
                .lock()
                .map(|o| o.program.clone())
                .unwrap_or_default(),
            seen: 0,
        }
    }

    /// Give the compositor a source for every `PresentationOverlay` the project has, and drop the
    /// ones it lost. Called from the engine tick with the video engine.
    pub fn sync_sources(&self, video: &mut studio_video::engine::Engine) {
        let Ok(mut o) = self.outputs.lock() else {
            return;
        };
        let canvas = {
            let c = &video.studio.project().canvas;
            (c.width, c.height)
        };
        let wanted: Vec<String> = video
            .studio
            .project()
            .sources
            .iter()
            .filter(|s| matches!(s.kind, studio_core::scene::SourceKind::PresentationOverlay))
            .map(|s| s.id.clone())
            .collect();
        let gone: Vec<String> = o
            .program_sources
            .iter()
            .filter(|id| !wanted.contains(id))
            .cloned()
            .collect();
        for id in gone {
            o.program_sources.remove(&id);
            video.remove_source(&id);
        }
        for id in wanted {
            if o.program_sources.insert(id.clone()) {
                if let Ok(mut s) = o.program.lock() {
                    s.size = canvas;
                }
                video.add_source(
                    &id,
                    Box::new(ProgramSource {
                        slot: o.program.clone(),
                        seen: 0,
                    }),
                );
            }
        }
    }

    /// `now` is the show clock; the stage clock follows the wall clock in the page's time zone.
    pub fn tick(&self, now: Micros) {
        let snap = match self.host.lock() {
            Ok(mut h) => {
                h.tick(now);
                h.pilot().map(|p| p.show.snapshot())
            }
            Err(_) => None,
        };
        if let Ok(mut o) = self.outputs.lock() {
            o.sync_screens();
        }
        if let (Some(snap), Ok(mut o)) = (snap, self.outputs.lock()) {
            let utc_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as i64);
            let clock = (utc_ms + o.utc_offset_min * 60_000).rem_euclid(86_400_000);
            o.hub.publish(&snap, clock);
        }
    }
}

pub struct PresentationSurface {
    host: Arc<Mutex<PilotHost>>,
    lib: Library,
    items: Vec<Item>,
    looks: Vec<UiLook>,
    look: String,
    enabled: bool,
    seq: u32,
    /// Text the operator edited, by slide id, applied again whenever the show is rebuilt.
    edits: HashMap<String, String>,
    /// Why items could not be shown, by item id.
    skipped: HashMap<String, String>,
    import_report: Option<Value>,
    now: Micros,
    outputs: Arc<Mutex<Outputs>>,
    rehearsal: Option<Value>,
    discovery: std::net::SocketAddr,
}

impl PresentationSurface {
    pub fn new(host: Arc<Mutex<PilotHost>>) -> Self {
        PresentationSurface {
            host,
            lib: Library::default(),
            items: vec![],
            looks: vec![
                UiLook {
                    id: "look1".into(),
                    name: "Light on dark".into(),
                    font: "sans".into(),
                    bg: "#14213d".into(),
                    color: "#ffffff".into(),
                },
                UiLook {
                    id: "look2".into(),
                    name: "Dark on light".into(),
                    font: "sans".into(),
                    bg: "#f4f1ea".into(),
                    color: "#1b1b1b".into(),
                },
            ],
            look: "look1".into(),
            enabled: false,
            seq: 0,
            edits: HashMap::new(),
            skipped: HashMap::new(),
            import_report: None,
            now: 0,
            outputs: Arc::new(Mutex::new(Outputs::new())),
            rehearsal: None,
            discovery: std::net::SocketAddr::new(studio_slides_out::mdns::MDNS_ADDR.into(), 5353),
        }
    }

    /// Where Chromecast searches go (the multicast group; a test points it at a responder).
    pub fn set_discovery_target(&mut self, target: std::net::SocketAddr) {
        self.discovery = target;
    }

    /// The tick to call from the engine loop (it also ticks the shared show).
    pub fn ticker(&self) -> PresentationTicker {
        PresentationTicker {
            host: self.host.clone(),
            outputs: self.outputs.clone(),
        }
    }

    /// A shell registers an output only it can reach (a native screen, an NDI sender, a Cast device).
    pub fn register_output(&self, spec: OutputSpec, content: &str, maker: OutputMaker) {
        if let Ok(mut o) = self.outputs.lock() {
            o.slots.retain(|s| s.spec.id != spec.id);
            o.slots.push(OutputSlot {
                spec,
                on: false,
                content: content.into(),
                role: None,
                identify: false,
                error: None,
                maker: Some(maker),
                cast: None,
                note: None,
                global: false,
            });
        }
    }

    /// The project the operator has open (saved and loaded by the app).
    pub fn library(&self) -> &Library {
        &self.lib
    }

    fn next_id(&mut self, p: &str) -> String {
        self.seq += 1;
        format!("{p}{}", self.seq)
    }

    fn current_look(&self) -> Look {
        self.looks
            .iter()
            .find(|l| l.id == self.look)
            .map(UiLook::to_look)
            .unwrap_or_else(|| Look::plain("Plain"))
    }

    /// Build the show from the playlist and hand it to the shared host, keeping the live position.
    /// The show the playlist makes (with the operator's edits), and why some items cannot be shown.
    fn build_show(&self) -> (Show, HashMap<String, String>) {
        let list = Playlist {
            name: "Playlist".into(),
            items: self.items.iter().map(|i| i.item.clone()).collect(),
        };
        let (mut show, skipped) = Show::load(&self.lib, &list, &self.current_look());
        let skipped = skipped
            .iter()
            .filter_map(|(i, why)| self.items.get(*i).map(|it| (it.id.clone(), why.clone())))
            .collect();
        for i in 0..show.len() {
            let id = show.cues()[i].slide.id.clone();
            if let Some(text) = self.edits.get(&id) {
                let text = text.clone();
                show.edit_slide(i, |s| set_text(s, &text));
            }
        }
        (show, skipped)
    }

    fn rebuild(&mut self) {
        let (show, skipped) = self.build_show();
        self.skipped = skipped;
        let (mode, reference) = self.follow_mode();
        let live = self.host.lock().ok().and_then(|h| {
            h.pilot().and_then(|p| {
                p.show
                    .index()
                    .and_then(|i| p.show.cues().get(i).map(|c| c.slide.id.clone()))
            })
        });
        let mut h = match self.host.lock() {
            Ok(h) => h,
            Err(_) => return,
        };
        h.load_show(show, mode, reference.as_deref());
        drop(h);
        // a new show counts its changes from zero again: make every output draw it
        if let Ok(mut o) = self.outputs.lock() {
            o.refeed();
        }
        let Ok(mut h) = self.host.lock() else {
            return;
        };
        // stay on the same slide when the list only grew or changed behind it
        if let (Some(id), Some(p)) = (live, h.pilot_mut()) {
            if let Some(i) = p.show.cues().iter().position(|c| c.slide.id == id) {
                p.show.apply(&Action::Goto { index: i });
            }
        }
    }

    /// Songs when the playlist sings (a song, or a deck whose slides read as lyrics), otherwise a talk.
    fn follow_mode(&self) -> (Mode, Option<String>) {
        let reference = self
            .lib
            .bibles
            .iter()
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let sings = self.items.iter().any(|i| match &i.item {
            PlaylistItem::Song { .. } => true,
            PlaylistItem::Deck { deck } => self
                .lib
                .decks
                .iter()
                .find(|d| &d.id == deck)
                .is_some_and(|d| detect::detect(d).iter().any(|s| s.kind.is_song())),
            _ => false,
        });
        let mode = if sings { Mode::Songs } else { Mode::Speech };
        (mode, (!reference.is_empty()).then_some(reference))
    }

    fn with_show<R>(&self, f: impl FnOnce(&Show) -> R) -> Option<R> {
        let h = self.host.lock().ok()?;
        h.pilot().map(|p| f(&p.show))
    }

    fn act(&mut self, a: &Action) -> Result<(), PressError> {
        let events = {
            let mut h = self.host.lock().map_err(|_| refuse("The engine stopped"))?;
            if !h.loaded() {
                drop(h);
                self.rebuild();
                h = self.host.lock().map_err(|_| refuse("The engine stopped"))?;
            }
            h.apply(a).map_err(refuse)?
        };
        for e in events {
            if let Event::SongShown { song } = e {
                if let Some(s) = self.lib.songs.iter().find(|s| s.id == song).cloned() {
                    self.lib.log_usage(&s, self.now / 1_000_000);
                }
            }
        }
        Ok(())
    }

    /// Global cue index of `(item id, slide in item)`.
    fn cue_of(&self, item: &str, slide: usize) -> Option<usize> {
        let at = self.items.iter().position(|i| i.id == item)?;
        self.with_show(|s| {
            s.cues()
                .iter()
                .enumerate()
                .filter(|(_, c)| c.item_index == at)
                .nth(slide)
                .map(|(i, _)| i)
        })
        .flatten()
    }

    fn add_item(&mut self, item: PlaylistItem, name: String) -> String {
        let id = self.next_id("i");
        self.items.push(Item {
            id: id.clone(),
            item,
            name,
        });
        self.rebuild();
        id
    }

    fn import(&mut self, arg: &Value) -> Result<(), PressError> {
        let name = arg
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| refuse("Say which file to import"))?
            .to_owned();
        let low = name.to_lowercase();
        let bytes = file_bytes(arg).map_err(refuse)?;
        let title = name
            .rsplit_once('.')
            .map_or(name.as_str(), |(a, _)| a)
            .to_owned();
        if low.ends_with(".txt") || low.ends_with(".lyrics") || low.ends_with(".xml") {
            let text =
                String::from_utf8(bytes).map_err(|_| refuse("A lyrics file must be UTF-8 text"))?;
            let mut song = if low.ends_with(".xml") {
                songs::parse_openlyrics(&text).map_err(|e| refuse(e.to_string()))?
            } else {
                songs::parse_plain(&text)
            };
            if song.sections.is_empty() {
                return Err(refuse("No lyrics found in that file"));
            }
            if self.lib.songs.iter().any(|s| s.id == song.id) {
                song.id = self.next_id("song");
            }
            let (sid, title) = (song.id.clone(), song.title.clone());
            self.lib.songs.push(song);
            self.add_item(PlaylistItem::Song { song: sid }, title);
            return Ok(());
        }
        if [".pro", ".pro6", ".probundle", ".proplaylist"]
            .iter()
            .any(|e| low.ends_with(e))
        {
            return self.import_library(&name, &bytes);
        }
        let deck = if low.ends_with(".pptx") {
            import::pptx::import(Cursor::new(&bytes), &title).map_err(|e| refuse(e.to_string()))?
        } else if low.ends_with(".pdf") {
            import::flatten::pdf_to_deck(&bytes, &title, 1280).map_err(|e| refuse(e.to_string()))?
        } else {
            return Err(refuse(
                "Studio imports PowerPoint (.pptx) and PDF files. Keynote and Google Slides: export to PowerPoint or PDF first",
            ));
        };
        let mut deck = deck;
        deck.id = self.next_id("deck");
        let mut items: Vec<Value> = deck
            .report
            .iter()
            .map(|r| {
                json!({
                    "severity": match r.status {
                        ReportStatus::Preserved => "Preserved",
                        ReportStatus::Approximated => "Approximated",
                        ReportStatus::Dropped => "Dropped",
                    },
                    "area": r.area, "detail": r.detail, "source": name, "count": 1,
                })
            })
            .collect();
        for w in &deck.warnings {
            items.push(json!({"severity": "Unknown", "area": "Import", "detail": w, "source": name, "count": 1}));
        }
        let count = |s: &str| items.iter().filter(|i| i["severity"] == s).count();
        let counts = json!({"Preserved": count("Preserved"), "Approximated": count("Approximated"), "Dropped": count("Dropped"), "Unknown": count("Unknown")});
        let text = items
            .iter()
            .map(|i| {
                format!(
                    "{}: {}: {} ({})",
                    i["severity"].as_str().unwrap_or(""),
                    i["area"].as_str().unwrap_or(""),
                    i["detail"].as_str().unwrap_or(""),
                    name
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        self.import_report =
            Some(json!({"name": name, "counts": counts, "items": items, "text": text}));
        for d in &deck.slides {
            let _ = d; // slide ids are unique per deck
        }
        let deck_id = deck.id.clone();
        let label = format!("{} ({name})", deck.title);
        self.lib.decks.push(deck);
        self.add_item(PlaylistItem::Deck { deck: deck_id }, label);
        Ok(())
    }

    /// ProPresenter documents (.pro, .pro6, .probundle, .proplaylist): every presentation becomes a
    /// deck in the playlist (formatting kept), lyrics also go to the song library.
    fn import_library(&mut self, name: &str, bytes: &[u8]) -> Result<(), PressError> {
        use studio_import_propresenter as pp;
        let out = pp::import_bytes(name, bytes, &pp::ImportOptions::default())
            .map_err(|e| refuse(e.to_string()))?;
        if out.presentations.is_empty() {
            return Err(refuse("That file has no presentations in it"));
        }
        let mut rep = out.report.clone();
        let mut added = vec![];
        for p in &out.presentations {
            let mut deck = pp::map::arranged_deck(p, None, &mut rep);
            deck.id = self.next_id("deck");
            if let Some(mut song) = pp::map::song(p) {
                if self.lib.songs.iter().any(|s| s.id == song.id) {
                    song.id = self.next_id("song");
                }
                self.lib.songs.push(song);
            }
            added.push((deck.id.clone(), format!("{} ({name})", deck.title)));
            self.lib.decks.push(deck);
        }
        let items: Vec<Value> = rep
            .items
            .iter()
            .map(|i| {
                json!({
                    "severity": match i.severity {
                        pp::report::Severity::Preserved => "Preserved",
                        pp::report::Severity::Approximated => "Approximated",
                        pp::report::Severity::Dropped => "Dropped",
                        pp::report::Severity::Unknown => "Unknown",
                        pp::report::Severity::Failed => "Failed",
                    },
                    "area": i.area, "detail": i.detail, "source": i.source, "count": i.count,
                })
            })
            .collect();
        let count = |s: &str| items.iter().filter(|i| i["severity"] == s).count();
        let counts = json!({"Preserved": count("Preserved"), "Approximated": count("Approximated"), "Dropped": count("Dropped"), "Unknown": count("Unknown"), "Failed": count("Failed")});
        let text = items
            .iter()
            .map(|i| {
                format!(
                    "{}: {}: {} ({})",
                    i["severity"].as_str().unwrap_or(""),
                    i["area"].as_str().unwrap_or(""),
                    i["detail"].as_str().unwrap_or(""),
                    i["source"].as_str().unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        self.import_report =
            Some(json!({"name": name, "counts": counts, "items": items, "text": text}));
        for (deck, label) in added {
            self.add_item(PlaylistItem::Deck { deck }, label);
        }
        Ok(())
    }

    /// The whole presentation project (library, playlist, looks, edits) as JSON for the app to keep.
    pub fn project_json(&self) -> String {
        json!({
            "version": 1,
            "library": serde_json::from_str::<Value>(&studio_slides::project::to_json(&self.lib)).unwrap_or(Value::Null),
            "playlist": self.items.iter().map(|i| json!({"id": i.id, "name": i.name, "item": i.item})).collect::<Vec<_>>(),
            "looks": self.looks.iter().map(|l| json!({"id": l.id, "name": l.name, "font": l.font, "bg": l.bg, "color": l.color})).collect::<Vec<_>>(),
            "look": self.look,
            "edits": self.edits,
            "seq": self.seq,
        })
        .to_string()
    }

    /// Open a project saved by [`Self::project_json`]; the shared show is rebuilt from it.
    pub fn open_project_json(&mut self, text: &str) -> Result<(), String> {
        let v: Value =
            serde_json::from_str(text).map_err(|e| format!("Not a project file: {e}"))?;
        let lib = studio_slides::project::from_json(&v["library"].to_string())
            .map_err(|e| e.to_string())?;
        let items = v["playlist"]
            .as_array()
            .ok_or("The project has no playlist")?
            .iter()
            .map(|i| {
                Ok(Item {
                    id: i["id"]
                        .as_str()
                        .ok_or("A playlist item has no id")?
                        .to_owned(),
                    name: i["name"].as_str().unwrap_or("").to_owned(),
                    item: serde_json::from_value(i["item"].clone()).map_err(|e| e.to_string())?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let looks: Vec<UiLook> = v["looks"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|l| {
                        Some(UiLook {
                            id: l["id"].as_str()?.to_owned(),
                            name: l["name"].as_str()?.to_owned(),
                            font: l["font"].as_str().unwrap_or("sans").to_owned(),
                            bg: l["bg"].as_str().unwrap_or("#000000").to_owned(),
                            color: l["color"].as_str().unwrap_or("#ffffff").to_owned(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.lib = lib;
        self.items = items;
        if !looks.is_empty() {
            self.looks = looks;
        }
        self.look = v["look"].as_str().unwrap_or("look1").to_owned();
        self.edits = serde_json::from_value(v["edits"].clone()).unwrap_or_default();
        self.seq = v["seq"].as_u64().unwrap_or(0) as u32;
        self.rebuild();
        Ok(())
    }

    fn song_save(&mut self, a: &Value) -> Result<(), PressError> {
        let title = a
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| refuse("Give the song a title"))?
            .to_owned();
        let id = match a.get("id").and_then(Value::as_str) {
            Some(i) if !i.is_empty() => i.to_owned(),
            _ => self.next_id("song"),
        };
        let mut sections = vec![];
        for (k, s) in a
            .get("sections")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .enumerate()
        {
            let key = match s.get("id").and_then(Value::as_str) {
                Some(i) if !i.is_empty() => i.to_owned(),
                _ => format!("s{}", k + 1),
            };
            let text = s.get("text").and_then(Value::as_str).unwrap_or("");
            let parts: Vec<Vec<String>> = text
                .split("\n\n")
                .map(|p| {
                    p.lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .filter(|p| !p.is_empty())
                .collect();
            sections.push(Section {
                key,
                name: s
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("Section")
                    .to_owned(),
                parts,
            });
        }
        let arrangement: Vec<String> = a
            .get("arrangement")
            .and_then(Value::as_array)
            .map(|v| {
                v.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        if !arrangement
            .iter()
            .all(|k| sections.iter().any(|s| &s.key == k))
        {
            return Err(refuse("The order uses a section that doesn't exist"));
        }
        let ccli = a
            .get("ccli")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let song = Song {
            id: id.clone(),
            title,
            authors: a
                .get("author")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(|s| vec![s.trim().to_owned()])
                .unwrap_or_default(),
            ccli_number: ccli,
            sections,
            arrangement,
            ..Default::default()
        };
        match self.lib.songs.iter().position(|s| s.id == id) {
            Some(i) => self.lib.songs[i] = song,
            None => self.lib.songs.push(song),
        }
        self.rebuild();
        Ok(())
    }

    fn reference_add(&mut self, a: &Value) -> Result<(), PressError> {
        let reference = a
            .get("ref")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_owned();
        let tr = a.get("translation").and_then(Value::as_str).unwrap_or("");
        let text = self
            .lib
            .bibles
            .iter()
            .find(|b| b.id == tr)
            .ok_or_else(|| refuse("Pick a reference text"))?;
        let parsed = scripture::parse_reference(&reference).map_err(|e| refuse(e.to_string()))?;
        let t = text.parse().map_err(|e| refuse(e.to_string()))?;
        if t.to_slides(&parsed, &self.current_look(), 3).is_empty() {
            return Err(refuse(format!(
                "Couldn't find \"{reference}\" in that reference text. Try a reference like Chapter 3:16"
            )));
        }
        let label = format!("{reference} ({})", tr.to_uppercase());
        self.add_item(
            PlaylistItem::Scripture {
                reference,
                translation: tr.to_owned(),
            },
            label,
        );
        Ok(())
    }

    fn resource_add(&mut self, a: &Value) -> Result<(), PressError> {
        let name = a
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| refuse("Say which file to add"))?
            .to_owned();
        if !name.to_lowercase().ends_with(".txt") && !name.to_lowercase().ends_with(".vpl") {
            return Err(refuse(
                "Add a text file with one passage per line (BOOK chapter:verse text)",
            ));
        }
        let bytes = file_bytes(a).map_err(refuse)?;
        let text = String::from_utf8(bytes).map_err(|_| refuse("The file is not UTF-8 text"))?;
        let id = name
            .rsplit_once('.')
            .map_or(name.as_str(), |(a, _)| a)
            .to_lowercase()
            .replace(' ', "-");
        let b = UserBible {
            id,
            name: name.clone(),
            rights: "Added by the user".into(),
            text,
        };
        b.parse().map_err(|e| refuse(e.to_string()))?;
        self.lib.bibles.retain(|x| x.id != b.id);
        self.lib.bibles.push(b);
        Ok(())
    }

    /// `(playlist item id, slide within the item)` of a cue.
    fn locate(&self, cue: usize) -> Option<(String, usize)> {
        let (item, first) = self.with_show(|s| {
            let c = s.cues().get(cue)?;
            let first = s.cues().iter().position(|x| x.item_index == c.item_index)?;
            Some((c.item_index, first))
        })??;
        Some((self.items.get(item)?.id.clone(), cue - first))
    }

    /// Run the words (or a recording) through a copy of the autopilot on a copy of the show and report what it
    /// would have done. The live show and the live autopilot are not touched.
    fn rehearse(&mut self, a: &Value) -> Result<(), PressError> {
        use studio_follow::controller::AutopilotConfig;
        use studio_follow::TimedWord;
        if self.items.is_empty() {
            return Err(refuse("Add something to the playlist first"));
        }
        let name = a
            .get("recording")
            .and_then(Value::as_str)
            .unwrap_or("Typed words")
            .to_owned();
        // the words, with times: typed lines, or what the speech model hears in a WAV recording
        let mut batches: Vec<Vec<TimedWord>> = vec![];
        if let Some(text) = a.get("text").and_then(Value::as_str) {
            let mut t = 1_000_000u64;
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                let mut words = vec![];
                for w in line.split_whitespace() {
                    words.push(TimedWord::new(w, t, t + 300_000, 0.9));
                    t += 350_000;
                }
                batches.push(words);
                t += 600_000;
            }
        } else if a.get("data").is_some() || a.get("path").is_some() {
            let bytes = file_bytes(a).map_err(refuse)?;
            let (rate, mono) = studio_speech::audio::read_wav(&bytes).map_err(refuse)?;
            let pcm = studio_speech::audio::to_16k_i16(&mono, rate);
            let mut l = self
                .host
                .lock()
                .map_err(|_| refuse("The engine stopped"))?
                .new_listener()
                .map_err(refuse)?;
            for (k, chunk) in pcm.chunks(8000).enumerate() {
                let words = l.accept(k as u64 * 500_000, chunk);
                if !words.is_empty() {
                    batches.push(words);
                }
            }
            let rest = l.finish();
            if !rest.is_empty() {
                batches.push(rest);
            }
        } else {
            return Err(refuse(
                "Give the words (text) or a WAV recording (data or path)",
            ));
        }
        let (show, _) = self.build_show();
        let (mode, reference) = self.follow_mode();
        let sens = self.host.lock().map(|h| h.sensitivity()).unwrap_or(0.5);
        let start = self
            .with_show(|s| s.index())
            .flatten()
            .unwrap_or(0)
            .min(show.len().saturating_sub(1));
        let mut p = studio_pilot::ShowPilot::new(
            show,
            mode,
            reference.as_deref(),
            AutopilotConfig {
                sensitivity: sens,
                ..AutopilotConfig::default()
            },
        );
        p.show.apply(&Action::Goto { index: start });
        p.sync(0);
        p.arm();
        let event = match mode {
            Mode::Songs => "lyrics",
            Mode::Speech => "points",
        };
        let mut results: Vec<Value> = vec![];
        let mut last_refusal = None;
        for words in &batches {
            let at = words.last().map_or(0, |w| w.end_us);
            p.sync(at.saturating_sub(1));
            let moves = p.on_words(words);
            p.sync(at);
            for m in moves {
                let to = self.locate_in(&p.show, m.to);
                results.push(
                    json!({"at": m.at_us / 1000, "confidence": m.confidence, "why": m.why,
                    "event": event, "advanced": true, "to": to}),
                );
            }
            let st = p.status();
            if st.last_refusal != last_refusal {
                if let Some(why) = &st.last_refusal {
                    results.push(
                        json!({"at": at / 1000, "confidence": st.confidence, "why": why,
                        "event": event, "advanced": false, "to": null}),
                    );
                }
                last_refusal = st.last_refusal;
            }
        }
        let advances = results.iter().filter(|r| r["advanced"] == true).count();
        self.rehearsal = Some(json!({"recording": name, "advances": advances, "results": results}));
        Ok(())
    }

    fn locate_in(&self, show: &Show, cue: usize) -> Value {
        let found = show.cues().get(cue).and_then(|c| {
            let first = show
                .cues()
                .iter()
                .position(|x| x.item_index == c.item_index)?;
            Some((self.items.get(c.item_index)?.id.clone(), cue - first))
        });
        match found {
            Some((item, slide)) => json!({"item": item, "slide": slide}),
            None => Value::Null,
        }
    }

    fn autopilot_json(&self) -> Value {
        let Ok(h) = self.host.lock() else {
            return Value::Null;
        };
        let sens = h.sensitivity();
        let Some(p) = h.pilot() else {
            return json!({"armed": false, "status": "disarmed", "position": null, "undo": null,
                "holdMs": 0, "holdTotal": 0, "sensitivity": {"lyrics": sens, "scripture": sens, "points": sens},
                "test": null, "notice": h.error});
        };
        let st = p.status();
        let status = match st.state {
            studio_follow::controller::State::Disarmed => "disarmed",
            studio_follow::controller::State::Paused { .. } => "paused",
            studio_follow::controller::State::Armed if h.listening() => "listening",
            studio_follow::controller::State::Armed => "waiting",
        };
        let now = h.now();
        drop(h);
        let hold_ms = match st.state {
            studio_follow::controller::State::Paused { until_us } if until_us == u64::MAX => -1,
            studio_follow::controller::State::Paused { until_us } => {
                (until_us.saturating_sub(now) / 1000) as i64
            }
            _ => 0,
        };
        let position = st
            .believed
            .and_then(|c| self.locate(c))
            .map(|(item, slide)| {
                json!({"item": item, "slide": slide, "confidence": st.confidence,
                "why": st.last_advance.as_ref().map(|a| a.why.clone()).unwrap_or_default(),
                "source": "singers"})
            });
        let undo = st.undo_until_us.map(|u| {
            json!({"until": u / 1000, "why": st.last_advance.as_ref().map(|a| a.why.clone()).unwrap_or_default()})
        });
        json!({"armed": status != "disarmed", "status": status, "position": position, "undo": undo,
            "holdMs": hold_ms, "holdTotal": hold_ms,
            "sensitivity": {"lyrics": st.sensitivity, "scripture": st.sensitivity, "points": st.sensitivity},
            "test": self.rehearsal, "notice": st.last_refusal.unwrap_or_default()})
    }

    fn outputs_json(&self) -> Value {
        let Ok(mut o) = self.outputs.lock() else {
            return json!([]);
        };
        o.sync_screens();
        let status = o.hub.status();
        Value::Array(
            o.slots
                .iter()
                .map(|s| {
                    let shown = status
                        .iter()
                        .find(|x| x.id == s.spec.id)
                        .and_then(|x| x.shown_seq);
                    let mut v = json!({
                        "id": s.spec.id, "name": s.spec.name, "kind": s.spec.kind,
                        "on": s.on, "content": s.content, "identify": s.identify,
                    });
                    if let Some(a) = &s.spec.address {
                        v["address"] = json!(a);
                    }
                    if let Some(n) = &s.note {
                        v["note"] = json!(n);
                    }
                    if let Some(r) = &s.role {
                        v["role"] = json!(r);
                    }
                    if let Some(e) = s.error.as_ref().or(s.spec.unavailable.as_ref()) {
                        v["problem"] = json!(e);
                    }
                    if s.on {
                        v["shownSeq"] = json!(shown);
                    }
                    v
                })
                .collect(),
        )
    }

    fn roles_json(&self) -> Value {
        let Ok(o) = self.outputs.lock() else {
            return json!([]);
        };
        Value::Array(
            o.roles
                .iter()
                .map(|(r, l)| {
                    json!({
                        "id": role_id(*r), "role": role_id(*r), "name": r.label(), "roleLabel": r.label(),
                        "lead": {"slides": 1, "lines": 0},
                        "elements": stage_elements(l),
                    })
                })
                .collect(),
        )
    }

    /// Look for Chromecasts on the network and list each as an output.
    fn cast_scan(&mut self) -> Result<(), PressError> {
        let found = studio_slides_out::mdns::discover(
            self.discovery,
            std::time::Duration::from_millis(1500),
        )
        .map_err(|e| refuse(format!("Could not search the network: {e}")))?;
        let mut o = self
            .outputs
            .lock()
            .map_err(|_| refuse("The engine stopped"))?;
        for d in found {
            let id = format!("cast-{}", d.id);
            if o.slots.iter().any(|s| s.spec.id == id) {
                continue;
            }
            o.slots.push(OutputSlot {
                spec: OutputSpec {
                    id,
                    name: format!("Chromecast: {}", d.name),
                    kind: "cast".into(),
                    address: None,
                    unavailable: None,
                },
                on: false,
                content: "slides".into(),
                role: None,
                identify: false,
                error: None,
                maker: None,
                cast: Some(d),
                note: None,
                global: false,
            });
        }
        Ok(())
    }

    fn output_press(&mut self, a: &Value) -> Result<(), PressError> {
        let id = a.get("id").and_then(Value::as_str).unwrap_or("").to_owned();
        let mut o = self
            .outputs
            .lock()
            .map_err(|_| refuse("The engine stopped"))?;
        o.sync_screens();
        let at = o
            .slots
            .iter()
            .position(|s| s.spec.id == id)
            .ok_or_else(|| refuse("No such output"))?;
        if let Some(c) = a.get("content").and_then(Value::as_str) {
            if !["slides", "stage", "key"].contains(&c) {
                return Err(refuse("Pick slides, presenter screen or key"));
            }
            o.slots[at].content = c.to_owned();
        }
        if let Some(r) = a.get("role").and_then(Value::as_str) {
            if role_of(r).is_none() {
                return Err(refuse("No such role"));
            }
            o.slots[at].role = Some(r.to_owned());
        }
        if let Some(on) = a.get("on").and_then(Value::as_bool) {
            if on {
                if let Some(why) = o.slots[at].spec.unavailable.clone() {
                    return Err(refuse(why));
                }
            }
            o.slots[at].on = on;
        }
        o.apply(at);
        if let Some(e) = o.slots[at].error.clone() {
            return Err(refuse(e));
        }
        Ok(())
    }

    fn stage_set(&mut self, a: &Value) -> Result<(), PressError> {
        let els = a
            .get("elements")
            .and_then(Value::as_array)
            .ok_or_else(|| refuse("A presenter screen element needs a position"))?;
        let mut layout = StageLayout {
            current: None,
            next: None,
            after: None,
            notes: None,
            timer: None,
            clock: None,
            message: None,
            ..StageLayout::default()
        };
        for e in els {
            let r: Vec<f32> = e
                .get("rect")
                .and_then(Value::as_array)
                .map(|v| {
                    v.iter()
                        .filter_map(|x| x.as_f64())
                        .map(|x| x as f32)
                        .collect()
                })
                .unwrap_or_default();
            if r.len() != 4 {
                return Err(refuse("A presenter screen element needs a position"));
            }
            let c = |v: f32| v.clamp(0.0, 1.0);
            let rect = Rect::new(c(r[0]), c(r[1]), c(r[2]), c(r[3]));
            match e.get("kind").and_then(Value::as_str).unwrap_or("") {
                "current" => layout.current = Some(rect),
                "next" => layout.next = Some(rect),
                "after" => layout.after = Some(rect),
                "notes" => layout.notes = Some(rect),
                "timer" => layout.timer = Some(rect),
                "clock" => layout.clock = Some(rect),
                _ => return Err(refuse("Pick current, next, notes, clock or timer")),
            }
        }
        let mut o = self
            .outputs
            .lock()
            .map_err(|_| refuse("The engine stopped"))?;
        match a.get("role").and_then(Value::as_str) {
            Some(r) => {
                let role = role_of(r).ok_or_else(|| refuse("No such role"))?;
                if let Some(slot) = o.roles.iter_mut().find(|(x, _)| *x == role) {
                    slot.1 = layout;
                }
            }
            None => o.stage = layout,
        }
        o.refeed();
        Ok(())
    }

    fn item_json(&self, at: usize, it: &Item, cues: &[(usize, String, String, String)]) -> Value {
        let slides: Vec<Value> = cues
            .iter()
            .filter(|c| c.0 == at)
            .map(|c| json!({"id": c.1, "text": c.2, "notes": c.3}))
            .collect();
        let mut v = json!({
            "id": it.id,
            "kind": it.item.kind(),
            "kindLabel": it.item.kind_label(),
            "name": it.name,
            "slides": slides,
        });
        if let PlaylistItem::Song { song } = &it.item {
            v["songId"] = json!(song);
        }
        if let Some(why) = self.skipped.get(&it.id) {
            v["problem"] = json!(why);
        }
        v
    }

    fn item_json_state(&self) -> Value {
        let cues: Vec<(usize, String, String, String)> = self
            .with_show(|s| {
                s.cues()
                    .iter()
                    .map(|c| {
                        (
                            c.item_index,
                            c.slide.id.clone(),
                            slide_text(&c.slide),
                            c.slide.notes.clone(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Slide words no font here can draw stay blank: the page says so.
        let no_cjk_font = cues.iter().any(|c| studio_video::fonts::lacks_cjk(&c.2));
        let playlist: Vec<Value> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| self.item_json(i, it, &cues))
            .collect();
        let (live, layers, black, countdown) = self
            .with_show(|s| {
                let snap = s.snapshot();
                let live = s.index().and_then(|i| {
                    let c = s.cues().get(i)?;
                    let first = s.cues().iter().position(|x| x.item_index == c.item_index)?;
                    Some((c.item_index, i - first))
                });
                (live, snap.layers, snap.black, snap.countdown)
            })
            .unwrap_or((None, Layers::ALL, false, None));
        let live_json = json!({
            "item": live.and_then(|(i, _)| self.items.get(i)).map(|i| i.id.clone()),
            "slide": live.map(|(_, s)| s),
            "cleared": {"text": !layers.text, "media": !layers.media, "props": !layers.props},
            "black": black,
        });
        let songs: Vec<Value> = self
            .lib
            .songs
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "title": s.title,
                    "author": s.authors.join(", "),
                    "ccli": s.ccli_number.clone().unwrap_or_default(),
                    "sections": s.sections.iter().map(|x| json!({
                        "id": x.key, "name": x.name,
                        "text": x.parts.iter().map(|p| p.join("\n")).collect::<Vec<_>>().join("\n\n"),
                    })).collect::<Vec<_>>(),
                    "arrangement": s.arrangement,
                })
            })
            .collect();
        let triggers: Vec<Value> = self
            .items
            .iter()
            .filter(|i| !self.skipped.contains_key(&i.id))
            .map(|i| json!({"id": i.id, "label": i.name, "item": i.id, "slide": 0}))
            .collect();
        let usage: Vec<Value> = self
            .lib
            .usage
            .iter()
            .map(|u| json!({"item": u.song, "title": u.title, "at": u.at}))
            .collect();
        let mut v = json!({
            "kind": "presentation",
            "available": true,
            "enabled": self.enabled,
            "playlist": playlist,
            "noCjkFont": no_cjk_font,
            "live": live_json,
            "looks": self.looks.iter().map(|l| json!({"id": l.id, "name": l.name, "font": l.font, "bg": l.bg, "color": l.color})).collect::<Vec<_>>(),
            "look": self.look,
            "songs": songs,
            "translations": self.lib.bibles.iter().map(|b| json!({"id": b.id, "name": format!("{} (your file)", b.name)})).collect::<Vec<_>>(),
            "resources": self.lib.bibles.iter().map(|b| json!({"id": b.id, "kind": "bible", "name": b.name})).collect::<Vec<_>>(),
            "triggers": triggers,
            "usage": usage,
            "outputs": self.outputs_json(),
            "roles": self.roles_json(),
            "stage": {"elements": stage_elements(&self.outputs.lock().map(|o| o.stage.clone()).unwrap_or_default())},
            "program": self.outputs.lock().map(|o| json!({"on": o.program_on, "mode": o.program_mode})).unwrap_or(Value::Null),
            "importReport": self.import_report,
            "autopilot": self.autopilot_json(),
        });
        if let Some((_, ms)) = countdown {
            v["countdownLeft"] = json!(ms.max(0));
        }
        v
    }
}

fn stage_elements(l: &StageLayout) -> Vec<Value> {
    let r = |k: &str, id: &str, x: &Option<Rect>| {
        x.map(|x| json!({"id": id, "kind": k, "rect": [x.x, x.y, x.w, x.h]}))
    };
    [
        r("current", "current", &l.current),
        r("next", "next", &l.next),
        r("after", "after", &l.after),
        r("notes", "notes", &l.notes),
        r("clock", "clock", &l.clock),
        r("timer", "timer", &l.timer),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Bytes of a file the page named: inline base64 `data`, inline `text`, or a `path` on this computer.
fn file_bytes(a: &Value) -> Result<Vec<u8>, String> {
    if let Some(d) = a.get("data").and_then(Value::as_str) {
        return base64::engine::general_purpose::STANDARD
            .decode(d.trim())
            .map_err(|e| format!("The file data is not valid: {e}"));
    }
    if let Some(t) = a.get("text").and_then(Value::as_str) {
        return Ok(t.as_bytes().to_vec());
    }
    if let Some(p) = a.get("path").and_then(Value::as_str) {
        return std::fs::read(p).map_err(|e| format!("Cannot read {p}: {e}"));
    }
    Err("Give the file's contents (data, text or path)".into())
}

/// All the words on a slide, one line per paragraph.
pub fn slide_text(s: &Slide) -> String {
    let mut out: Vec<String> = vec![];
    for e in &s.elements {
        if let Some(tb) = anim::text_of(e) {
            for p in &tb.paragraphs {
                let t = p.text();
                if !t.trim().is_empty() {
                    out.push(t);
                }
            }
        }
    }
    out.join("\n")
}

/// Replace the words on a slide with `text` (one paragraph per line): the first text box takes them,
/// keeping its first run's look, and the other text boxes are emptied.
fn set_text(s: &mut Slide, text: &str) {
    let mut first = true;
    for e in &mut s.elements {
        if let Element::Text(tb) = e {
            if !first {
                tb.paragraphs.clear();
                continue;
            }
            first = false;
            let style = tb.paragraphs.first().and_then(|p| p.runs.first()).cloned();
            tb.paragraphs = text
                .lines()
                .map(|l| {
                    let mut r = style.clone().unwrap_or_else(|| Run::new(String::new()));
                    r.text = l.to_owned();
                    Paragraph {
                        runs: vec![r],
                        ..Default::default()
                    }
                })
                .collect();
        }
    }
}

impl Surface for PresentationSurface {
    fn state(&self) -> StateView {
        StateView {
            title: "Presentation".into(),
            items: vec![self.item_json_state()],
            ..Default::default()
        }
    }

    fn press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        if !(id.starts_with("pres_") || id.starts_with("auto_")) {
            return Err(PressError::Unknown(id.into()));
        }
        self.now = self.now.max(now);
        let need = |what: &str| arg.ok_or_else(|| refuse(format!("Missing {what}")));
        match id {
            "pres_enable" => {
                self.enabled = arg.and_then(Value::as_bool).unwrap_or(!self.enabled);
                if self.enabled && !self.host.lock().map(|h| h.loaded()).unwrap_or(false) {
                    self.rebuild();
                }
                Ok(())
            }
            "pres_goto" => {
                let a = need("slide")?;
                let item = a.get("item").and_then(Value::as_str).unwrap_or("");
                let slide = a.get("slide").and_then(Value::as_u64).unwrap_or(0) as usize;
                let index = self
                    .cue_of(item, slide)
                    .ok_or_else(|| refuse("No such slide"))?;
                self.act(&Action::Goto { index })
            }
            "pres_step" => {
                let by = need("direction")?.as_i64().unwrap_or(1);
                let (idx, len) = self
                    .with_show(|s| (s.index(), s.len()))
                    .unwrap_or((None, 0));
                if len == 0 {
                    return Err(refuse("Add something to the playlist first"));
                }
                if by < 0 && idx.is_none_or(|i| i == 0) && idx.is_some() {
                    return Err(refuse("That's the first slide"));
                }
                if by > 0 && idx.is_some_and(|i| i + 1 >= len) {
                    return Err(refuse("That was the last slide"));
                }
                self.act(&if by < 0 { Action::Prev } else { Action::Next })
            }
            "pres_clear" => {
                let what = need("layer")?.as_str().unwrap_or("").to_owned();
                let (layers, black) = self
                    .with_show(|s| {
                        let sn = s.snapshot();
                        (sn.layers, sn.black)
                    })
                    .unwrap_or((Layers::ALL, false));
                let a = match what.as_str() {
                    "all" => Action::ClearAll,
                    "black" => Action::Black { on: !black },
                    "text" if layers.text => Action::ClearText,
                    "media" if layers.media => Action::ClearMedia,
                    "props" if layers.props => Action::ClearProps,
                    "text" | "media" | "props" => Action::Restore,
                    _ => return Err(refuse("Clear text, media, props, all or black")),
                };
                self.act(&a)
            }
            "pres_slide_edit" => {
                let a = need("slide")?;
                let item = a.get("item").and_then(Value::as_str).unwrap_or("");
                let slide = a.get("slide").and_then(Value::as_u64).unwrap_or(0) as usize;
                let text: String = a
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .chars()
                    .take(400)
                    .collect();
                let index = self
                    .cue_of(item, slide)
                    .ok_or_else(|| refuse("No such slide"))?;
                let sid = self
                    .with_show(|s| s.cues()[index].slide.id.clone())
                    .unwrap_or_default();
                self.edits.insert(sid, text.clone());
                let mut h = self.host.lock().map_err(|_| refuse("The engine stopped"))?;
                if let Some(p) = h.pilot_mut() {
                    p.show.edit_slide(index, |s| set_text(s, &text));
                }
                Ok(())
            }
            "pres_item_remove" => {
                let rid = need("item")?.as_str().unwrap_or("").to_owned();
                self.items.retain(|i| i.id != rid);
                self.rebuild();
                Ok(())
            }
            "pres_item_move" => {
                let a = need("move")?;
                let index = a.get("index").and_then(Value::as_i64).unwrap_or(-1);
                let by = a.get("by").and_then(Value::as_i64).unwrap_or(0);
                let to = index + by;
                if index < 0 || index as usize >= self.items.len() {
                    return Err(refuse("No such item"));
                }
                if to >= 0 && (to as usize) < self.items.len() {
                    self.items.swap(index as usize, to as usize);
                    self.rebuild();
                }
                Ok(())
            }
            "pres_announce_add" => {
                let text = need("text")?.as_str().unwrap_or("").trim().to_owned();
                if text.is_empty() {
                    return Err(refuse("Type the announcement"));
                }
                let name: String = text.chars().take(40).collect();
                self.add_item(PlaylistItem::Message { text }, name);
                Ok(())
            }
            "pres_import" => self.import(need("file")?),
            "pres_import_dismiss" => {
                self.import_report = None;
                Ok(())
            }
            "pres_song_save" => self.song_save(need("song")?),
            "pres_song_add" => {
                let sid = need("song")?.as_str().unwrap_or("").to_owned();
                let title = self
                    .lib
                    .songs
                    .iter()
                    .find(|s| s.id == sid)
                    .map(|s| s.title.clone())
                    .ok_or_else(|| refuse("No such song"))?;
                self.add_item(PlaylistItem::Song { song: sid }, title);
                Ok(())
            }
            "pres_scripture_add" => self.reference_add(need("reference")?),
            "pres_resource_add" => self.resource_add(need("file")?),
            "pres_resource_remove" => {
                let rid = need("resource")?.as_str().unwrap_or("").to_owned();
                self.lib.bibles.retain(|b| b.id != rid);
                self.items.retain(|i| {
                    !matches!(&i.item, PlaylistItem::Scripture { translation, .. } if *translation == rid)
                });
                self.rebuild();
                Ok(())
            }
            "pres_look_apply" => {
                let lid = need("look")?.as_str().unwrap_or("").to_owned();
                if !self.looks.iter().any(|l| l.id == lid) {
                    return Err(refuse("No such look"));
                }
                self.look = lid;
                self.rebuild();
                Ok(())
            }
            "pres_look_save" => {
                let a = need("look")?;
                let name = a
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .ok_or_else(|| refuse("Name the look"))?
                    .to_owned();
                let text =
                    |k: &str, d: &str| a.get(k).and_then(Value::as_str).unwrap_or(d).to_owned();
                let id = self.next_id("look");
                self.looks.push(UiLook {
                    id: id.clone(),
                    name,
                    font: text("font", "sans"),
                    bg: text("bg", "#000000"),
                    color: text("color", "#ffffff"),
                });
                self.look = id;
                self.rebuild();
                Ok(())
            }
            "auto_arm" => {
                let mut h = self.host.lock().map_err(|_| refuse("The engine stopped"))?;
                let on = arg
                    .and_then(|a| a.get("on").and_then(Value::as_bool).or_else(|| a.as_bool()))
                    .unwrap_or(!h.armed());
                if on {
                    if self.items.is_empty() {
                        return Err(refuse("Add something to the playlist first"));
                    }
                    h.arm().map_err(|e| {
                        h.error = e.clone();
                        refuse(e)
                    })
                } else {
                    h.disarm();
                    Ok(())
                }
            }
            "auto_undo" => {
                let mut h = self.host.lock().map_err(|_| refuse("The engine stopped"))?;
                if h.undo() {
                    Ok(())
                } else {
                    Err(refuse("Nothing to undo"))
                }
            }
            "auto_sensitivity" => {
                let a = need("sensitivity")?;
                let v = a
                    .get("value")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| refuse("Give a number from 0 to 1"))?;
                if !["lyrics", "scripture", "points"]
                    .contains(&a.get("event").and_then(Value::as_str).unwrap_or(""))
                {
                    return Err(refuse("Pick lyrics, reference quotes or talking points"));
                }
                self.host
                    .lock()
                    .map_err(|_| refuse("The engine stopped"))?
                    .set_sensitivity(v as f32);
                Ok(())
            }
            "auto_test" => self.rehearse(need("rehearsal")?),
            "auto_hold" => {
                let ms = arg
                    .and_then(|a| a.get("ms").and_then(Value::as_u64).or_else(|| a.as_u64()))
                    .map(|m| m.min(u32::MAX as u64) as u32);
                let mut h = self.host.lock().map_err(|_| refuse("The engine stopped"))?;
                if !h.armed() {
                    return Err(refuse("Arm the autopilot first"));
                }
                if let Some(p) = h.pilot_mut() {
                    p.hold(ms);
                }
                Ok(())
            }
            "auto_continue" => {
                let mut h = self.host.lock().map_err(|_| refuse("The engine stopped"))?;
                if let Some(p) = h.pilot_mut() {
                    p.resume();
                }
                Ok(())
            }
            "pres_project_save" => {
                let path = need("path")?
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| refuse("Give a path"))?;
                std::fs::write(path, self.project_json())
                    .map_err(|e| refuse(format!("Cannot save {path}: {e}")))
            }
            "pres_project_open" => {
                let path = need("path")?
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| refuse("Give a path"))?
                    .to_owned();
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| refuse(format!("Cannot read {path}: {e}")))?;
                self.open_project_json(&text).map_err(refuse)
            }
            "pres_program" => {
                let a = need("program")?;
                let mut o = self
                    .outputs
                    .lock()
                    .map_err(|_| refuse("The engine stopped"))?;
                if let Some(m) = a.get("mode").and_then(Value::as_str) {
                    if !["full", "lower", "luma"].contains(&m) {
                        return Err(refuse("Pick full screen, lower third or luma key"));
                    }
                    o.program_mode = m.to_owned();
                }
                if let Some(on) = a.get("on").and_then(Value::as_bool) {
                    o.program_on = on;
                }
                o.apply_program();
                Ok(())
            }
            "pres_cast_scan" => self.cast_scan(),
            "pres_clock_offset" => {
                let m = need("minutes")?
                    .as_i64()
                    .ok_or_else(|| refuse("Give minutes east of UTC"))?;
                self.outputs
                    .lock()
                    .map_err(|_| refuse("The engine stopped"))?
                    .utc_offset_min = m.clamp(-14 * 60, 14 * 60);
                Ok(())
            }
            "pres_output" => self.output_press(need("output")?),
            "pres_identify" => {
                let id = need("output")?.as_str().unwrap_or("").to_owned();
                let mut o = self
                    .outputs
                    .lock()
                    .map_err(|_| refuse("The engine stopped"))?;
                let at = o
                    .slots
                    .iter()
                    .position(|s| s.spec.id == id)
                    .ok_or_else(|| refuse("No such output"))?;
                if o.slots[at].spec.kind != "display" {
                    return Err(refuse("Only screens can show their number"));
                }
                o.hub
                    .identify(&id, true)
                    .map_err(|e| refuse(e.to_string()))?;
                o.slots[at].identify = true;
                Ok(())
            }
            "pres_identify_stop" => {
                let mut o = self
                    .outputs
                    .lock()
                    .map_err(|_| refuse("The engine stopped"))?;
                let ids: Vec<String> = o
                    .slots
                    .iter()
                    .filter(|s| s.identify)
                    .map(|s| s.spec.id.clone())
                    .collect();
                for id in ids {
                    let _ = o.hub.identify(&id, false);
                }
                for s in &mut o.slots {
                    s.identify = false;
                }
                Ok(())
            }
            "pres_stage_set" => self.stage_set(need("stage")?),
            "pres_trigger" => {
                let tid = need("trigger")?.as_str().unwrap_or("").to_owned();
                let index = self
                    .cue_of(&tid, 0)
                    .ok_or_else(|| refuse("No such trigger"))?;
                self.act(&Action::Goto { index })
            }
            "pres_countdown" => {
                let secs = need("seconds")?.as_f64().unwrap_or(0.0);
                if secs > 0.0 {
                    self.act(&Action::Countdown {
                        seconds: secs as u32,
                        label: "Countdown".into(),
                    })
                } else {
                    self.act(&Action::StopCountdown)
                }
            }
            _ => Err(PressError::Unknown(id.into())),
        }
    }

    fn set_option(&mut self, _now: Micros, id: &str, _value: &Value) -> Result<(), PressError> {
        Err(PressError::Unknown(id.into()))
    }
}
