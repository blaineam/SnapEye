//! Synthetic ProPresenter files for tests, written from the same definitions the importer reads
//! (so field mapping and round trips are covered) without needing any real ProPresenter file.
//! Nothing here is copied from ProPresenter; it only builds the minimal structures.

use crate::pb;
use prost::Message;
use std::io::Write;

pub fn uuid(s: &str) -> Option<pb::Uuid> {
    Some(pb::Uuid { string: s.into() })
}

pub fn color(r: f32, g: f32, b: f32) -> pb::Color {
    pb::Color {
        red: r,
        green: g,
        blue: b,
        alpha: 1.0,
    }
}

/// Cocoa-style RTF with one font, one size (points), one colour, centred, one paragraph per line.
pub fn rtf(lines: &[&str], font: &str, size_pt: u32, rgb: (u8, u8, u8), bold: bool) -> Vec<u8> {
    let mut s = format!(
        "{{\\rtf1\\ansi\\ansicpg1252\\cocoartf2639\n{{\\fonttbl\\f0\\fnil\\fcharset0 {font};}}\n{{\\colortbl;\\red{}\\green{}\\blue{};}}\n\\pard\\qc\\f0{}\\fs{} \\cf1 ",
        rgb.0,
        rgb.1,
        rgb.2,
        if bold { "\\b" } else { "" },
        size_pt * 2
    );
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            s.push_str("\\\n");
        }
        for ch in l.chars() {
            if ch.is_ascii() && !matches!(ch, '\\' | '{' | '}') {
                s.push(ch);
            } else if ch == '\\' || ch == '{' || ch == '}' {
                s.push('\\');
                s.push(ch);
            } else {
                let mut b = [0u16; 2];
                for u in ch.encode_utf16(&mut b) {
                    s.push_str(&format!("\\u{}?", *u as i16));
                }
            }
        }
    }
    s.push('}');
    s.into_bytes()
}

pub fn rect(x: f64, y: f64, w: f64, h: f64) -> pb::Rect {
    pb::Rect {
        origin: Some(pb::Point { x, y }),
        size: Some(pb::Size {
            width: w,
            height: h,
        }),
    }
}

