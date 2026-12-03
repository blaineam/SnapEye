mod common;
use common::*;
use std::path::PathBuf;
use studio_slides::import::flatten::*;
use studio_slides::render::render_slide;
use studio_slides::*;

fn decks() -> PathBuf {
    std::env::var("SLIDES_DECKS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/decks"))
}

#[test]
fn pdf_pages_become_picture_slides() {
    let bytes = std::fs::read(decks().join("text.pdf")).unwrap();
    let d = pdf_to_deck(&bytes, "Text", 640).unwrap();
    assert_eq!(d.slides.len(), 2);
    assert!((d.aspect - 16.0 / 9.0).abs() < 0.01);
    let Element::Picture(p) = &d.slides[0].elements[0] else {
        panic!()
    };
    let page = Frame::from_png(&p.image.bytes).unwrap();
    assert_eq!((page.width, page.height), (640, 360));
    assert_eq!(page.px(2, 2), [255, 255, 255, 255], "white paper");
    let dark = page
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] < 80)
        .count();
    assert!(dark > 500, "the text is drawn ({dark} dark pixels)");
    assert_golden("pdf_page1", &render_slide(&d.slides[0], 640, 360).0);
    assert!(d.origin.contains("not editable"));
}

#[test]
fn bad_pdfs_are_errors() {
    assert!(matches!(
        pdf_to_deck(b"not a pdf", "x", 100),
        Err(FlattenError::Pdf(_))
    ));
}

#[test]
fn missing_libreoffice_says_so_and_how_to_get_it() {
    // Point the lookup at nothing: the absence path the UI shows to users without LibreOffice.
    let tmp = std::env::temp_dir().join("snapeye-flatten-absent");
    let err = convert_to_pdf_using(None, &decks().join("basic.pptx"), &tmp).unwrap_err();
    assert!(matches!(err, FlattenError::LibreOfficeMissing));
    let msg = err.to_string();
    assert!(
        msg.contains("libreoffice.org") && msg.contains("export the deck to PDF"),
        "{msg}"
    );
}

/// The real thing, where LibreOffice exists (CI installs it and sets SNAPEYE_REQUIRE_SOFFICE=1).
#[test]
fn libreoffice_flattens_a_deck_when_installed() {
    let require = std::env::var("SNAPEYE_REQUIRE_SOFFICE").is_ok();
    if find_soffice().is_none() {
        assert!(
            !require,
            "SNAPEYE_REQUIRE_SOFFICE is set but LibreOffice was not found"
        );
        eprintln!("skipped: LibreOffice is not installed here");
        return;
    }
    let tmp = std::env::temp_dir().join(format!("snapeye-flatten-{}", std::process::id()));
    let d = flatten_with_libreoffice(&decks().join("many.pptx"), &tmp, 480).unwrap();
    assert_eq!(d.slides.len(), 12);
    assert!(d.origin.contains("LibreOffice"));
    let Element::Picture(p) = &d.slides[3].elements[0] else {
        panic!()
    };
    let page = Frame::from_png(&p.image.bytes).unwrap();
    assert!(
        page.rgba.as_chunks::<4>().0.iter().any(|p| p[0] < 100),
        "slide text is on the page"
    );
    let _ = std::fs::remove_dir_all(tmp);
}
