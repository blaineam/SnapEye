use studio_slides::detect::*;
use studio_slides::*;

fn slide(id: &str, lines: &[&str], notes: &str) -> Slide {
    let mut s = Slide::new(id);
    s.elements.push(Element::Text(TextBox::new(
        Rect::FULL,
        lines.iter().map(|l| Paragraph::plain(*l)).collect(),
    )));
    s.notes = notes.into();
    s
}

fn deck(slides: Vec<Slide>) -> Deck {
    Deck {
        id: "d".into(),
        title: "D".into(),
        slides,
        ..Default::default()
    }
}

#[test]
fn song_labels_repeats_and_groups_are_read_from_the_slides() {
    let d = deck(vec![
        slide("a", &["Welcome to the show", "Please silence phones"], ""),
        slide(
            "s1",
            &["Verse 1", "Amazing grace how sweet", "That saved a wretch"],
            "",
        ),
        slide(
            "s2",
            &["Chorus", "My chains are gone", "I've been set free"],
            "",
        ),
        slide(
            "s3",
            &["Verse 2", "Twas grace that taught", "My heart to fear"],
            "",
        ),
        slide("s4", &["My chains are gone", "I've been set free"], ""),
        slide(
            "t",
            &["Today's message", "Faith that moves"],
            "Start with the story",
        ),
    ]);
    let s = detect(&d);
    assert_eq!(s[0].kind, SectionKind::Text);
    assert_eq!(
        (s[1].kind, s[1].label.as_str()),
        (SectionKind::Verse, "Verse 1")
    );
    assert_eq!(
        s[1].lines,
        vec!["Amazing grace how sweet", "That saved a wretch"],
        "label line is removed"
    );
    assert_eq!(s[2].kind, SectionKind::Chorus);
    assert_eq!(
        s[4].kind,
        SectionKind::Chorus,
        "the unlabelled repeat is the chorus again"
    );
    assert_eq!(s[4].repeat_of, Some(2));
    assert!(
        !s[4].guessed,
        "its label came from the earlier labelled chorus"
    );
    assert!(
        s[1].group == s[2].group && s[2].group == s[3].group && s[3].group == s[4].group,
        "one song"
    );
    assert_ne!(s[0].group, s[1].group);
    assert_ne!(s[5].group, s[4].group);
    assert_eq!(s[5].notes, "Start with the story");
    let f = follow_sections(&s);
    assert_eq!(
        f.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(),
        ["s1", "s2", "s3", "s4"]
    );
}

#[test]
fn an_unlabelled_repeated_slide_is_guessed_to_be_a_chorus() {
    let d = deck(vec![
        slide("x", &["la la la", "la la"], ""),
        slide("y", &["something else", "entirely"], ""),
        slide("z", &["la la la", "la la"], ""),
    ]);
    let s = detect(&d);
    assert_eq!(s[2].kind, SectionKind::Chorus);
    assert!(s[2].guessed);
    assert_eq!(s[0].kind, SectionKind::Chorus, "the first showing too");
}

#[test]
fn scripture_references_and_text_are_found() {
    assert_eq!(
        find_references("Read John 3:16-18 and 1 Cor 13:4-7 today."),
        vec!["John 3:16-18", "1 Cor 13:4-7"]
    );
    assert_eq!(
        find_references("Song of Solomon 2:4"),
        vec!["Song of Solomon 2:4"]
    );
    assert_eq!(
        find_references("Ps. 23:1\u{2013}6"),
        vec!["Ps 23:1\u{2013}6"]
    );
    assert!(find_references("At 3:30 we meet in Room 4").is_empty());
    assert!(find_references("Hezekiah 1:1").is_empty());
    let d = deck(vec![slide(
        "v",
        &["For God so loved the world", "John 3:16"],
        "Pause here",
    )]);
    let s = detect(&d);
    assert_eq!(s[0].kind, SectionKind::Scripture);
    assert_eq!(s[0].reference.as_deref(), Some("John 3:16"));
    let sp = speech_slides(&d, &s);
    assert_eq!(sp[0].reference.as_deref(), Some("John 3:16"));
    assert!(sp[0].text.contains("so loved") && sp[0].notes == "Pause here");
    assert_eq!(pretty_reference("1 Cor 13:4-7"), "1 Corinthians 13:4-7");
}

#[test]
fn slide_names_and_blank_slides() {
    let mut a = slide("a", &["line one", "line two"], "");
    a.group = "Bridge".into();
    let b = Slide::new("b");
    let s = detect(&deck(vec![a, b]));
    assert_eq!(s[0].kind, SectionKind::Bridge);
    assert_eq!(s[1].kind, SectionKind::Blank);
}
