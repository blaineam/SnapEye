//! The compositor's extra pieces, wired into the host: output formats from the project, the
//! shells' thumbnail strip, the pause card, the audio-only visualizer and the preview guides.
//! Kept apart from `lib.rs` (a few one-line calls there) so the show's own host code stays small.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde_json::Value;
use studio_core::bug::OutputKind;
use studio_core::outformat::{self, Crop};
use studio_core::time::Micros;
use studio_core::ui::PressError;
use studio_video::engine::{Engine, TickOutput};
use studio_video::format::{CanvasPreset, CropMode, OutputFormat};
use studio_video::guides::Guides;
use studio_video::pause::{PauseCard, PauseCardHandle, PauseCardSource};
use studio_video::thumbs::ThumbRequest;
use studio_video::visualizer::{VisualizerFeed, VisualizerSource, VisualizerStyle};
use studio_video::Frame;

use crate::Rig;

/// The engine source ids the pieces draw into. A scene shows one by having a layer with that
/// source id (the pause scene uses `pause_card`; an audio-only show uses `visualizer`).
pub const PAUSE_CARD_SOURCE: &str = "pause_card";
pub const VISUALIZER_SOURCE: &str = "visualizer";

/// The newest thumbnail of each source and scene, written by the tick thread and read by the
/// shells' picture channel (see `StudioState::thumbnail_frame`).
#[derive(Default)]
pub struct ThumbStore(Mutex<BTreeMap<String, Frame>>);

impl ThumbStore {
    pub fn get(&self, id: &str) -> Option<Frame> {
        self.0.lock().ok()?.get(id).cloned()
    }

    fn put(&self, id: &str, f: &Frame) {
        if let Ok(mut m) = self.0.lock() {
            m.insert(id.to_string(), f.clone());
        }
    }

    fn retain(&self, keep: &[String]) {
        if let Ok(mut m) = self.0.lock() {
            m.retain(|k, _| keep.contains(k));
        }
    }
}

/// What the host holds for the extras (one per rig).
#[derive(Default)]
pub struct Extras {
    pause: Option<PauseCardHandle>,
    card: PauseCard,
    feed: Option<VisualizerFeed>,
    /// The formats last given to the engine, to notice a change.
    formats: Vec<(OutputKind, OutputFormat)>,
    thumbs: Option<ThumbRequest>,
}

impl Extras {
    /// Add the pause card and the visualizer to the engine as sources.
    pub fn attach(engine: &mut Engine) -> Extras {
        let (w, h) = {
            let c = &engine.studio.project().canvas;
            (c.width, c.height)
        };
        let card = PauseCard::default();
        let (src, handle) = PauseCardSource::new((w, h), card.clone());
        engine.add_source(PAUSE_CARD_SOURCE, Box::new(src));
        // Drawn small: the compositor scales it up.
        let (vis, feed) =
            VisualizerSource::new((w.min(960), h.min(540)), VisualizerStyle::Bars, None);
        engine.add_source(VISUALIZER_SOURCE, Box::new(vis));
        Extras {
            pause: Some(handle),
            card,
            feed: Some(feed),
            formats: Vec::new(),
            thumbs: None,
        }
    }

    /// The visualizer's feed, to give to the audio thread.
    pub fn feed(&self) -> Option<VisualizerFeed> {
        self.feed.clone()
    }
}

/// The program's sound into the visualizer (a mono mix of left and right).
pub fn feed(f: &VisualizerFeed, l: &[f32], r: &[f32]) {
    let mono: Vec<f32> = l.iter().zip(r).map(|(a, b)| (a + b) * 0.5).collect();
    f.push(&mono);
}

fn crop_mode(c: &Crop) -> CropMode {
    match c {
        Crop::Center => CropMode::Center,
        Crop::Manual { rect } => CropMode::Manual(*rect),
        Crop::FollowSource { id } => CropMode::FollowSource { source: id.clone() },
        Crop::FollowProgram => CropMode::FollowProgram,
    }
}

