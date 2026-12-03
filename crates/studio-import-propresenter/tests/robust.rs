//! Edge-case corpus, mutation fuzzing and property tests: malformed input never panics or hangs.

use proptest::prelude::*;
use studio_import_propresenter::fixtures::*;
use studio_import_propresenter::ir::*;
use studio_import_propresenter::{import_bytes, pb, rtf, ImportOptions, Severity};

fn opts() -> ImportOptions {
    ImportOptions::default()
}

fn seeds() -> Vec<(&'static str, Vec<u8>)> {
    let pro = encode(&song(
        "Seed",
        &[("Verse", &[&["one", "two"]]), ("Chorus", &[&["three"]])],
        &[("Default", &["Verse", "Chorus"])],
    ));
    let data = playlist_data("S", &[("H", ""), ("Seed", "Seed.pro")]);
    vec![
        ("a.pro", pro.clone()),
        ("a.pro6", pro6_song("T", "lyrics").into_bytes()),
        (
            "a.probundle",
            zip(&[("bg.png", &tiny_png()), ("Seed.pro", &pro)], true),
        ),
        (
            "a.proplaylist",
            zip(&[("data", &data), ("Seed.pro", &pro)], false),
        ),
    ]
}

/// Deterministic xorshift so a failure reproduces.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn mutation_fuzz_never_panics() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for (name, seed) in seeds() {
        for _ in 0..1500 {
            let mut b = seed.clone();
            let n = 1 + (rng.next() % 6) as usize;
            for _ in 0..n {
                if b.is_empty() {
                    break;
                }
                let i = (rng.next() as usize) % b.len();
                match rng.next() % 4 {
                    0 => b[i] ^= 1 << (rng.next() % 8),
                    1 => b[i] = rng.next() as u8,
                    2 => b.truncate(i),
                    _ => {
                        let extra = (rng.next() % 16) as usize;
                        for _ in 0..extra {
                            b.insert(i.min(b.len()), rng.next() as u8);
                        }
                    }
                }
            }
            let _ = import_bytes(name, &b, &opts());
        }
    }
}

