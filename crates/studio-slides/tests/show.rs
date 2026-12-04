mod common;
use common::*;
use std::time::Instant;
use studio_slides::output::*;
use studio_slides::project::Library;
use studio_slides::render::render_slide;
use studio_slides::show::*;
use studio_slides::songs::parse_plain;
use studio_slides::*;

fn word_slide(id: &str, text: &str, notes: &str) -> Slide {
    let mut s = Slide::new(id);
    let mut tb = TextBox::new(
        Rect::new(0.05, 0.2, 0.9, 0.6),
        vec![Paragraph {
            runs: vec![Run::new(text).sized(0.1).bold()],
            ..Default::default()
        }],
    );
    tb.autofit = AutoFit::Shrink;
    s.elements.push(Element::Text(tb));
    s.elements.push(Element::Shape(Shape {
        kind: ShapeKind::Rect,
        rect: Rect::new(0.0, 0.0, 0.1, 0.1),
        fill: Some(Color::rgb(200, 0, 0)),
        stroke: None,
        radius: 0.0,
        text: None,
    }));
    s.background = Background::Solid {
        color: Color::rgb(0, 0, 90),
    };
    s.notes = notes.into();
    s
}

fn show3() -> Show {
    Show::from_slides(vec![
        word_slide("a", "ALPHA", "say hi"),
        word_slide("b", "BRAVO", ""),
        word_slide("c", "CHARLIE", "end"),
    ])
}

fn lib() -> (Library, Playlist) {
    let mut lib = Library::default();
    lib.bibles.push(studio_slides::project::UserBible {
        id: "web".into(),
        name: "Mine".into(),
        rights: "Licensed".into(),
        text: "JOH 3:16 For God so loved the world\n".into(),
    });
    lib.songs.push(parse_plain(
        "Song One\nccli: 1\n[Verse 1]\nl1\nl2\n[Chorus]\nc1\nc2",
    ));
    lib.decks.push(Deck {
        id: "d".into(),
        title: "Deck".into(),
        slides: vec![word_slide("x", "X", ""), word_slide("y", "Y", "")],
        ..Default::default()
    });
    let list = Playlist {
        name: "Weekly show".into(),
        items: vec![
            PlaylistItem::Deck { deck: "d".into() },
            PlaylistItem::Song {
                song: "song-one".into(),
            },
            PlaylistItem::Scripture {
                reference: "John 3:16".into(),
                translation: "web".into(),
            },
            PlaylistItem::Song {
                song: "missing".into(),
            },
            PlaylistItem::Scripture {
                reference: "Nowhere 1:1".into(),
                translation: "web".into(),
            },
            PlaylistItem::Message {
                text: "Welcome".into(),
            },
        ],
    };
    (lib, list)
}

#[test]
fn stepping_goes_forward_back_and_stops_at_the_ends() {
    let mut s = show3();
    assert_eq!(s.index(), None);
    assert!(s.snapshot().current.is_none());
    assert_eq!(
        s.snapshot().next.as_ref().unwrap().id,
        "a",
        "before the first trigger the next slide is the first"
    );
    s.apply(&Action::Next);
    assert_eq!(s.snapshot().current.unwrap().id, "a");
    s.apply(&Action::Next);
    s.apply(&Action::Next);
    s.apply(&Action::Next);
    let snap = s.snapshot();
    assert_eq!(
        (
            snap.current.unwrap().id.as_str(),
            snap.index,
            snap.next.is_none()
        ),
        ("c", 2, true)
    );
    s.apply(&Action::Prev);
    assert_eq!(s.snapshot().current.unwrap().id, "b");
    s.apply(&Action::Goto { index: 99 });
    assert_eq!(s.index(), Some(2), "out of range clamps");
    let mut empty = Show::new();
    empty.apply(&Action::Next);
    assert!(empty.snapshot().current.is_none());
}