/// Under the lock, before the tick begins: give the engine the project's output formats and the
/// shells' thumbnail request, when they changed.
pub fn before_tick(v: &mut Engine, ex: &mut Extras, thumbs: &ThumbStore, now: Micros) {
    // Output formats: the project's, by output name.
    let mut want: Vec<(OutputKind, OutputFormat)> = Vec::new();
    for name in outformat::OUTPUT_NAMES {
        let Some(kind) = outformat::parse_output(name) else {
            continue;
        };
        if let Some(f) = v.studio.output_format(kind) {
            want.push((
                kind,
                OutputFormat {
                    width: f.width,
                    height: f.height,
                    crop: crop_mode(&f.crop),
                    follow_speed: f.follow_speed,
                },
            ));
        }
    }
    if want != ex.formats {
        for (kind, _) in &ex.formats {
            if !want.iter().any(|(k, _)| k == kind) {
                v.set_output_format(*kind, None);
            }
        }
        for (kind, f) in &want {
            if !ex.formats.iter().any(|(k, g)| k == kind && g == f) {
                v.set_output_format(*kind, Some(f.clone()));
            }
        }
        ex.formats = want;
    }
    // The pause card: its words, logo and countdown live in the studio (press `pause_card_set`).
    let card = {
        let (message, logo, until) = v.studio.pause_card();
        PauseCard {
            message: if message.is_empty() {
                PauseCard::default().message
            } else {
                message.to_string()
            },
            logo: logo.map(String::from),
            countdown_to_us: until,
            ..PauseCard::default()
        }
    };
    if card != ex.card {
        if let Some(h) = &ex.pause {
            h.set(card.clone());
        }
        ex.card = card;
    }
    // The audio-only picture's style (bars or wave) is the studio's setting.
    if let Some(f) = &ex.feed {
        f.set_style(match v.studio.visualizer_style() {
            studio_core::show::VisualizerStyle::Bars => VisualizerStyle::Bars,
            studio_core::show::VisualizerStyle::Wave => VisualizerStyle::Wave,
        });
    }
    // Thumbnails: what the shells have asked for lately.
    let req = v.studio.thumbnail_request(now).map(|r| ThumbRequest {
        sources: r.sources,
        scenes: r.scenes,
        max_w: r.max_w.clamp(32, 640),
        fps: r.fps.clamp(1, 15),
    });
    if req != ex.thumbs {
        if let Some(r) = &req {
            let keep: Vec<String> = r
                .sources
                .iter()
                .chain(&r.scenes)
                .cloned()
                .chain(
                    r.sources
                        .iter()
                        .map(|s| studio_video::thumbs::source_key(s)),
                )
                .collect();
            thumbs.retain(&keep);
        } else {
            thumbs.retain(&[]);
        }
        v.set_thumbnails(req.clone());
        ex.thumbs = req;
    }
}

/// Under the lock, after the tick: keep the new thumbnails where the shells fetch them and tell
/// the studio so their versions go up.
pub fn after_tick(v: &mut Engine, out: &TickOutput, thumbs: &ThumbStore) {
    for (id, f) in &out.thumbnails {
        thumbs.put(id, f);
        v.studio.note_thumbnail(id);
    }
}

/// The preview guides as a state item: `{kind:"guides", action_safe, title_safe, thirds,
/// center_cross, aspects:["9:16", ...]}`.
pub fn guides_item(v: &Engine) -> Value {
    let g = v.guides();
    serde_json::json!({
        "kind": "guides", "id": "guides",
        "action_safe": g.action_safe, "title_safe": g.title_safe, "thirds": g.thirds,
        "center_cross": g.center_cross,
        "aspects": g.aspects.iter().map(|a| a.name()).collect::<Vec<_>>(),
    })
}

