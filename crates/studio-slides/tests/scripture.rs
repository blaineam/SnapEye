use studio_slides::scripture::*;
use studio_slides::*;

#[test]
fn references_parse_in_the_ways_people_type_them() {
    let r = parse_reference("1 Cor 13").unwrap();
    assert_eq!((r.book, r.chapter, r.ranges.len()), ("1CO", 13, 0));
    let r = parse_reference("Gen 1:1-3,5").unwrap();
    assert_eq!(r.ranges, vec![(1, 3), (5, 5)]);
    assert_eq!(
        parse_reference("ps. 23:1\u{2013}6").unwrap().ranges,
        vec![(1, 6)]
    );
    assert_eq!(parse_reference("Song of Solomon 2:4").unwrap().book, "SOL");
    assert_eq!(parse_reference("jn 1:1").unwrap().book, "JOH");
    assert_eq!(
        parse_reference("Hezekiah 1:1"),
        Err(RefError::UnknownBook("Hezekiah".into()))
    );
    assert!(matches!(
        parse_reference("John"),
        Err(RefError::Malformed(_))
    ));
    assert!(matches!(
        parse_reference("John 3:9-2"),
        Err(RefError::Malformed(_))
    ));
}

#[test]
fn lookup_ranges_and_slides() {
    let psalm: String = (1..=6)
        .map(|v| format!("PSA 23:{v} verse {v} text\n"))
        .collect();
    let web = &Translation::from_vpl("web", "Mine", "Licensed", &psalm).unwrap();
    let r = parse_reference("Psalm 23:1-6").unwrap();
    assert_eq!(web.lookup(&r).len(), 6);
    assert_eq!(Translation::label(&r), "Psalms 23:1-6");
    let slides = web.to_slides(&r, &Look::plain("p"), 2);
    assert_eq!(slides.len(), 3);
    assert_eq!(slides[0].label, "Psalms 23:1-2");
    assert!(web
        .lookup(&parse_reference("Psalm 999").unwrap())
        .is_empty());
    // whole chapter
    assert_eq!(web.lookup(&parse_reference("Psalm 23").unwrap()).len(), 6);
}

#[test]
fn a_users_own_translation_can_be_added() {
    let mine =
        "GEN 1:1 In the beginning my licensed words\nGEN 1:2 Second verse\n\nJOH 3:16 Sixteen";
    let t = Translation::from_vpl("mine", "My Licensed Version", "Licensed to my church", mine)
        .unwrap();
    assert_eq!(
        t.lookup(&parse_reference("Gen 1:2").unwrap())[0].text,
        "Second verse"
    );
    assert_eq!(
        Translation::from_vpl("x", "x", "x", "").unwrap_err(),
        ImportError::Empty
    );
    assert_eq!(
        Translation::from_vpl("x", "x", "x", "GEN 1:1 ok\nnonsense").unwrap_err(),
        ImportError::BadLine { line: 2 }
    );
    assert!(matches!(
        Translation::from_vpl("x", "x", "x", "ZZZ 1:1 hi"),
        Err(ImportError::UnknownBook { line: 1, .. })
    ));
}