#[test]
fn playlist_flattens_in_order_and_reports_what_could_not_load() {
    let (lib, list) = lib();
    let (mut show, skipped) = Show::load(&lib, &list, &Look::plain("p"));
    assert_eq!(skipped.iter().map(|s| s.0).collect::<Vec<_>>(), [3, 4]);
    assert!(skipped[0].1.contains("missing") && skipped[1].1.contains("Nowhere"));
    // deck 2 + song (verse, chorus) 2 + reference 1 + message 1
    assert_eq!(show.len(), 6);
    show.apply(&Action::Next); // x
    show.apply(&Action::NextItem);
    assert_eq!(show.cues()[show.index().unwrap()].item, "Song: Song One");
    show.apply(&Action::Next);
    show.apply(&Action::NextItem);
    assert!(show.cues()[show.index().unwrap()]
        .item
        .starts_with("Reference"));
    show.apply(&Action::PrevItem);
    assert!(
        show.cues()[show.index().unwrap()].item.starts_with("Song"),
        "back to the item before"
    );
    show.apply(&Action::Next);
    show.apply(&Action::PrevItem);
    assert_eq!(
        show.index(),
        Some(2),
        "first press goes to the start of this item"
    );
}

#[test]
fn showing_a_song_is_logged_once_per_item() {
    let (lib, list) = lib();
    let (mut show, _) = Show::load(&lib, &list, &Look::plain("p"));
    let mut songs = vec![];
    for _ in 0..6 {
        for e in show.apply(&Action::Next) {
            if let Event::SongShown { song } = e {
                songs.push(song);
            }
        }
    }
    assert_eq!(
        songs,
        ["song-one"],
        "verse and chorus are one use of the song"
    );
}

#[test]
fn clear_layers_black_and_restore() {
    let mut s = show3();
    s.apply(&Action::Next);
    let full = render_slide(&effective_slide(&s.snapshot()), 320, 180).0;
    s.apply(&Action::ClearText);
    let no_text = render_slide(&effective_slide(&s.snapshot()), 320, 180).0;
    assert_ne!(full, no_text);
    assert_eq!(no_text.px(10, 10), [200, 0, 0, 255], "props still on");
    assert_eq!(
        no_text.px(160, 90),
        [0, 0, 90, 255],
        "text gone, background stays"
    );
    s.apply(&Action::ClearProps);
    let bare = render_slide(&effective_slide(&s.snapshot()), 320, 180).0;
    assert_eq!(bare.px(10, 10), [0, 0, 90, 255]);
    s.apply(&Action::ClearAll);
    assert_eq!(
        render_slide(&effective_slide(&s.snapshot()), 320, 180)
            .0
            .px(10, 10),
        [0, 0, 0, 255],
        "clear all is black"
    );
    s.apply(&Action::Restore);
    assert_eq!(
        render_slide(&effective_slide(&s.snapshot()), 320, 180).0,
        full
    );
    s.apply(&Action::Black { on: true });
    assert_eq!(
        render_slide(&effective_slide(&s.snapshot()), 320, 180)
            .0
            .px(160, 90),
        [0, 0, 0, 255]
    );
    s.apply(&Action::Black { on: false });
    assert_eq!(
        render_slide(&effective_slide(&s.snapshot()), 320, 180).0,
        full
    );
    // a new slide clears the clears
    s.apply(&Action::ClearText);
    s.apply(&Action::Next);
    assert_eq!(s.snapshot().layers, Layers::ALL);
}

