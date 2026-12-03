//! Flattened imports: PDF pages become picture slides (PDF import, and the fallback for decks the
//! editable PowerPoint import cannot draw faithfully). A deck is converted to PDF by a headless
//! LibreOffice (`soffice --headless --convert-to pdf`, MPL-2.0) that SnapEye runs as a separate
//! program and never bundles; when it is not installed the error says so and how to get it.
//! PDF pages are drawn with `hayro`, a pure-Rust renderer (Apache-2.0 OR MIT).

use std::path::{Path, PathBuf};
use std::process::Command;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};

use crate::model::*;

#[derive(Debug, thiserror::Error)]
pub enum FlattenError {
    #[error("this PDF cannot be opened: {0}")]
    Pdf(String),
    #[error("the PDF has no pages")]
    Empty,
    #[error("LibreOffice is not installed, so this file cannot be flattened. Install LibreOffice (libreoffice.org, free) and try again, or export the deck to PDF from PowerPoint, Keynote or Google Slides and import the PDF instead.")]
    LibreOfficeMissing,
    #[error("LibreOffice could not convert the file: {0}")]
    LibreOfficeFailed(String),
}

/// Render every page of a PDF to a picture slide `width` pixels wide.
pub fn pdf_to_deck(bytes: &[u8], title: &str, width: u32) -> Result<Deck, FlattenError> {
    let pdf = Pdf::new(bytes.to_vec()).map_err(|e| FlattenError::Pdf(format!("{e:?}")))?;
    let pages = pdf.pages();
    if pages.is_empty() {
        return Err(FlattenError::Empty);
    }
    let cache = RenderCache::new();
    let settings = InterpreterSettings::default();
    let mut slides = Vec::new();
    let mut aspect = 16.0 / 9.0;
    for (i, page) in pages.iter().enumerate() {
        let (w, h) = page.render_dimensions();
        if i == 0 && h > 0.0 {
            aspect = w / h;
        }
        let k = width as f32 / w.max(1.0);
        let pix = render(
            page,
            &cache,
            &settings,
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: k,
                y_scale: k,
                bg_color: WHITE,
            },
        );
        let png = pix
            .into_png()
            .map_err(|e| FlattenError::Pdf(format!("{e:?}")))?;
        let mut s = Slide::new(format!("p{}", i + 1));
        s.label = format!("Page {}", i + 1);
        s.background = Background::Solid {
            color: Color::BLACK,
        };
        s.elements.push(Element::Picture(Picture {
            rect: Rect::FULL,
            image: ImageData {
                name: format!("page-{}.png", i + 1),
                bytes: png,
            },
            fit: ImageFit::Contain,
            opacity: 1.0,
            crop: None,
        }));
        slides.push(s);
    }
    Ok(Deck {
        id: title.to_lowercase().replace(' ', "-"),
        title: title.to_owned(),
        aspect,
        slides,
        origin: "Imported as pictures (not editable)".into(),
        warnings: Vec::new(),
        report: vec![ReportItem {
            status: ReportStatus::Approximated,
            area: "Layout".into(),
            detail: "every page is a picture: exact look, but text cannot be edited, restyled or followed by the autopilot".into(),
        }],
        embedded_fonts: Vec::new(),
    })
}

/// Where LibreOffice's command-line program is: `SNAPEYE_SOFFICE`, then the PATH, then the usual
/// install locations.
pub fn find_soffice() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("SNAPEYE_SOFFICE") {
        let p = PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    let names = if cfg!(windows) {
        ["soffice.exe", "soffice.com"]
    } else {
        ["soffice", "libreoffice"]
    };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for n in names {
                let c = dir.join(n);
                if c.is_file() {
                    return Some(c);
                }
            }
        }
    }
    let fixed: &[&str] = &[
        "/Applications/LibreOffice.app/Contents/MacOS/soffice",
        r"C:\Program Files\LibreOffice\program\soffice.exe",
        r"C:\Program Files (x86)\LibreOffice\program\soffice.exe",
        "/usr/bin/soffice",
        "/usr/lib/libreoffice/program/soffice",
        "/opt/libreoffice/program/soffice",
        "/snap/bin/libreoffice",
    ];
    fixed.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// Convert a document (pptx, odp, key is not supported by LibreOffice) to a PDF in `outdir`.
pub fn convert_to_pdf(input: &Path, outdir: &Path) -> Result<PathBuf, FlattenError> {
    convert_to_pdf_using(find_soffice(), input, outdir)
}

/// As [`convert_to_pdf`] with the program chosen by the caller (`None` is the not-installed path).
pub fn convert_to_pdf_using(
    soffice: Option<PathBuf>,
    input: &Path,
    outdir: &Path,
) -> Result<PathBuf, FlattenError> {
    let soffice = soffice.ok_or(FlattenError::LibreOfficeMissing)?;
    std::fs::create_dir_all(outdir).map_err(|e| FlattenError::LibreOfficeFailed(e.to_string()))?;
    // A private profile directory so a running LibreOffice does not swallow the request.
    let profile = outdir.join(".lo-profile");
    let url = format!(
        "file://{}",
        profile
            .to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches('/')
            .to_owned()
    );
    let url = if url.starts_with("file:///") {
        url
    } else {
        url.replacen("file://", "file:///", 1)
    };
    let out = Command::new(soffice)
        .arg("--headless")
        .arg("--norestore")
        .arg(format!("-env:UserInstallation={url}"))
        .args(["--convert-to", "pdf", "--outdir"])
        .arg(outdir)
        .arg(input)
        .output()
        .map_err(|e| FlattenError::LibreOfficeFailed(e.to_string()))?;
    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
    let pdf = outdir.join(format!("{stem}.pdf"));
    if !out.status.success() || !pdf.is_file() {
        return Err(FlattenError::LibreOfficeFailed(
            String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        ));
    }
    Ok(pdf)
}

/// The whole fallback: file in, picture deck out.
pub fn flatten_with_libreoffice(
    input: &Path,
    workdir: &Path,
    width: u32,
) -> Result<Deck, FlattenError> {
    let pdf = convert_to_pdf(input, workdir)?;
    let bytes = std::fs::read(&pdf).map_err(|e| FlattenError::LibreOfficeFailed(e.to_string()))?;
    let title = input.file_stem().and_then(|s| s.to_str()).unwrap_or("Deck");
    let mut d = pdf_to_deck(&bytes, title, width)?;
    d.origin = "Flattened through LibreOffice (pictures, not editable)".into();
    Ok(d)
}