fn flag(arg: &Value, key: &str) -> bool {
    arg.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// The presses of the extras: `guides_set` (the pause card's press is the studio's). `None` for any
/// other press.
pub fn press(
    g: &mut Rig,
    _now: Micros,
    id: &str,
    arg: Option<&Value>,
) -> Option<Result<(), PressError>> {
    match id {
        "guides_set" => {
            let Some(v) = &mut g.video else {
                return Some(Err(PressError::Refused("There is no video engine".into())));
            };
            let null = Value::Null;
            let a = arg.unwrap_or(&null);
            let mut aspects = Vec::new();
            if let Some(list) = a.get("aspects").and_then(Value::as_array) {
                for s in list {
                    match s.as_str().and_then(CanvasPreset::parse) {
                        Some(p) => aspects.push(p),
                        None => {
                            return Some(Err(PressError::Refused(format!(
                                "'{s}' is not a shape: use 16:9, 9:16, 4:5 or 1:1"
                            ))))
                        }
                    }
                }
            }
            v.set_guides(Guides {
                action_safe: flag(a, "action_safe"),
                title_safe: flag(a, "title_safe"),
                thirds: flag(a, "thirds"),
                center_cross: flag(a, "center_cross"),
                aspects,
            });
            Some(Ok(()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{handle, tests::heavy, HostConfig, StudioState};
    use serde_json::json;
    use std::time::{Duration, Instant};

    fn started() -> Option<StudioState> {
        let s = StudioState::new(HostConfig::default());
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return None;
        }
        Some(s)
    }

    fn press(s: &StudioState, id: &str, arg: Value) -> Value {
        handle(s, &json!({"op": "press", "id": id, "arg": arg}))
    }

    fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            if f() {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("timed out waiting for {what}");
    }

    fn with_video<T>(s: &StudioState, f: impl FnOnce(&mut Engine) -> T) -> Option<T> {
        let g = s.running.lock().unwrap();
        let rig = g.as_ref()?.rig.clone();
        drop(g);
        let mut r = rig.lock().ok()?;
        r.video.as_mut().map(f)
    }

    #[test]
    fn an_output_format_press_reaches_the_engine_and_clearing_it_takes_it_back() {
        let _turn = heavy();
        let Some(s) = started() else { return };
        let r = press(
            &s,
            "output_format_set",
            json!({"output": "stream", "preset": "vertical", "crop": "center"}),
        );
        assert_eq!(r["ok"], true, "{r}");
        wait_for("the stream format", || {
            with_video(&s, |v| {
                v.output_format(OutputKind::Stream)
                    .map(|f| (f.width, f.height))
            })
            .flatten()
                == Some((1080, 1920))
        });
        assert!(with_video(&s, |v| v.output_format(OutputKind::Recording).is_none()).unwrap());
        let r = press(&s, "output_format_clear", json!({"output": "stream"}));
        assert_eq!(r["ok"], true, "{r}");
        wait_for("the format to clear", || {
            with_video(&s, |v| v.output_format(OutputKind::Stream).is_none()).unwrap()
        });
        s.stop();
    }

    #[test]
    fn the_virtual_camera_gets_its_own_format_and_the_brand_mark() {
        let _turn = heavy();
        let Some(s) = started() else { return };
        // A square virtual camera makes square frames from the 16:9 program.
        let r = press(
            &s,
            "output_format_set",
            json!({"output": "vcam", "preset": "square", "crop": "center"}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let grey = |w: u32, h: u32| {
            studio_video::Frame::new(w, h, [20u8, 20, 20, 255].repeat((w * h) as usize), 0)
        };
        wait_for("the vcam format", || {
            with_video(&s, |v| {
                v.frame_for(OutputKind::VirtualCamera, &grey(64, 36), 0)
                    .is_some_and(|f| f.width == f.height)
            })
            .unwrap()
        });
        // The other outputs are untouched.
        assert!(with_video(&s, |v| v
            .frame_for(OutputKind::Recording, &grey(64, 36), 0)
            .is_none())
        .unwrap());
        // Clearing it sends the program as it is again.
        let r = press(&s, "output_format_clear", json!({"output": "vcam"}));
        assert_eq!(r["ok"], true, "{r}");
        wait_for("the vcam format to clear", || {
            with_video(&s, |v| {
                v.frame_for(OutputKind::VirtualCamera, &grey(64, 36), 0)
                    .is_none()
            })
            .unwrap()
        });
        // A brand mark that is on for the virtual camera is drawn into what the camera gets.
        let dir = std::env::temp_dir().join(format!("snapeye-vcam-bug-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let logo = dir.join("red.svg");
        std::fs::write(
            &logo,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="#ff0000"/></svg>"##,
        )
        .unwrap();
        let r = press(
            &s,
            "bug_set",
            json!({"image": logo, "anchor": "bottom_right", "size_pct": 20,
            "margin_pct": 2, "opacity": 1, "fade_in_ms": 0, "fade_out_ms": 0}),
        );
        assert_eq!(r["ok"], true, "{r}");
        wait_for("a program picture", || s.program_frame().is_some());
        let r = press(&s, "bug_enable", json!({"mark": "bug", "on": true}));
        assert_eq!(r["ok"], true, "{r}");
        wait_for("the mark on the virtual camera", || {
            with_video(&s, |v| {
                let (w, h) = (320u32, 180u32);
                v.frame_for(OutputKind::VirtualCamera, &grey(w, h), 60_000_000)
                    .is_some_and(|f| {
                        let i = ((h as usize * 9 / 10) * w as usize + w as usize * 9 / 10) * 4;
                        f.rgba[i] > 200 && f.rgba[i + 1] < 60
                    })
            })
            .unwrap()
        });
        s.stop();
    }

    #[test]
    fn thumbnails_a_shell_asked_for_are_made_kept_and_versioned() {
        let _turn = heavy();
        let Some(s) = started() else { return };
        let r = press(
            &s,
            "thumbnails_watch",
            json!({"client": "t", "sources": ["cam1"], "max_w": 96, "fps": 10}),
        );
        assert_eq!(r["ok"], true, "{r}");
        wait_for("a thumbnail", || s.thumbnail_frame("cam1").is_some());
        let f = s.thumbnail_frame("cam1").unwrap();
        assert_eq!(f.width, 96);
        assert_eq!(f.rgba.len(), (f.width * f.height * 4) as usize);
        // The state says it changed (the shells fetch only what did).
        let st = handle(&s, &json!({"op": "state"}));
        let items = st["state"]["items"].as_array().unwrap().clone();
        let t = items
            .iter()
            .find(|i| i["kind"] == "thumbnails")
            .expect("a thumbnails item");
        assert!(t["versions"]["cam1"].as_u64().unwrap_or(0) >= 1, "{t}");
        // Nothing asked for the other source.
        assert!(s.thumbnail_frame("cam2").is_none());
        s.stop();
    }

    #[test]
    fn guides_and_the_pause_card_are_set_by_presses_and_the_sources_are_there() {
        let _turn = heavy();
        let Some(s) = started() else { return };
        assert!(with_video(&s, |v| v.has_source(PAUSE_CARD_SOURCE)
            && v.has_source(VISUALIZER_SOURCE))
        .unwrap());
        // Guides: drawn on the preview, and a wrong shape is refused in words.
        let r = press(
            &s,
            "guides_set",
            json!({"thirds": true, "aspects": ["9:16"]}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let on = with_video(&s, |v| {
            let f = studio_video::Frame::new(64, 36, [20u8, 20, 20, 255].repeat(64 * 36), 0);
            v.frame_for(OutputKind::Preview, &f, 0).is_some()
        })
        .unwrap();
        assert!(on, "guides are drawn on the preview");
        let st = handle(&s, &json!({"op": "state"}));
        let item = st["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "guides")
            .cloned()
            .expect("a guides item");
        assert_eq!(item["thirds"], true);
        assert_eq!(item["aspects"], json!(["9:16"]));
        let bad = press(&s, "guides_set", json!({"aspects": ["3:2"]}));
        assert_eq!(bad["ok"], false);
        assert!(
            bad["error"]
                .as_str()
                .unwrap()
                .contains("16:9, 9:16, 4:5 or 1:1"),
            "{bad}"
        );
        let off = press(&s, "guides_set", json!({}));
        assert_eq!(off["ok"], true);
        assert!(!with_video(&s, |v| {
            let f = studio_video::Frame::new(64, 36, [20u8, 20, 20, 255].repeat(64 * 36), 0);
            v.frame_for(OutputKind::Preview, &f, 0).is_some()
        })
        .unwrap());
        // The audio-only picture's style is the studio's setting.
        let r = press(&s, "visualizer_set", json!({"style": "wave"}));
        assert_eq!(r["ok"], true, "{r}");
        wait_for("the wave style", || {
            let g = s.running.lock().unwrap();
            let rig = g.as_ref().unwrap().rig.clone();
            drop(g);
            let r = rig.lock().unwrap();
            r.extras
                .feed()
                .is_some_and(|f| f.style() == VisualizerStyle::Wave)
        });
        // The pause card is set by the studio's own press and reaches the card source.
        let r = press(
            &s,
            "pause_card_set",
            json!({"message": "Back at 7:30", "countdown_s": 90}),
        );
        assert_eq!(r["ok"], true, "{r}");
        wait_for("the card to change", || {
            let g = s.running.lock().unwrap();
            let rig = g.as_ref().unwrap().rig.clone();
            drop(g);
            let r = rig.lock().unwrap();
            r.extras.card.message == "Back at 7:30" && r.extras.card.countdown_to_us.is_some()
        });
        s.stop();
    }
}