#[test]
fn messages_countdowns_and_the_clock() {
    let mut s = show3();
    s.apply(&Action::Next);
    s.apply(&Action::Message {
        text: Some("Nursery: room 4".into()),
    });
    let with_msg = render_slide(&effective_slide(&s.snapshot()), 640, 360).0;
    assert_ne!(
        with_msg.px(320, 340),
        [0, 0, 90, 255],
        "the message bar covers the bottom"
    );
    s.apply(&Action::Message { text: None });
    assert_eq!(s.snapshot().message, None);

    s.apply(&Action::Countdown {
        seconds: 65,
        label: "Service starts".into(),
    });
    assert_eq!(s.snapshot().countdown.unwrap().1, 65_000);
    let seq = s.snapshot().seq;
    s.tick(400);
    assert_eq!(s.snapshot().seq, seq, "no redraw inside the same second");
    s.tick(700);
    assert_ne!(s.snapshot().seq, seq);
    assert_eq!(format_clock(s.snapshot().countdown.unwrap().1), "01:04");
    s.tick(10_000_000);
    assert_eq!(s.snapshot().countdown.unwrap().1, 0, "stops at zero");
    assert_eq!(format_clock(725_000), "12:05");
    assert_eq!(format_clock(-5), "00:00");
}

#[test]
fn auto_advance_and_live_edit() {
    let mut s = show3();
    let mut first = word_slide("a", "A", "");
    first.auto_advance_s = Some(2.0);
    s.edit_slide(0, |sl| *sl = first.clone());
    s.apply(&Action::Next);
    assert!(s.tick(1500).is_empty());
    assert!(!s.tick(600).is_empty());
    assert_eq!(s.index(), Some(1));
    let seq = s.snapshot().seq;
    assert!(s.edit_slide(1, |sl| sl.notes = "edited".into()));
    assert_eq!(s.snapshot().notes, "edited");
    assert!(s.snapshot().seq > seq, "a live edit redraws the screens");
    assert!(!s.edit_slide(9, |_| {}));
}

#[test]
fn triggers_from_every_source_map_to_actions() {
    let m = TriggerMap::default();
    assert_eq!(
        m.action_for(&Trigger::Key {
            name: "PageDown".into()
        }),
        Some(&Action::Next),
        "clicker next"
    );
    assert_eq!(
        m.action_for(&Trigger::Key {
            name: "PageUp".into()
        }),
        Some(&Action::Prev),
        "clicker back"
    );
    assert_eq!(
        m.action_for(&Trigger::Remote {
            command: "clear".into()
        }),
        Some(&Action::ClearAll)
    );
    let mut m = m;
    m.bind(
        Trigger::Midi {
            channel: 1,
            note: 60,
        },
        Action::Next,
    );
    m.bind(Trigger::StreamDeck { key: 3 }, Action::Goto { index: 2 });
    assert_eq!(
        m.action_for(&Trigger::Midi {
            channel: 1,
            note: 60
        }),
        Some(&Action::Next)
    );
    m.bind(
        Trigger::Midi {
            channel: 1,
            note: 60,
        },
        Action::Prev,
    );
    assert_eq!(
        m.action_for(&Trigger::Midi {
            channel: 1,
            note: 60
        }),
        Some(&Action::Prev),
        "rebinding replaces"
    );
    assert_eq!(
        m.action_for(&Trigger::Midi {
            channel: 2,
            note: 60
        }),
        None
    );
    let json = serde_json::to_string(&m).unwrap();
    assert_eq!(serde_json::from_str::<TriggerMap>(&json).unwrap(), m);
}

