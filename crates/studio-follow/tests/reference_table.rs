//! A large table of spoken and written forms of reference citations (book chapter:verse).
use studio_follow::reference::{find_references, Reference};

fn first(s: &str) -> Option<String> {
    find_references(s).first().map(|f| f.reference.display())
}

#[test]
fn spoken_and_written_forms() {
    let table: &[(&str, &str)] = &[
        ("turn to John chapter 3 verse 16", "John 3:16"),
        (
            "turn with me to John chapter three verse sixteen",
            "John 3:16",
        ),
        ("John three sixteen", "John 3:16"),
        ("John 3:16", "John 3:16"),
        ("john three colon sixteen", "John 3:16"),
        (
            "first Corinthians thirteen four through seven",
            "1 Corinthians 13:4-7",
        ),
        ("first corinthians 13:4-7", "1 Corinthians 13:4-7"),
        (
            "one corinthians thirteen verse four to seven",
            "1 Corinthians 13:4-7",
        ),
        ("second Corinthians five seventeen", "2 Corinthians 5:17"),
        ("2 Corinthians 5:17", "2 Corinthians 5:17"),
        ("third John verse four", "3 John 1:4"),
        ("Jude verse twenty four", "Jude 1:24"),
        ("Jude twenty four and twenty five", "Jude 1:24-25"),
        ("Obadiah verse fifteen", "Obadiah 1:15"),
        ("Philemon verse six", "Philemon 1:6"),
        ("Psalm twenty three", "Psalms 23"),
        ("Psalm 23", "Psalms 23"),
        ("Psalms twenty three verse one", "Psalms 23:1"),
        (
            "Psalm one hundred nineteen verse one oh five",
            "Psalms 119:105",
        ),
        ("Psalm one hundred and nineteen verse 105", "Psalms 119:105"),
        ("Psalm one nineteen", "Psalms 119"),
        ("Psalm one hundred fifty", "Psalms 150"),
        ("Psalm 139 verses 13 through 16", "Psalms 139:13-16"),
        ("Romans eight twenty eight", "Romans 8:28"),
        (
            "Romans chapter eight verse twenty eight through thirty",
            "Romans 8:28-30",
        ),
        ("Romans 8:28-30", "Romans 8:28-30"),
        ("let's read Genesis chapter one verse one", "Genesis 1:1"),
        ("Genesis one one through three", "Genesis 1:1-3"),
        ("Exodus twenty verse three", "Exodus 20:3"),
        ("Deuteronomy six four through nine", "Deuteronomy 6:4-9"),
        ("Joshua one nine", "Joshua 1:9"),
        ("Isaiah fifty three verse five", "Isaiah 53:5"),
        ("Isaiah forty verse thirty one", "Isaiah 40:31"),
        ("Jeremiah twenty nine eleven", "Jeremiah 29:11"),
        ("Proverbs three five and six", "Proverbs 3:5-6"),
        ("Proverbs chapter thirty one", "Proverbs 31"),
        ("Matthew five three through twelve", "Matthew 5:3-12"),
        ("Matthew twenty eight nineteen", "Matthew 28:19"),
        ("Mark chapter sixteen verse fifteen", "Mark 16:15"),
        ("Luke chapter two", "Luke 2"),
        ("Luke two verse eight", "Luke 2:8"),
        ("Acts chapter two verse one", "Acts 2:1"),
        ("Acts twenty verse thirty five", "Acts 20:35"),
        ("Hebrews eleven one", "Hebrews 11:1"),
        ("Hebrews chapter eleven verse six", "Hebrews 11:6"),
        ("James one five", "James 1:5"),
        ("first Peter five seven", "1 Peter 5:7"),
        ("second Peter three nine", "2 Peter 3:9"),
        ("first John one nine", "1 John 1:9"),
        ("1 John 4:8", "1 John 4:8"),
        ("Revelation twenty one four", "Revelation 21:4"),
        ("Revelations three twenty", "Revelation 3:20"),
        (
            "Revelation chapter twenty two verse twenty one",
            "Revelation 22:21",
        ),
        ("Song of Solomon two four", "Song of Solomon 2:4"),
        ("Song of Songs eight six", "Song of Solomon 8:6"),
        ("first Samuel sixteen seven", "1 Samuel 16:7"),
        ("second Samuel seven sixteen", "2 Samuel 7:16"),
        ("first Kings eighteen twenty one", "1 Kings 18:21"),
        ("second Chronicles seven fourteen", "2 Chronicles 7:14"),
        ("1 Chronicles 16:34", "1 Chronicles 16:34"),
        ("Ephesians two eight through ten", "Ephesians 2:8-10"),
        (
            "Galatians five twenty two and twenty three",
            "Galatians 5:22-23",
        ),
        ("Philippians four thirteen", "Philippians 4:13"),
        ("Philippians chapter four verse six", "Philippians 4:6"),
        ("Colossians three twelve", "Colossians 3:12"),
        (
            "first Thessalonians five sixteen through eighteen",
            "1 Thessalonians 5:16-18",
        ),
        ("second Timothy three sixteen", "2 Timothy 3:16"),
        ("Titus two eleven", "Titus 2:11"),
        ("Micah six eight", "Micah 6:8"),
        ("Habakkuk two four", "Habakkuk 2:4"),
        ("Lamentations three twenty two", "Lamentations 3:22"),
        ("Ecclesiastes three one", "Ecclesiastes 3:1"),
        ("Malachi three ten", "Malachi 3:10"),
        ("Zephaniah three seventeen", "Zephaniah 3:17"),
        ("Nehemiah eight ten", "Nehemiah 8:10"),
        ("Ezekiel thirty six twenty six", "Ezekiel 36:26"),
        ("Daniel three seventeen", "Daniel 3:17"),
        ("Leviticus nineteen eighteen", "Leviticus 19:18"),
        (
            "Numbers six twenty four through twenty six",
            "Numbers 6:24-26",
        ),
        ("Job chapter thirty eight verse four", "Job 38:4"),
        ("Esther four fourteen", "Esther 4:14"),
        ("Ruth one sixteen", "Ruth 1:16"),
        ("Judges six twelve", "Judges 6:12"),
        ("In Romans 12:2 Paul says", "Romans 12:2"),
        ("open your copy to Matthew 6:33", "Matthew 6:33"),
        ("Gen 1:1", "Genesis 1:1"),
        ("Rom 5:8", "Romans 5:8"),
        ("Heb 12:1-2", "Hebrews 12:1-2"),
        ("Jn 1:1", "John 1:1"),
        ("Matt 11:28", "Matthew 11:28"),
        ("one hundred twenty one", ""),
    ];
    let mut bad = vec![];
    for (said, want) in table {
        let got = first(said).unwrap_or_default();
        if &got != want {
            bad.push(format!("{said:?}: got {got:?}, want {want:?}"));
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {} wrong:\n{}",
        bad.len(),
        table.len(),
        bad.join("\n")
    );
}

#[test]
fn ordinary_talk_is_not_a_reference() {
    for s in [
        "mark my words it will be fine",
        "I have a job for you to do",
        "we will see numbers this week",
        "take it for four hours",
        "the acts of kindness were great",
        "John went to the shop and bought three apples",
        "James has two sons",
        "page forty two",
        "Psalm",
        "John",
        "Genesis chapter",
        "turn to the person next to you",
    ] {
        let f = find_references(s);
        assert!(
            f.is_empty(),
            "{s:?} parsed as {:?}",
            f.iter().map(|x| x.reference.display()).collect::<Vec<_>>()
        );
    }
}

#[test]
fn chapter_beyond_the_book_is_rejected() {
    assert!(find_references("John thirty four sixteen").is_empty());
}

#[test]
fn partial_references_resolve_against_context() {
    let ctx = find_references("turn to Romans chapter eight")
        .remove(0)
        .reference;
    let v = find_references("verse twenty eight").remove(0).reference;
    assert_eq!(v.resolve(&ctx).display(), "Romans 8:28");
    let c = find_references("chapter twelve verse two")
        .remove(0)
        .reference;
    let mut want = c.resolve(&ctx);
    want.verse = Some(2);
    assert_eq!(want.display(), "Romans 12:2");
}

#[test]
fn verse_ranges_cover_spoken_verses() {
    let slide = Reference::new(45, 8, 28, Some(30));
    assert!(slide.covers(&Reference::new(45, 8, 29, None)));
    assert!(slide.covers(&Reference::new(45, 8, 28, Some(30))));
    assert!(!slide.covers(&Reference::new(45, 8, 31, None)));
    assert!(!slide.covers(&Reference::new(46, 8, 29, None)));
    let whole_chapter = Reference {
        book: Some(studio_follow::reference::Book(45)),
        chapter: Some(8),
        verse: None,
        verse_end: None,
    };
    assert!(whole_chapter.covers(&Reference::new(45, 8, 1, None)));
}

#[test]
fn lead_in_is_noticed() {
    let f = find_references("everybody turn to John 3:16 now");
    assert!(f[0].lead_in);
}
