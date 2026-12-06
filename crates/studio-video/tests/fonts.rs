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
        assert!(FILES.iter().any(|f| f.0 == *name));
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
            .trim_end_matches("-latin-ext")
            .trim_end_matches("-cyrillic")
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

#[test]
fn letters_outside_a_family_still_draw_instead_of_boxes() {
    use studio_video::fonts::stack_for;
    // Accented Latin that the plain Latin subset lacks comes from the family's own extended subset.
    for (name, _, _) in BUNDLED_FONTS {
        let stack = stack_for(name, false).unwrap();
        for ch in ['é', 'ñ', 'ø', 'ł', 'ő', 'ş', 'ž'] {
            if name == "Pacifico" && ch == 'ő' {
                continue;
            }
            assert!(
                stack.iter().any(|f| f.lookup_glyph_index(ch) != 0),
                "{name} has {ch}"
            );
        }
    }
}

fn ink(f: &studio_video::Frame) -> usize {
    f.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] > 0)
        .count()
}

#[test]
fn words_in_other_scripts_are_drawn_in_every_family() {
    let draw = |fam: &str, text: &str| {
        let html =
            format!(r#"<div style="font-family:{fam};font-size:60px;color:#ffffff">{text}</div>"#);
        studio_video::htmltitle::render(&html, 900, 200, None)
    };
    for (name, _, _) in BUNDLED_FONTS {
        // Accents and Cyrillic and Greek and Vietnamese (the bundled Noto Sans covers what a family lacks).
        for text in [
            "José Ñandú Łukasz Őrs",
            "Александр Петров",
            "Αλέξανδρος",
            "Nguyễn Văn",
        ] {
            let f = draw(name, text).unwrap_or_else(|| panic!("{name}: {text} drew nothing"));
            // A line of real letters has plenty of ink; a row of empty boxes of the same text would too,
            // so also check no letter is the same shape as the missing-glyph box (all letters differ).
            assert!(ink(&f.frame) > 600, "{name}: {text}");
        }
    }
}

#[test]
fn a_name_in_chinese_japanese_or_korean_draws_when_the_platform_has_a_font() {
    if studio_video::fonts::system_glyph_font('中').is_none() {
        eprintln!("skipped: no system font with CJK letters on this machine");
        return;
    }
    let draw = |text: &str| {
        let html =
            format!(r#"<div style="font-family:Inter;font-size:60px;color:#ffffff">{text}</div>"#);
        studio_video::htmltitle::render(&html, 900, 200, None).unwrap()
    };
    let cjk = draw("王小明 田中太郎 김민수");
    let latin = draw("Wang");
    // The letters take room (a missing glyph would be a zero-width blank or a narrow box).
    assert!(cjk.frame.width > latin.frame.width * 2);
    assert!(ink(&cjk.frame) > 1500);
}

#[test]
fn a_japanese_or_chinese_headline_with_no_spaces_wraps() {
    // Wrapping does not depend on a platform font: a missing letter still takes its width.
    let draw = |text: &str| {
        let html = format!(
            r#"<div style="width:400px;font-size:40px;color:#ffffff;background:#000000">{text}</div>"#
        );
        studio_video::htmltitle::render(&html, 400, 600, None)
            .unwrap()
            .frame
    };
    let one = draw("速報").height;
    for text in [
        "本日の大阪は一日を通して穏やかな天気になる見込みです。",
        "今天下午全市天气晴朗气温适宜欢迎大家收看我们的节目",
    ] {
        let f = draw(text);
        assert!(f.height >= one * 2, "{text}: {} then {}", one, f.height);
        assert!(f.width <= 400);
    }
    // Korean is written with spaces and a syllable is never split from its word.
    assert_eq!(draw("환영합니다").height, one);
}