#[test]
fn hub_updates_only_changed_outputs_and_isolates_failures() {
    struct Broken;
    impl PresentationOutput for Broken {
        fn label(&self) -> String {
            "broken".into()
        }
        fn size(&self) -> (u32, u32) {
            (64, 36)
        }
        fn present(&mut self, _: &Frame, _: u64) -> Result<(), OutputError> {
            Err(OutputError::Failed("display unplugged".into()))
        }
    }
    let mut show = show3();
    let (main, key, pinned) = (
        MemoryOutput::new(320, 180),
        MemoryOutput::new(160, 90),
        MemoryOutput::new(320, 180),
    );
    let mut hub = OutputHub::default();
    hub.add("main", Feed::Main, Box::new(main.clone()));
    hub.add("key", Feed::Key, Box::new(key.clone()));
    hub.add(
        "room2",
        Feed::Pinned(Box::new(word_slide("p", "PIN", ""))),
        Box::new(pinned.clone()),
    );
    hub.add("bad", Feed::Main, Box::new(Broken));
    show.apply(&Action::Next);
    assert_eq!(hub.publish(&show.snapshot(), 0), 3);
    assert_eq!(
        hub.publish(&show.snapshot(), 0),
        0,
        "nothing changed, nothing drawn"
    );
    let st = hub.status();
    assert_eq!(st[3].error.as_deref(), Some("display unplugged"));
    assert!(st[0].error.is_none());
    assert_eq!(main.count(), 1);
    show.apply(&Action::Next);
    hub.publish(&show.snapshot(), 0);
    assert_eq!(main.count(), 2);
    assert_eq!(
        pinned.count(),
        2,
        "pinned redraws with the seq but shows the same slide"
    );
    let (f0, f1) = {
        let g = pinned.frames.lock().unwrap();
        (g[0].1.clone(), g[1].1.clone())
    };
    assert_eq!(f0, f1);
    // the key is white where there is content, black elsewhere
    let k = key.last().unwrap();
    assert_eq!(k.px(2, 85), [0, 0, 0, 255]);
    assert!(k.rgba.as_chunks::<4>().0.iter().any(|p| p[0] > 200));
    hub.set_feed("main", Feed::Pinned(Box::new(word_slide("q", "Q", ""))));
    hub.publish(&show.snapshot(), 0);
    assert_eq!(main.count(), 3, "changing a feed redraws that output");
    assert!(hub.remove("bad") && !hub.remove("bad"));
}

#[test]
fn stage_display_shows_now_next_notes_and_timer() {
    let mut show = show3();
    show.apply(&Action::Next);
    show.apply(&Action::Countdown {
        seconds: 20,
        label: "Talk".into(),
    });
    let f = render_feed(
        &Feed::Stage(StageLayout::default()),
        &show.snapshot(),
        960,
        540,
        10 * 3_600_000 + 5 * 60_000,
    );
    assert_golden("stage", &f);
    // the current thumbnail sits where the layout says and carries the slide's blue
    assert_eq!(
        f.px((0.02 * 960.0) as u32 + 100, (0.1 * 540.0) as u32 + 100),
        [0, 0, 90, 255]
    );
}