#[test]
fn every_truncation_of_every_format_is_handled() {
    for (name, seed) in seeds() {
        for len in 0..seed.len().min(1200) {
            let _ = import_bytes(name, &seed[..len], &opts());
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn arbitrary_bytes_never_panic(b in proptest::collection::vec(any::<u8>(), 0..600), ext in 0usize..6) {
        let name = ["x.pro", "x.pro6", "x.probundle", "x.proplaylist", "x.pro6plx", "x"][ext];
        let _ = import_bytes(name, &b, &opts());
    }

    #[test]
    fn arbitrary_rtf_never_panics(s in "[\\\\{}a-z0-9 '*;\\n-]{0,300}") {
        let doc = format!("{{\\rtf1{s}");
        let _ = rtf::parse(doc.as_bytes());
    }

    #[test]
    fn arbitrary_xml_never_panics(s in "[<>/a-zA-Z =\"0-9{}|]{0,300}") {
        let _ = import_bytes("x.pro6", format!("<RVPresentationDocument {s}").as_bytes(), &opts());
    }

    #[test]
    fn lyrics_survive_the_rtf_round_trip(lines in proptest::collection::vec("[a-zA-Z0-9 ,.'éüñ日本語 \\\\{}]{1,40}", 1..5)) {
        let refs: Vec<&str> = lines.iter().map(|s| s.as_str()).collect();
        let paras = rtf::parse(&rtf(&refs, "Arial", 40, (1, 2, 3), false));
        let got: Vec<String> = paras.iter().map(|p| p.text()).collect();
        let want: Vec<String> = lines.iter().map(|l| l.trim_end().to_owned()).collect();
        let got_trim: Vec<String> = got.iter().map(|g| g.trim_end().to_owned()).collect();
        prop_assert_eq!(got_trim.len(), want.len());
        for (g, w) in got_trim.iter().zip(&want) {
            prop_assert_eq!(g.trim_start(), w.trim_start());
        }
    }
}

#[test]
fn unicode_lyrics_survive() {
    let lines = [
        "Я верю в Тебя",
        "主は我が羊飼い",
        "🎶 Hallelujah 🎶",
        "שלום עליכם",
        "e\u{301}clair",
    ];
    let p = song("U", &[("V", &[&lines])], &[]);
    let out = import_bytes("u.pro", &encode(&p), &opts()).unwrap();
    let Element::Text(t) = &out.presentations[0].groups[0].slides[0].elements[0] else {
        panic!()
    };
    let got: Vec<String> = t
        .paragraphs
        .iter()
        .map(|p| p.runs.iter().map(|r| r.text.clone()).collect())
        .collect();
    assert_eq!(got, lines);
}

#[test]
fn huge_presentation_imports_in_reasonable_time() {
    let slides: Vec<Vec<&str>> = (0..60).map(|_| vec!["la la la", "la la"]).collect();
    let refs: Vec<&[&str]> = slides.iter().map(|s| s.as_slice()).collect();
    let groups: Vec<(String, Vec<&[&str]>)> =
        (0..100).map(|i| (format!("G{i}"), refs.clone())).collect();
    let g: Vec<(&str, &[&[&str]])> = groups
        .iter()
        .map(|(n, s)| (n.as_str(), s.as_slice()))
        .collect();
    let p = song("Huge", &g, &[]);
    let bytes = encode(&p);
    let t = std::time::Instant::now();
    let out = import_bytes("huge.pro", &bytes, &opts()).unwrap();
    assert_eq!(out.presentations[0].slide_count(), 6000);
    assert!(t.elapsed().as_secs() < 20, "took {:?}", t.elapsed());
    // Identical report lines are merged, so the report stays small.
    assert!(
        out.report.items.len() < 50,
        "{} items",
        out.report.items.len()
    );
}

#[test]
fn empty_and_odd_structures() {
    // No cues, no groups.
    let out = import_bytes(
        "e.pro",
        &encode(&pb::Presentation {
            name: "E".into(),
            ..Default::default()
        }),
        &opts(),
    )
    .unwrap();
    assert_eq!(out.presentations[0].slide_count(), 0);

    // Arrangement with no groups plays everything in order.
    let p = song(
        "A",
        &[("V", &[&["x"]]), ("C", &[&["y"]])],
        &[("Empty", &[])],
    );
    let out = import_bytes("a.pro", &encode(&p), &opts()).unwrap();
    assert_eq!(out.presentations[0].play_order().len(), 2);

    // Arrangement naming a missing group, group listing a missing cue, cue in no group.
    let mut p = song("B", &[("V", &[&["x"]])], &[("Bad", &["V", "Nope"])]);
    p.cue_groups[0].cue_identifiers.push(pb::Uuid {
        string: "missing".into(),
    });
    p.cues.push(cue(
        "orphan",
        "",
        vec![slide_action(
            vec![text_element(
                "T",
                rect(0.0, 0.0, 10.0, 10.0),
                rtf(&["orphan"], "A", 20, (0, 0, 0), false),
            )],
            None,
            None,
        )],
    ));
    let out = import_bytes("b.pro", &encode(&p), &opts()).unwrap();
    let pres = &out.presentations[0];
    assert_eq!(pres.groups.last().unwrap().name, "Ungrouped");
    assert!(out.report.has(Severity::Approximated, "arrangements"));
    assert!(out.report.has(Severity::Approximated, "slides"));
    assert!(out.report.has(Severity::Approximated, "groups"));

    // Duplicate group ids and a text element without any font table.
    let mut p = song("C", &[("V", &[&["x"]]), ("V", &[&["y"]])], &[]);
    p.cues[0].actions[0] = slide_action(
        vec![text_element(
            "T",
            rect(0.0, 0.0, 100.0, 100.0),
            b"{\\rtf1 plain text}".to_vec(),
        )],
        None,
        None,
    );
    let out = import_bytes("c.pro", &encode(&p), &opts()).unwrap();
    let Element::Text(t) = &out.presentations[0].groups[0].slides[0].elements[0] else {
        panic!()
    };
    assert_eq!(
        t.paragraphs[0].runs[0].font, None,
        "missing font stays unset, the engine substitutes"
    );
    assert!(t.paragraphs[0].runs[0].size > 0.0);
}

#[test]
fn nested_playlists_and_folders() {
    let inner = pb::Playlist {
        name: "Inner".into(),
        children_type: Some(pb::playlist::ChildrenType::Items(pb::PlaylistItems {
            items: vec![],
        })),
        ..Default::default()
    };
    let folder = pb::Playlist {
        name: "Folder".into(),
        r#type: 2,
        children_type: Some(pb::playlist::ChildrenType::Playlists(pb::PlaylistArray {
            playlists: vec![inner],
        })),
        ..Default::default()
    };
    let root = pb::Playlist {
        name: "PLAYLIST".into(),
        children_type: Some(pb::playlist::ChildrenType::Playlists(pb::PlaylistArray {
            playlists: vec![folder],
        })),
        ..Default::default()
    };
    use prost::Message;
    let z = zip(&[("data", &root.encode_to_vec())], false);
    let out = import_bytes("n.proplaylist", &z, &opts()).unwrap();
    assert_eq!(out.playlists[0].name, "Folder");
    assert_eq!(out.playlists[0].children[0].name, "Inner");
}

#[test]
fn zip_bombs_and_hostile_xml_are_refused_not_expanded() {
    // Billion-laughs style DTD is rejected outright.
    let xml = "<?xml version=\"1.0\"?><!DOCTYPE x [<!ENTITY a \"aaaa\"><!ENTITY b \"&a;&a;&a;&a;\">]><RVPresentationDocument>&b;</RVPresentationDocument>";
    let out = import_bytes("x.pro6", xml.as_bytes(), &opts()).unwrap();
    assert_eq!(out.report.files_failed, 1);
    // Very deep XML does not overflow the stack.
    let deep = format!(
        "<RVPresentationDocument>{}{}</RVPresentationDocument>",
        "<a>".repeat(50_000),
        "</a>".repeat(50_000)
    );
    let _ = import_bytes("x.pro6", deep.as_bytes(), &opts());
    // Deeply nested protobuf (a message that nests itself) terminates.
    let mut b = vec![0x0au8, 0];
    for _ in 0..5000 {
        let mut n = vec![0x0a];
        let mut l = b.len();
        loop {
            n.push(if l > 127 {
                (l & 127) as u8 | 128
            } else {
                l as u8
            });
            l >>= 7;
            if l == 0 {
                break;
            }
        }
        n.extend_from_slice(&b);
        b = n;
        if b.len() > 200_000 {
            break;
        }
    }
    let _ = import_bytes("x.pro", &b, &opts());
}
