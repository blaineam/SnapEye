use studio_slides::project::*;
use studio_slides::songs::*;
use studio_slides::*;

const OL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<song xmlns="http://openlyrics.info/namespace/2009/song" version="0.8">
 <properties>
  <titles><title>Test Song</title></titles>
  <authors><author>A. Writer</author></authors>
  <ccliNo>12345</ccliNo><copyright>Public Domain</copyright>
  <verseOrder>v1 c v2 c</verseOrder>
 </properties>
 <lyrics>
  <verse name="v1"><lines>Line one<br/>Line two</lines></verse>
  <verse name="c"><lines>Chorus a<br/>Chorus b</lines></verse>
  <verse name="v2"><lines>Second one<br/>Second two</lines></verse>
 </lyrics>
</song>"#;

#[test]
fn openlyrics_import_and_arrangement() {
    let s = parse_openlyrics(OL).unwrap();
    assert_eq!(s.title, "Test Song");
    assert_eq!(s.ccli_number.as_deref(), Some("12345"));
    assert_eq!(s.sections.len(), 3);
    assert_eq!(s.sections[0].parts[0], vec!["Line one", "Line two"]);
    let order: Vec<&str> = s
        .ordered_sections()
        .iter()
        .map(|x| x.key.as_str())
        .collect();
    assert_eq!(order, ["v1", "c", "v2", "c"]);
    assert_eq!(s.to_slides(&Look::plain("p"), 4).len(), 4);
    assert!(parse_openlyrics("<notasong/>").is_err());
    assert!(parse_openlyrics("garbage").is_err());
}

#[test]
fn plain_text_songs() {
    let s = parse_plain(
        "My Song\nccli: 777\nauthor: Me\n\n[Verse 1]\na\nb\n\nc\nd\n[Chorus]\ne\nf\n[Verse 2]\ng",
    );
    assert_eq!(s.ccli_number.as_deref(), Some("777"));
    assert_eq!(s.authors, vec!["Me"]);
    let keys: Vec<_> = s.sections.iter().map(|x| x.key.as_str()).collect();
    assert_eq!(keys, ["v1", "c", "v2"]);
    assert_eq!(s.sections[0].parts, vec![vec!["a", "b"], vec!["c", "d"]]);
    // long parts split into more slides
    assert_eq!(s.to_slides(&Look::plain("p"), 1).len(), 4 + 2 + 1);
}

#[test]
fn project_round_trips_and_migrates_and_refuses_newer() {
    let mut lib = Library::default();
    let song = parse_plain("S\n[Verse 1]\nx");
    lib.log_usage(&song, 100);
    lib.songs.push(song);
    lib.looks.push(Look::plain("L"));
    let mut deck = Deck {
        id: "d".into(),
        title: "D".into(),
        aspect: 16.0 / 9.0,
        ..Default::default()
    };
    let mut sl = Slide::new("s1");
    sl.elements.push(Element::Picture(Picture {
        rect: Rect::FULL,
        image: ImageData {
            name: "i.png".into(),
            bytes: vec![1, 2, 3, 255],
        },
        fit: ImageFit::Contain,
        opacity: 1.0,
        crop: None,
    }));
    deck.slides.push(sl);
    lib.decks.push(deck);
    let json = to_json(&lib);
    assert_eq!(from_json(&json).unwrap(), lib);

    let v1 = r#"{"version":1,"songs":[{"id":"o","title":"Old","lyrics":"a\nb\n\nc"}]}"#;
    let old = from_json(v1).unwrap();
    assert_eq!(
        old.songs[0].sections[0].parts,
        vec![vec!["a", "b"], vec!["c"]]
    );

    let future = format!(r#"{{"version":{}}}"#, CURRENT_VERSION + 1);
    assert!(matches!(
        from_json(&future),
        Err(ProjectError::TooNew { .. })
    ));
    assert!(matches!(from_json("nope"), Err(ProjectError::Parse(_))));
}

#[test]
fn usage_report_counts_and_quotes() {
    let mut lib = Library::default();
    let a = Song {
        id: "a".into(),
        title: "Song, The".into(),
        ccli_number: Some("1".into()),
        ..Default::default()
    };
    lib.log_usage(&a, 1);
    lib.log_usage(&a, 2);
    assert_eq!(
        lib.usage_csv(),
        "title,license_number,times_used\n\"Song, The\",1,2\n"
    );
    assert!(LICENCE_NOTICE.contains("does not hold a licence"));
}