#[test]
fn lyrics_overlay_is_a_transparent_layer_for_the_compositor() {
    let song = parse_plain("S\n[Verse 1]\nHello there");
    let slides = song.to_slides(&songs::lyrics_over_video_look(), 4);
    let mut show = Show::from_slides(slides);
    show.apply(&Action::Next);
    let f = render_feed(&Feed::Fill, &show.snapshot(), 640, 360, 0);
    assert_eq!(f.px(1, 1)[3], 0);
    assert!(f.rgba.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
}

#[test]
fn trigger_to_screen_latency_is_measured_and_small() {
    let mut show = Show::from_slides(
        (0..8)
            .map(|i| word_slide(&format!("s{i}"), &format!("SLIDE {i}"), ""))
            .collect(),
    );
    let mem = MemoryOutput::new(1920, 1080);
    let mut hub = OutputHub::default();
    hub.add("main", Feed::Main, Box::new(mem.clone()));
    let map = TriggerMap::default();
    let mut times = vec![];
    for _ in 0..6 {
        let t = Instant::now();
        let a = map
            .action_for(&Trigger::Key {
                name: "PageDown".into(),
            })
            .unwrap();
        show.apply(a);
        hub.publish(&show.snapshot(), 0);
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = times[times.len() / 2];
    eprintln!(
        "trigger to 1080p frame handed to the output: median {median:.1} ms, worst {:.1} ms",
        times[times.len() - 1]
    );
    // Generous on loaded CI runners; the printed numbers are the record. A human notices ~100 ms.
    assert!(median < 400.0, "median {median} ms");
    assert_eq!(mem.count(), 6);
}

#[test]
fn the_stage_runs_ahead_of_the_audience_by_the_lead_time() {
    let mut s = show3();
    s.apply(&Action::Next); // audience and stage on "a"
    s.apply(&Action::SetLead { ms: 3000 });
    s.apply(&Action::AdvanceTo { index: 1 });
    let snap = s.snapshot();
    assert_eq!(
        snap.current.as_ref().unwrap().id,
        "a",
        "the audience has not moved yet"
    );
    assert_eq!(
        snap.stage_current.as_ref().unwrap().id,
        "b",
        "the stage is already on the next slide"
    );
    assert_eq!(snap.stage_next.as_ref().unwrap().id, "c");
    assert_eq!(snap.audience_in_ms, Some(3000));
    let seq = snap.seq;
    s.tick(1000);
    assert_eq!(s.snapshot().audience_in_ms, Some(2000));
    assert_ne!(
        s.snapshot().seq,
        seq,
        "the stage redraws as the seconds count down"
    );
    s.tick(1999);
    assert_eq!(s.snapshot().current.unwrap().id, "a", "not yet");
    let ev = s.tick(1);
    assert!(!ev.is_empty());
    let snap = s.snapshot();
    assert_eq!(
        snap.current.unwrap().id,
        "b",
        "the audience caught up after the lead"
    );
    assert_eq!(snap.audience_in_ms, None);
    // a second advance while one is waiting replaces it
    s.apply(&Action::AdvanceTo { index: 2 });
    s.tick(1000);
    s.apply(&Action::AdvanceTo { index: 0 });
    assert_eq!(s.snapshot().stage_current.unwrap().id, "a");
    s.tick(3000);
    assert_eq!(s.snapshot().current.unwrap().id, "a");
    // a manual Next goes to the audience at once and takes the stage with it
    s.apply(&Action::Next);
    let snap = s.snapshot();
    assert_eq!(
        (
            snap.current.unwrap().id.as_str(),
            snap.stage_current.unwrap().id.as_str()
        ),
        ("b", "b")
    );
    // lead 0: together
    s.apply(&Action::SetLead { ms: 0 });
    s.apply(&Action::AdvanceTo { index: 2 });
    assert_eq!(s.snapshot().current.unwrap().id, "c");
    // json for the autopilot
    let a: Action = serde_json::from_str(r#"{"type":"advance_to","index":1}"#).unwrap();
    assert_eq!(a, Action::AdvanceTo { index: 1 });
}

#[test]
fn stage_layouts_per_role_render_distinctly() {
    let mut show = Show::from_slides(vec![
        word_slide("a", "ALPHA", "play softly"),
        word_slide("b", "BRAVO", ""),
        word_slide("c", "CHARLIE", ""),
        word_slide("d", "DELTA", ""),
    ]);
    show.apply(&Action::Next);
    show.apply(&Action::SetLead { ms: 5000 });
    show.apply(&Action::AdvanceTo { index: 1 });
    let snap = show.snapshot();
    let mut seen = Vec::new();
    for (name, role) in [
        ("worship", StageRole::WorshipLeader),
        ("preacher", StageRole::Preacher),
        ("band", StageRole::Band),
        ("tech", StageRole::Tech),
    ] {
        let f = render_feed(
            &Feed::Stage(StageLayout::for_role(role)),
            &snap,
            960,
            540,
            3_600_000,
        );
        assert_golden(&format!("stage_{name}"), &f);
        seen.push(f);
    }
    for i in 0..4 {
        for j in i + 1..4 {
            assert_ne!(seen[i], seen[j], "roles {i} and {j} look different");
        }
    }
    // the stage shows the slide the audience gets next, in the green "screens in" state
    let layout = StageLayout::for_role(StageRole::Tech);
    let r = layout.current.unwrap();
    let f = &seen[3];
    let (x, y) = ((r.x * 960.0) as u32, (r.y * 540.0) as u32);
    assert_eq!(
        f.px(x, y),
        [120, 220, 140, 255],
        "border marks a slide the audience has not seen yet"
    );
}