/// A text element on a 1920x1080 slide.
pub fn text_element(name: &str, bounds: pb::Rect, rtf_data: Vec<u8>) -> pb::SlideElement {
    pb::SlideElement {
        element: Some(pb::GraphicsElement {
            uuid: uuid(&format!("el-{name}")),
            name: name.into(),
            bounds: Some(bounds),
            opacity: 1.0,
            text: Some(pb::Text {
                rtf_data,
                vertical_alignment: 1,
                scale_behavior: 2,
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    }
}

pub fn slide_action(
    elements: Vec<pb::SlideElement>,
    notes: Option<&str>,
    bg: Option<pb::Color>,
) -> pb::Action {
    pb::Action {
        r#type: 11,
        data: Some(pb::action::Data::Slide(pb::SlideType {
            presentation: Some(pb::PresentationSlide {
                base_slide: Some(pb::Slide {
                    elements,
                    draws_background_color: bg.is_some(),
                    background_color: bg,
                    size: Some(pb::Size {
                        width: 1920.0,
                        height: 1080.0,
                    }),
                    uuid: None,
                }),
                notes: notes.map(|n| pb::SlideNotes {
                    rtf_data: rtf(&[n], "Helvetica", 12, (0, 0, 0), false),
                }),
                transition: None,
            }),
        })),
        ..Default::default()
    }
}

pub fn media_action(path: &str, kind: &str) -> pb::Action {
    let k = match kind {
        "video" => pb::media::Kind::Video(pb::Empty {}),
        "audio" => pb::media::Kind::Audio(pb::Empty {}),
        _ => pb::media::Kind::Image(pb::Empty {}),
    };
    pb::Action {
        r#type: if kind == "audio" { 2 } else { 13 },
        data: Some(pb::action::Data::Media(pb::MediaType {
            element: Some(pb::Media {
                url: Some(pb::Url {
                    storage: Some(pb::url::Storage::AbsoluteString(path.into())),
                    ..Default::default()
                }),
                kind: Some(k),
            }),
        })),
        ..Default::default()
    }
}

pub fn macro_action() -> pb::Action {
    pb::Action {
        r#type: 23,
        ..Default::default()
    }
}

pub fn cue(id: &str, name: &str, actions: Vec<pb::Action>) -> pb::Cue {
    pb::Cue {
        uuid: uuid(id),
        name: name.into(),
        actions,
    }
}

/// A song: groups of (name, [slide lines]) with one cue per slide, plus arrangements by group name.
pub fn song(
    name: &str,
    groups: &[(&str, &[&[&str]])],
    arrangements: &[(&str, &[&str])],
) -> pb::Presentation {
    let mut cues = Vec::new();
    let mut cue_groups = Vec::new();
    for (gi, (gname, slides)) in groups.iter().enumerate() {
        let mut ids = Vec::new();
        for (si, lines) in slides.iter().enumerate() {
            let cid = format!("cue-{gi}-{si}");
            let el = text_element(
                "Lyrics",
                rect(96.0, 108.0, 1728.0, 864.0),
                rtf(lines, "ArialMT", 72, (255, 255, 255), true),
            );
            cues.push(cue(&cid, "", vec![slide_action(vec![el], None, None)]));
            ids.push(pb::Uuid { string: cid });
        }
        cue_groups.push(pb::CueGroup {
            group: Some(pb::Group {
                uuid: uuid(&format!("grp-{gname}")),
                name: (*gname).into(),
                color: Some(color(0.2, 0.4, 0.9)),
            }),
            cue_identifiers: ids,
        });
    }
    let arrs = arrangements
        .iter()
        .map(|(an, gs)| pb::Arrangement {
            uuid: uuid(&format!("arr-{an}")),
            name: (*an).into(),
            group_identifiers: gs
                .iter()
                .map(|g| pb::Uuid {
                    string: format!("grp-{g}"),
                })
                .collect(),
        })
        .collect();
    pb::Presentation {
        uuid: uuid(&format!("pres-{name}")),
        name: name.into(),
        cue_groups,
        cues,
        arrangements: arrs,
        ..Default::default()
    }
}

pub fn encode(p: &pb::Presentation) -> Vec<u8> {
    p.encode_to_vec()
}

pub fn zip(entries: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(if deflate {
            zip::CompressionMethod::Deflated
        } else {
            zip::CompressionMethod::Stored
        });
        for (n, d) in entries {
            w.start_file(*n, opts).expect("start");
            w.write_all(d).expect("write");
        }
        w.finish().expect("finish");
    }
    buf.into_inner()
}

/// A tiny valid PNG (1x1) so media tests have real image bytes.
pub fn tiny_png() -> Vec<u8> {
    vec![
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0,
        0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0d, 0x49, 0x44,
        0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0, 5, 0, 1, 0xff, 0x89, 0x99,
        0x3d, 0x1d, 0, 0, 0, 0, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ]
}

/// A playlist archive: `data` holds a root "PLAYLIST" with one playlist listing the given files.
pub fn playlist_data(list_name: &str, items: &[(&str, &str)]) -> Vec<u8> {
    let pl_items: Vec<pb::PlaylistItem> = items
        .iter()
        .map(|(name, file)| {
            if file.is_empty() {
                pb::PlaylistItem {
                    name: (*name).into(),
                    kind: Some(pb::playlist_item::Kind::Header(pb::HeaderItem {})),
                    ..Default::default()
                }
            } else {
                pb::PlaylistItem {
                    name: (*name).into(),
                    kind: Some(pb::playlist_item::Kind::Presentation(
                        pb::PresentationItem {
                            document_path: Some(pb::Url {
                                storage: Some(pb::url::Storage::AbsoluteString(format!(
                                    "file:///Users/me/Library/{file}"
                                ))),
                                ..Default::default()
                            }),
                            arrangement: None,
                        },
                    )),
                    ..Default::default()
                }
            }
        })
        .collect();
    let inner = pb::Playlist {
        name: list_name.into(),
        r#type: 1,
        children_type: Some(pb::playlist::ChildrenType::Items(pb::PlaylistItems {
            items: pl_items,
        })),
        ..Default::default()
    };
    pb::Playlist {
        name: "PLAYLIST".into(),
        r#type: 1,
        children_type: Some(pb::playlist::ChildrenType::Playlists(pb::PlaylistArray {
            playlists: vec![inner],
        })),
        ..Default::default()
    }
    .encode_to_vec()
}

/// A ProPresenter 6 document with one group of one slide with one text element.
pub fn pro6_song(title: &str, lyrics: &str) -> String {
    use base64::Engine;
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let r = rtf(&[lyrics], "Helvetica-Bold", 60, (255, 255, 255), true);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<RVPresentationDocument CCLIAuthor="J. Newton" CCLISongTitle="{title}" CCLICopyrightYear="1779" CCLISongNumber="22025" CCLIPublisher="Public Domain" category="Songs" height="1080" width="1920" uuid="p6-1" selectedArrangementID="arr6" backgroundColor="0 0 0 1" notes="">
 <RVTimeline timeOffset="0" duration="0" selectedMediaTrackIndex="0" loop="0"/>
 <array rvXMLIvarName="groups">
  <RVSlideGrouping name="Verse 1" uuid="g1" color="0.1 0.2 0.9 1">
   <array rvXMLIvarName="slides">
    <RVDisplaySlide label="" notes="remember the key" UUID="s1" backgroundColor="0 0 0 1" drawingBackgroundColor="1">
     <array rvXMLIvarName="cues"/>
     <array rvXMLIvarName="displayElements">
      <RVTextElement displayName="Main" UUID="e1" rotation="0" drawingShadow="1" drawingStroke="1" verticalAlignment="1" adjustsHeightToFit="0">
       <RVRect3D rvXMLIvarName="position">{{96 108 0 1728 864}}</RVRect3D>
       <shadow rvXMLIvarName="shadow">5|0 0 0 1|{{4, -4}}</shadow>
       <dictionary rvXMLIvarName="stroke"><NSColor rvXMLDictionaryKey="RVShapeElementStrokeColorKey">1 0 0 1</NSColor><NSNumber rvXMLDictionaryKey="RVShapeElementStrokeWidthKey">3</NSNumber></dictionary>
       <NSString rvXMLIvarName="RTFData">{}</NSString>
      </RVTextElement>
     </array>
    </RVDisplaySlide>
   </array>
  </RVSlideGrouping>
 </array>
 <array rvXMLIvarName="arrangements">
  <RVSongArrangement name="Default" uuid="arr6"><array rvXMLIvarName="groupIDs"><NSString>g1</NSString><NSString>g1</NSString></array></RVSongArrangement>
 </array>
</RVPresentationDocument>"#,
        b64(&r)
    )
}
