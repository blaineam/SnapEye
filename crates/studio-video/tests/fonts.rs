//! The bundled title fonts: every listed family loads, has its licence beside it, and a title that
//! names it is really drawn in it (not in the fallback).

use std::path::Path;

use studio_core::design::BUNDLED_FONTS;
use studio_video::fonts::{lookup, FILES};

fn dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts")
}

fn slug(name: &str) -> String {
    name.to_lowercase().replace(' ', "-")
}

#[test]
fn the_listed_families_match_the_files_and_each_has_its_licence() {
    assert_eq!(BUNDLED_FONTS.len(), FILES.len());
    for ((name, _, bold), (file_name, _, file_bold)) in BUNDLED_FONTS.iter().zip(FILES.iter()) {
        assert_eq!(name, file_name);
        assert_eq!(*bold, file_bold.is_some(), "{name}");
        let lic = std::fs::read_to_string(dir().join(format!("{}-OFL.txt", slug(name)))).unwrap();
        assert!(lic.contains("SIL OPEN FONT LICENSE Version 1.1"), "{name}");
        assert!(lic.contains("Copyright"), "{name}");
        assert!(lookup(name, false).is_some(), "{name} loads");
        assert!(lookup(name, true).is_some());
    }
    // Nothing is in the folder that no family lists.
    let listed: Vec<String> = BUNDLED_FONTS.iter().map(|f| slug(f.0)).collect();
    for e in std::fs::read_dir(dir()).unwrap().flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if n == "README.md" {
            continue;
        }
        let stem = n
            .trim_end_matches(".woff")
            .trim_end_matches("-OFL.txt")
            .trim_end_matches("-400")
            .trim_end_matches("-700")
            .to_string();
        assert!(listed.contains(&stem), "{n} is not a listed family");
    }
    let readme = std::fs::read_to_string(dir().join("README.md")).unwrap();
    for (name, _, _) in BUNDLED_FONTS {
        assert!(readme.contains(name), "{name} is in the README");
    }
}

#[test]
fn a_title_in_a_bundled_family_differs_from_the_fallback() {
    let draw = |fam: &str| {
        let html = format!(
            r#"<div style="font-family:{fam};font-size:60px;color:#ffffff;background:#000000">Quartz Jam</div>"#
        );
        studio_video::htmltitle::render(&html, 600, 200, None)
            .unwrap()
            .frame
    };
    let fallback = draw("NoSuchFamily");
    for (name, _, _) in BUNDLED_FONTS {
        let f = draw(name);
        assert!(
            f.width != fallback.width || f.rgba != fallback.rgba,
            "{name} is drawn in its own letters"
        );
    }
}
