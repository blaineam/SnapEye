//! Field-mapping, container, playlist, folder and report tests on synthetic fixtures.

use studio_import_propresenter::fixtures::*;
use studio_import_propresenter::ir::*;
use studio_import_propresenter::{import_bytes, import_path, pb, ImportOptions, Severity};

fn opts() -> ImportOptions {
    ImportOptions::default()
}

fn amazing() -> pb::Presentation {
    let mut p = song(
        "Amazing Grace",
        &[
            (
                "Verse 1",
                &[&[
                    "Amazing grace how sweet the sound",
                    "That saved a wretch like me",
                ]],
            ),
            (
                "Chorus",
                &[&["My chains are gone"], &["I've been set free"]],
            ),
        ],
        &[
            ("Default", &["Verse 1", "Chorus"]),
            ("Short", &["Chorus", "Chorus", "Verse 1"]),
        ],
    );
    p.ccli = Some(pb::Ccli {
        author: "John Newton".into(),
        song_title: "Amazing Grace".into(),
        publisher: "Public Domain".into(),
        copyright_year: 1779,
        song_number: 22025,
        ..Default::default()
    });
    p.selected_arrangement = uuid("arr-Short");
    p
}

fn text_of(s: &Slide) -> String {
    s.elements
        .iter()
        .filter_map(|e| match e {
            Element::Text(t) => Some(
                t.paragraphs
                    .iter()
                    .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn pro7_groups_slides_arrangements_and_ccli() {
    let out = import_bytes("Amazing Grace.pro", &encode(&amazing()), &opts()).unwrap();
    assert_eq!(out.presentations.len(), 1);
    let p = &out.presentations[0];
    assert_eq!(p.name, "Amazing Grace");
    assert_eq!(p.groups.len(), 2);
    assert_eq!(p.groups[0].name, "Verse 1");
    assert_eq!(p.groups[1].slides.len(), 2);
    assert_eq!(p.slide_count(), 3);
    assert_eq!(
        text_of(&p.groups[0].slides[0]),
        "Amazing grace how sweet the sound\nThat saved a wretch like me"
    );
    assert_eq!(p.groups[0].color, Some([51, 102, 230, 255]));
    assert_eq!(p.arrangements.len(), 2);
    assert_eq!(p.arrangements[1].name, "Short");
    assert_eq!(
        p.arrangements[1].group_ids,
        vec!["grp-Chorus", "grp-Chorus", "grp-Verse 1"]
    );
    // The selected arrangement decides the play order: chorus (2 slides) twice then the verse.
    let order: Vec<String> = p.play_order().iter().map(|s| text_of(s)).collect();
    assert_eq!(order.len(), 5);
    assert_eq!(order[0], "My chains are gone");
    assert_eq!(order[2], "My chains are gone");
    assert!(order[4].starts_with("Amazing grace"));
    assert_eq!(p.ccli.author, "John Newton");
    assert_eq!(p.ccli.song_number, "22025");
    assert_eq!(p.ccli.copyright_year, 1779);
    assert!(out.report.has(Severity::Preserved, "ccli"));
    assert!(out.report.has(Severity::Preserved, "arrangements"));
}

#[test]
fn pro7_text_geometry_and_style() {
    let mut pres = amazing();
    // Style the first slide's text box: outline, shadow, margins, shrink-to-fit, bottom aligned.
    if let Some(pb::action::Data::Slide(st)) = &mut pres.cues[0].actions[0].data {
        let el = &mut st
            .presentation
            .as_mut()
            .unwrap()
            .base_slide
            .as_mut()
            .unwrap()
            .elements[0];
        let t = el.element.as_mut().unwrap().text.as_mut().unwrap();
        t.vertical_alignment = 2;
        t.attributes = Some(pb::TextAttributes {
            stroke_width: 6.0,
            stroke_color: Some(color(1.0, 0.0, 0.0)),
            ..Default::default()
        });
        t.shadow = Some(pb::Shadow {
            angle: 315.0,
            offset: 10.0,
            radius: 5.0,
            color: Some(color(0.0, 0.0, 0.0)),
            opacity: 0.5,
            enable: true,
        });
    }
    let out = import_bytes("a.pro", &encode(&pres), &opts()).unwrap();
    let s = &out.presentations[0].groups[0].slides[0];
    let Element::Text(t) = &s.elements[0] else {
        panic!("text expected")
    };
    assert!((t.rect[0] - 0.05).abs() < 1e-4 && (t.rect[1] - 0.1).abs() < 1e-4);
    assert!((t.rect[2] - 0.9).abs() < 1e-4 && (t.rect[3] - 0.8).abs() < 1e-4);
    let r = &t.paragraphs[0].runs[0];
    assert!((r.size - 72.0 / 1080.0).abs() < 1e-4);
    assert!(r.bold);
    assert_eq!(r.color, [255, 255, 255, 255]);
    assert_eq!(r.font.as_deref(), Some("ArialMT"));
    assert_eq!(t.paragraphs[0].align, Some(Align::Center));
    assert_eq!(t.valign, VAlign::Bottom);
    assert_eq!(t.autofit, AutoFit::Shrink);
    let o = t.outline.unwrap();
    assert_eq!(o.color, [255, 0, 0, 255]);
    assert!((o.width - 6.0 / 1080.0).abs() < 1e-5);
    let sh = t.shadow.unwrap();
    assert!(
        sh.dx > 0.0 && sh.dy > 0.0,
        "315 degrees points down and to the right"
    );
    assert_eq!(sh.color[3], 127);
    assert!(out.report.has(Severity::Preserved, "fonts"));
    assert!(out.report.has(Severity::Preserved, "text styling"));
}

#[test]
fn pro7_background_media_notes_and_dropped_actions() {
    let png = tiny_png();
    let mut pres = song("Bg", &[("Verse", &[&["Line"]])], &[]);
    pres.cues[0].actions.push(media_action(
        "file:///Users/me/Pictures/My%20Bg.png",
        "image",
    ));
    pres.cues[0].actions.push(macro_action());
    pres.cues[0]
        .actions
        .push(media_action("/Users/me/Music/loop.mp3", "audio"));
    pres.cues[0].actions[0] = slide_action(
        vec![text_element(
            "T",
            rect(0.0, 0.0, 1920.0, 1080.0),
            rtf(&["Line"], "Arial", 60, (255, 255, 255), false),
        )],
        Some("play softly"),
        Some(color(0.0, 0.0, 0.5)),
    );
    let bundle = zip(&[("My Bg.png", &png), ("Bg.pro", &encode(&pres))], true);
    let out = import_bytes("Bg.probundle", &bundle, &opts()).unwrap();
    let p = &out.presentations[0];
    let s = &p.groups[0].slides[0];
    assert_eq!(s.notes, "play softly");
    let Background::Media { media } = s.background else {
        panic!("media background expected: {:?}", s.background)
    };
    assert_eq!(p.media[media].file_name, "My Bg.png");
    assert_eq!(p.media[media].bytes.as_deref(), Some(png.as_slice()));
    assert_eq!(p.media[media].kind, MediaKind::Image);
    assert!(
        out.report.has(Severity::Dropped, "cues and actions"),
        "macro listed"
    );
    assert!(out.report.has(Severity::Dropped, "audio"));
    let text = out.report.to_text();
    assert!(text.contains("macro action"), "{text}");
    // Media is copied next to the project under the rewritten name.
    let dir = std::env::temp_dir().join(format!("pp-media-{}", std::process::id()));
    assert_eq!(out.write_media(&dir).unwrap(), 1);
    assert_eq!(std::fs::read(dir.join("My Bg.png")).unwrap(), png);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn missing_media_is_kept_as_a_reference_and_reported() {
    let mut pres = song("Bg", &[("Verse", &[&["Line"]])], &[]);
    pres.cues[0]
        .actions
        .push(media_action("/Users/me/Movies/loop.mov", "video"));
    let out = import_bytes("Bg.pro", &encode(&pres), &opts()).unwrap();
    let p = &out.presentations[0];
    assert!(matches!(
        p.groups[0].slides[0].background,
        Background::Media { .. }
    ));
    assert!(p.media[0].bytes.is_none());
    assert_eq!(p.media[0].kind, MediaKind::Video);
    assert!(out.report.has(Severity::Approximated, "media"));
}

#[test]
fn pro7_transition_names_map_and_unknown_ones_are_reported() {
    for (name, want, sev) in [
        ("Fade", "fade", Severity::Approximated),
        ("Dissolve", "fade", Severity::Approximated),
        ("Wipe", "wipe", Severity::Approximated),
        ("Cube", "", Severity::Dropped),
    ] {
        let mut pres = song("T", &[("V", &[&["x"]])], &[]);
        if let Some(pb::action::Data::Slide(st)) = &mut pres.cues[0].actions[0].data {
            st.presentation.as_mut().unwrap().transition = Some(pb::Transition {
                duration: 0.5,
                effect: Some(pb::Effect { name: name.into() }),
            });
        }
        let out = import_bytes("t.pro", &encode(&pres), &opts()).unwrap();
        let tr = &out.presentations[0].groups[0].slides[0].transition;
        if want.is_empty() {
            assert!(tr.is_none());
            assert!(out.report.has(Severity::Dropped, "transitions"));
        } else {
            let tr = tr.as_ref().unwrap();
            assert_eq!(tr.name, want);
            assert_eq!(tr.ms, 500);
            assert!(
                out.report.has(sev, "transitions")
                    || out.report.has(Severity::Preserved, "transitions")
            );
        }
    }
}

#[test]
fn unknown_fields_are_listed_not_lost() {
    let mut bytes = encode(&amazing());
    // Field 99 (varint) and field 15 (a Bible reference, known but not carried over).
    bytes.extend_from_slice(&[0x98, 0x06, 0x07]);
    bytes.extend_from_slice(&[0x7a, 0x02, 0x08, 0x01]);
    let out = import_bytes("u.pro", &bytes, &opts()).unwrap();
    assert!(out.report.has(Severity::Unknown, "document"));
    assert!(out.report.has(Severity::Dropped, "bible reference"));
    assert_eq!(
        out.presentations[0].slide_count(),
        3,
        "known data still imported"
    );
}

#[test]
fn pro6_document() {
    let xml = pro6_song("Amazing Grace", "Amazing grace");
    let out = import_bytes("Amazing.pro6", xml.as_bytes(), &opts()).unwrap();
    let p = &out.presentations[0];
    assert_eq!(p.name, "Amazing Grace");
    assert_eq!(p.ccli.author, "J. Newton");
    assert_eq!(p.arrangements[0].group_ids, vec!["g1", "g1"]);
    assert_eq!(p.groups[0].name, "Verse 1");
    let s = &p.groups[0].slides[0];
    assert_eq!(s.notes, "remember the key");
    assert!(matches!(s.background, Background::Solid { .. }));
    let Element::Text(t) = &s.elements[0] else {
        panic!()
    };
    assert!((t.rect[0] - 0.05).abs() < 1e-4 && (t.rect[3] - 0.8).abs() < 1e-4);
    assert_eq!(t.paragraphs[0].runs[0].text, "Amazing grace");
    assert_eq!(
        t.paragraphs[0].runs[0].font.as_deref(),
        Some("Helvetica-Bold")
    );
    assert_eq!(t.outline.unwrap().color, [255, 0, 0, 255]);
    let sh = t.shadow.unwrap();
    assert!(
        sh.dx > 0.0 && sh.dy > 0.0,
        "Cocoa offset {{4,-4}} is right and down"
    );
    assert_eq!(t.valign, VAlign::Middle);
}

#[test]
fn proplaylist_resolves_embedded_songs_in_order() {
    let a = encode(&song("First", &[("V", &[&["one"]])], &[]));
    let b = encode(&song("Second", &[("V", &[&["two"]])], &[]));
    let data = playlist_data(
        "Sunday",
        &[
            ("Welcome", ""),
            ("First", "First.pro"),
            ("Second", "Second.pro"),
            ("Ghost", "Ghost.pro"),
        ],
    );
    let z = zip(
        &[("data", &data), ("First.pro", &a), ("Second.pro", &b)],
        false,
    );
    let out = import_bytes("Sunday.proplaylist", &z, &opts()).unwrap();
    assert_eq!(out.presentations.len(), 2);
    assert_eq!(out.playlists.len(), 1, "the PLAYLIST root is unwrapped");
    let pl = &out.playlists[0];
    assert_eq!(pl.name, "Sunday");
    assert_eq!(pl.entries.len(), 4);
    assert!(matches!(&pl.entries[0], PlaylistEntry::Header { name } if name == "Welcome"));
    assert!(matches!(
        &pl.entries[1],
        PlaylistEntry::Presentation { index: 0, .. }
    ));
    assert!(matches!(
        &pl.entries[2],
        PlaylistEntry::Presentation { index: 1, .. }
    ));
    assert!(
        matches!(&pl.entries[3], PlaylistEntry::MissingPresentation { name } if name == "Ghost")
    );
    assert!(out.report.has(Severity::Approximated, "playlists"));
}

#[test]
fn folder_scan_imports_a_library_and_resolves_playlists_and_media() {
    let dir = std::env::temp_dir().join(format!("pp-lib-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Songs/Sub")).unwrap();
    std::fs::create_dir_all(dir.join("Media")).unwrap();
    std::fs::write(dir.join("Media/sunrise.png"), tiny_png()).unwrap();
    let mut with_bg = song("Dawn", &[("V", &[&["light"]])], &[]);
    with_bg.cues[0]
        .actions
        .push(media_action("/Users/me/Pictures/sunrise.png", "image"));
    std::fs::write(dir.join("Songs/Dawn.pro"), encode(&with_bg)).unwrap();
    std::fs::write(dir.join("Songs/Sub/Grace.pro"), encode(&amazing())).unwrap();
    std::fs::write(dir.join("Songs/Old.pro6"), pro6_song("Old Song", "old")).unwrap();
    std::fs::write(
        dir.join("Songs/Broken.pro"),
        b"\xff\xff\xff not protobuf at all",
    )
    .unwrap();
    std::fs::write(dir.join("Songs/.hidden.pro"), encode(&amazing())).unwrap();
    std::fs::write(dir.join("notes.txt"), "ignored").unwrap();
    let data = playlist_data("Service", &[("Dawn", "Dawn.pro"), ("Grace", "Grace.pro")]);
    std::fs::write(
        dir.join("Service.proplaylist"),
        zip(&[("data", &data)], false),
    )
    .unwrap();

    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let s2 = seen.clone();
    let o = ImportOptions {
        progress: Some(std::sync::Arc::new(move |d, t, n| {
            s2.lock().unwrap().push((d, t, n.to_owned()))
        })),
    };
    let out = import_path(&dir, &o).unwrap();
    assert_eq!(
        out.presentations.len(),
        3,
        "hidden and unrelated files skipped, broken one reported"
    );
    assert_eq!(out.report.files_failed, 1);
    assert!(out.report.has(Severity::Failed, "file"));
    let dawn = out.presentations.iter().find(|p| p.name == "Dawn").unwrap();
    assert!(
        dawn.media[0].bytes.is_some(),
        "media found in the library's Media folder"
    );
    let pl = &out.playlists[0];
    assert!(
        pl.entries
            .iter()
            .all(|e| matches!(e, PlaylistEntry::Presentation { .. })),
        "{:?}",
        pl.entries
    );
    let p = seen.lock().unwrap();
    assert!(
        p.len() >= 2 && p.last().unwrap().0 == p.last().unwrap().1,
        "progress reaches the total"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn symlinks_are_not_followed_and_documents_cannot_escape_the_library() {
    let dir = std::env::temp_dir().join(format!("pp-esc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let secret = std::env::temp_dir().join(format!("pp-secret-{}.png", std::process::id()));
    std::fs::write(&secret, b"secret").unwrap();
    let mut pres = song("E", &[("V", &[&["x"]])], &[]);
    pres.cues[0]
        .actions
        .push(media_action(&secret.display().to_string(), "image"));
    pres.cues[0]
        .actions
        .push(media_action("../../etc/hosts.png", "image"));
    std::fs::write(dir.join("E.pro"), encode(&pres)).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&secret, dir.join("link.pro")).unwrap();
    let out = import_path(&dir, &opts()).unwrap();
    assert_eq!(out.presentations.len(), 1);
    assert!(
        out.presentations[0].media.iter().all(|m| m.bytes.is_none()),
        "absolute and parent paths are never read"
    );
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(secret);
}

#[test]
fn unsupported_and_empty_inputs() {
    assert!(import_bytes("notes.txt", b"hello", &opts()).is_err());
    let out = import_bytes("empty.pro", b"", &opts()).unwrap();
    assert_eq!(out.report.files_failed, 1);
    let out = import_bytes(
        "x.probundle",
        &zip(&[("readme.txt", b"hi")], false),
        &opts(),
    )
    .unwrap();
    assert!(out.report.has(Severity::Failed, "file"));
}

#[test]
fn report_text_lists_every_severity() {
    let mut pres = amazing();
    pres.cues[0].actions.push(macro_action());
    let out = import_bytes("a.pro", &encode(&pres), &opts()).unwrap();
    let t = out.report.to_text();
    assert!(t.contains("Not carried over"));
    assert!(t.contains("Preserved"));
    assert!(out.report.count(Severity::Preserved) > 0);
    let json = serde_json::to_string(&out.report).unwrap();
    let back: studio_import_propresenter::ImportReport = serde_json::from_str(&json).unwrap();
    assert_eq!(back, out.report);
}
