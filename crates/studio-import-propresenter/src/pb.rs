//! Minimal protobuf definitions for the ProPresenter 7 document formats, written by hand for the
//! `prost` runtime (no `protoc`, no generated code checked in).
//!
//! Provenance: field numbers and names are facts about the file format. They were read from the
//! community-maintained, MIT-licensed definitions at <https://github.com/greyshirtguy/ProPresenter7-Proto>
//! (Copyright (c) 2023 greyshirtguy; licence checked and recorded in `design/STUDIO-PROPRESENTER.md`).
//! Only the subset the importer needs is declared; every other field is skipped by prost, and the
//! importer reports unknown top-level data via [`crate::wire`]. Nothing here comes from ProPresenter
//! itself.
#![allow(missing_docs)]

use prost::Message;

#[derive(Clone, PartialEq, Message)]
pub struct Uuid {
    #[prost(string, tag = "1")]
    pub string: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Color {
    #[prost(float, tag = "1")]
    pub red: f32,
    #[prost(float, tag = "2")]
    pub green: f32,
    #[prost(float, tag = "3")]
    pub blue: f32,
    #[prost(float, tag = "4")]
    pub alpha: f32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Font {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(double, tag = "2")]
    pub size: f64,
    #[prost(bool, tag = "4")]
    pub italic: bool,
    #[prost(bool, tag = "8")]
    pub bold: bool,
    #[prost(string, tag = "9")]
    pub family: String,
    #[prost(string, tag = "10")]
    pub face: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct LocalRelativePath {
    #[prost(int32, tag = "1")]
    pub root: i32,
    #[prost(string, tag = "2")]
    pub path: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct ExternalRelativePath {
    #[prost(string, tag = "3")]
    pub path: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Url {
    #[prost(int32, tag = "3")]
    pub platform: i32,
    #[prost(oneof = "url::Storage", tags = "1, 2")]
    pub storage: Option<url::Storage>,
    #[prost(oneof = "url::Relative", tags = "4, 5")]
    pub relative: Option<url::Relative>,
}

pub mod url {
    use super::*;
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Storage {
        #[prost(string, tag = "1")]
        AbsoluteString(String),
        #[prost(string, tag = "2")]
        RelativePath(String),
    }
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Relative {
        #[prost(message, tag = "4")]
        Local(LocalRelativePath),
        #[prost(message, tag = "5")]
        External(ExternalRelativePath),
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct Point {
    #[prost(double, tag = "1")]
    pub x: f64,
    #[prost(double, tag = "2")]
    pub y: f64,
}

#[derive(Clone, PartialEq, Message)]
pub struct Size {
    #[prost(double, tag = "1")]
    pub width: f64,
    #[prost(double, tag = "2")]
    pub height: f64,
}

#[derive(Clone, PartialEq, Message)]
pub struct Rect {
    #[prost(message, optional, tag = "1")]
    pub origin: Option<Point>,
    #[prost(message, optional, tag = "2")]
    pub size: Option<Size>,
}

#[derive(Clone, PartialEq, Message)]
pub struct EdgeInsets {
    #[prost(double, tag = "1")]
    pub left: f64,
    #[prost(double, tag = "2")]
    pub right: f64,
    #[prost(double, tag = "3")]
    pub top: f64,
    #[prost(double, tag = "4")]
    pub bottom: f64,
}

#[derive(Clone, PartialEq, Message)]
pub struct RoundedRectangle {
    #[prost(double, tag = "1")]
    pub roundness: f64,
}

#[derive(Clone, PartialEq, Message)]
pub struct PathShape {
    /// 1 rectangle, 2 ellipse, 3 isosceles triangle, 4 right triangle, 5 rhombus, 6 star, 7 polygon,
    /// 8 custom, 9 right arrow, 10 double arrow, 11 rounded rectangle.
    #[prost(int32, tag = "1")]
    pub r#type: i32,
    #[prost(message, optional, tag = "2")]
    pub rounded_rectangle: Option<RoundedRectangle>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Path {
    #[prost(bool, tag = "1")]
    pub closed: bool,
    #[prost(message, optional, tag = "3")]
    pub shape: Option<PathShape>,
}

#[derive(Clone, PartialEq, Message)]
pub struct ColorStop {
    #[prost(message, optional, tag = "1")]
    pub color: Option<Color>,
    #[prost(double, tag = "2")]
    pub position: f64,
}

#[derive(Clone, PartialEq, Message)]
pub struct Gradient {
    /// 0 linear, 1 radial, 2 angle.
    #[prost(int32, tag = "1")]
    pub r#type: i32,
    #[prost(double, tag = "2")]
    pub angle: f64,
    #[prost(message, repeated, tag = "4")]
    pub stops: Vec<ColorStop>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Empty {}

#[derive(Clone, PartialEq, Message)]
pub struct Media {
    #[prost(message, optional, tag = "2")]
    pub url: Option<Url>,
    #[prost(oneof = "media::Kind", tags = "4, 5, 6, 7, 8")]
    pub kind: Option<media::Kind>,
}

pub mod media {
    use super::*;
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Kind {
        #[prost(message, tag = "4")]
        Audio(Empty),
        #[prost(message, tag = "5")]
        Image(Empty),
        #[prost(message, tag = "6")]
        Video(Empty),
        #[prost(message, tag = "7")]
        LiveVideo(Empty),
        #[prost(message, tag = "8")]
        WebContent(Empty),
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct Fill {
    #[prost(bool, tag = "4")]
    pub enable: bool,
    #[prost(oneof = "fill::Kind", tags = "1, 2, 3")]
    pub kind: Option<fill::Kind>,
}

pub mod fill {
    use super::*;
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Kind {
        #[prost(message, tag = "1")]
        Color(Color),
        #[prost(message, tag = "2")]
        Gradient(Gradient),
        #[prost(message, tag = "3")]
        Media(Media),
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct Shadow {
    #[prost(double, tag = "2")]
    pub angle: f64,
    #[prost(double, tag = "3")]
    pub offset: f64,
    #[prost(double, tag = "4")]
    pub radius: f64,
    #[prost(message, optional, tag = "5")]
    pub color: Option<Color>,
    #[prost(double, tag = "6")]
    pub opacity: f64,
    #[prost(bool, tag = "7")]
    pub enable: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct Stroke {
    #[prost(double, tag = "2")]
    pub width: f64,
    #[prost(message, optional, tag = "3")]
    pub color: Option<Color>,
    #[prost(bool, tag = "5")]
    pub enable: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct Underline {
    /// 0 none, 1 single, 2 thick, 3 double.
    #[prost(int32, tag = "1")]
    pub style: i32,
}

#[derive(Clone, PartialEq, Message)]
pub struct ParagraphStyle {
    /// 0 left, 1 right, 2 centre, 3 justified, 4 natural.
    #[prost(int32, tag = "1")]
    pub alignment: i32,
    #[prost(double, tag = "5")]
    pub line_height_multiple: f64,
}

#[derive(Clone, PartialEq, Message)]
pub struct TextAttributes {
    #[prost(message, optional, tag = "1")]
    pub font: Option<Font>,
    /// 0 none, 1 all caps, 2 small caps, 3 title case, 4 start case.
    #[prost(int32, tag = "2")]
    pub capitalization: i32,
    #[prost(message, optional, tag = "4")]
    pub underline_style: Option<Underline>,
    #[prost(message, optional, tag = "6")]
    pub paragraph_style: Option<ParagraphStyle>,
    #[prost(double, tag = "11")]
    pub stroke_width: f64,
    #[prost(message, optional, tag = "12")]
    pub stroke_color: Option<Color>,
    #[prost(message, optional, tag = "3")]
    pub text_solid_fill: Option<Color>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Text {
    #[prost(message, optional, tag = "3")]
    pub attributes: Option<TextAttributes>,
    #[prost(message, optional, tag = "4")]
    pub shadow: Option<Shadow>,
    #[prost(bytes = "vec", tag = "5")]
    pub rtf_data: Vec<u8>,
    /// 0 top, 1 middle, 2 bottom.
    #[prost(int32, tag = "6")]
    pub vertical_alignment: i32,
    /// 0 none, 1 adjust container, 2 shrink, 3 grow, 4 both.
    #[prost(int32, tag = "7")]
    pub scale_behavior: i32,
    #[prost(message, optional, tag = "8")]
    pub margins: Option<EdgeInsets>,
    #[prost(int32, tag = "10")]
    pub transform: i32,
}

#[derive(Clone, PartialEq, Message)]
pub struct GraphicsElement {
    #[prost(message, optional, tag = "1")]
    pub uuid: Option<Uuid>,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(message, optional, tag = "3")]
    pub bounds: Option<Rect>,
    #[prost(double, tag = "4")]
    pub rotation: f64,
    #[prost(double, tag = "5")]
    pub opacity: f64,
    #[prost(message, optional, tag = "8")]
    pub path: Option<Path>,
    #[prost(message, optional, tag = "9")]
    pub fill: Option<Fill>,
    #[prost(message, optional, tag = "10")]
    pub stroke: Option<Stroke>,
    #[prost(message, optional, tag = "11")]
    pub shadow: Option<Shadow>,
    #[prost(message, optional, tag = "13")]
    pub text: Option<Text>,
    #[prost(bool, tag = "16")]
    pub hidden: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct SlideElement {
    #[prost(message, optional, tag = "1")]
    pub element: Option<GraphicsElement>,
    /// Build-in / build-out animations (tags 2 and 3), data links (6): counted, not mapped.
    #[prost(message, optional, tag = "2")]
    pub build_in: Option<Empty>,
    #[prost(message, optional, tag = "3")]
    pub build_out: Option<Empty>,
    #[prost(message, repeated, tag = "6")]
    pub data_links: Vec<Empty>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Slide {
    #[prost(message, repeated, tag = "1")]
    pub elements: Vec<SlideElement>,
    #[prost(bool, tag = "4")]
    pub draws_background_color: bool,
    #[prost(message, optional, tag = "5")]
    pub background_color: Option<Color>,
    #[prost(message, optional, tag = "6")]
    pub size: Option<Size>,
    #[prost(message, optional, tag = "7")]
    pub uuid: Option<Uuid>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Effect {
    #[prost(string, tag = "3")]
    pub name: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Transition {
    #[prost(double, tag = "1")]
    pub duration: f64,
    #[prost(message, optional, tag = "3")]
    pub effect: Option<Effect>,
}

#[derive(Clone, PartialEq, Message)]
pub struct SlideNotes {
    #[prost(bytes = "vec", tag = "1")]
    pub rtf_data: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
pub struct PresentationSlide {
    #[prost(message, optional, tag = "1")]
    pub base_slide: Option<Slide>,
    #[prost(message, optional, tag = "2")]
    pub notes: Option<SlideNotes>,
    #[prost(message, optional, tag = "5")]
    pub transition: Option<Transition>,
}

#[derive(Clone, PartialEq, Message)]
pub struct SlideType {
    #[prost(message, optional, tag = "2")]
    pub presentation: Option<PresentationSlide>,
}

#[derive(Clone, PartialEq, Message)]
pub struct MediaType {
    #[prost(message, optional, tag = "5")]
    pub element: Option<Media>,
}

#[derive(Clone, PartialEq, Message)]
pub struct BackgroundType {
    #[prost(message, optional, tag = "1")]
    pub element: Option<Background>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Label {
    #[prost(string, tag = "2")]
    pub text: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct LayerIdentification {
    #[prost(string, tag = "2")]
    pub name: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Action {
    #[prost(message, optional, tag = "1")]
    pub uuid: Option<Uuid>,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(message, optional, tag = "3")]
    pub label: Option<Label>,
    #[prost(double, tag = "4")]
    pub delay_time: f64,
    #[prost(message, optional, tag = "7")]
    pub layer_identification: Option<LayerIdentification>,
    #[prost(double, tag = "8")]
    pub duration: f64,
    /// See `ACTION_TYPE_*` in the community definitions (11 slide, 2/12/13 media, 23 macro ...).
    #[prost(int32, tag = "9")]
    pub r#type: i32,
    #[prost(oneof = "action::Data", tags = "20, 23, 24")]
    pub data: Option<action::Data>,
}

pub mod action {
    use super::*;
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Data {
        #[prost(message, tag = "20")]
        Media(MediaType),
        #[prost(message, tag = "23")]
        Slide(SlideType),
        #[prost(message, tag = "24")]
        Background(BackgroundType),
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct Cue {
    #[prost(message, optional, tag = "1")]
    pub uuid: Option<Uuid>,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(message, repeated, tag = "10")]
    pub actions: Vec<Action>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Group {
    #[prost(message, optional, tag = "1")]
    pub uuid: Option<Uuid>,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(message, optional, tag = "3")]
    pub color: Option<Color>,
}

#[derive(Clone, PartialEq, Message)]
pub struct CueGroup {
    #[prost(message, optional, tag = "1")]
    pub group: Option<Group>,
    #[prost(message, repeated, tag = "2")]
    pub cue_identifiers: Vec<Uuid>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Arrangement {
    #[prost(message, optional, tag = "1")]
    pub uuid: Option<Uuid>,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(message, repeated, tag = "3")]
    pub group_identifiers: Vec<Uuid>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Ccli {
    #[prost(string, tag = "1")]
    pub author: String,
    #[prost(string, tag = "2")]
    pub artist_credits: String,
    #[prost(string, tag = "3")]
    pub song_title: String,
    #[prost(string, tag = "4")]
    pub publisher: String,
    #[prost(uint32, tag = "5")]
    pub copyright_year: u32,
    #[prost(uint32, tag = "6")]
    pub song_number: u32,
    #[prost(string, tag = "8")]
    pub album: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Background {
    #[prost(bool, tag = "3")]
    pub is_enabled: bool,
    #[prost(message, optional, tag = "1")]
    pub color: Option<Color>,
    #[prost(message, optional, tag = "2")]
    pub gradient: Option<Gradient>,
}

#[derive(Clone, PartialEq, Message)]
pub struct TimelineCue {
    #[prost(double, tag = "1")]
    pub trigger_time: f64,
}

#[derive(Clone, PartialEq, Message)]
pub struct Timeline {
    #[prost(message, repeated, tag = "1")]
    pub cues: Vec<TimelineCue>,
    #[prost(double, tag = "5")]
    pub duration: f64,
}

#[derive(Clone, PartialEq, Message)]
pub struct Presentation {
    #[prost(message, optional, tag = "2")]
    pub uuid: Option<Uuid>,
    #[prost(string, tag = "3")]
    pub name: String,
    #[prost(string, tag = "6")]
    pub category: String,
    #[prost(string, tag = "7")]
    pub notes: String,
    #[prost(message, optional, tag = "8")]
    pub background: Option<Background>,
    #[prost(message, optional, tag = "10")]
    pub selected_arrangement: Option<Uuid>,
    #[prost(message, repeated, tag = "11")]
    pub arrangements: Vec<Arrangement>,
    #[prost(message, repeated, tag = "12")]
    pub cue_groups: Vec<CueGroup>,
    #[prost(message, repeated, tag = "13")]
    pub cues: Vec<Cue>,
    #[prost(message, optional, tag = "14")]
    pub ccli: Option<Ccli>,
    #[prost(message, optional, tag = "17")]
    pub timeline: Option<Timeline>,
    #[prost(message, optional, tag = "18")]
    pub transition: Option<Transition>,
    #[prost(string, tag = "22")]
    pub music_key: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct HeaderItem {}

#[derive(Clone, PartialEq, Message)]
pub struct PresentationItem {
    #[prost(message, optional, tag = "1")]
    pub document_path: Option<Url>,
    #[prost(message, optional, tag = "2")]
    pub arrangement: Option<Uuid>,
}

#[derive(Clone, PartialEq, Message)]
pub struct PlaylistItem {
    #[prost(message, optional, tag = "1")]
    pub uuid: Option<Uuid>,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(bool, tag = "9")]
    pub is_hidden: bool,
    #[prost(oneof = "playlist_item::Kind", tags = "3, 4, 5, 6, 8")]
    pub kind: Option<playlist_item::Kind>,
}

pub mod playlist_item {
    use super::*;
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Kind {
        #[prost(message, tag = "3")]
        Header(HeaderItem),
        #[prost(message, tag = "4")]
        Presentation(PresentationItem),
        #[prost(message, tag = "5")]
        Cue(Cue),
        #[prost(message, tag = "6")]
        PlanningCenter(Empty),
        #[prost(message, tag = "8")]
        Placeholder(Empty),
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct PlaylistArray {
    #[prost(message, repeated, tag = "1")]
    pub playlists: Vec<Playlist>,
}

#[derive(Clone, PartialEq, Message)]
pub struct PlaylistItems {
    #[prost(message, repeated, tag = "1")]
    pub items: Vec<PlaylistItem>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Playlist {
    #[prost(message, optional, tag = "1")]
    pub uuid: Option<Uuid>,
    #[prost(string, tag = "2")]
    pub name: String,
    /// 1 playlist, 2 group, 3 smart, 4 root.
    #[prost(int32, tag = "3")]
    pub r#type: i32,
    #[prost(message, repeated, tag = "9")]
    pub children: Vec<Playlist>,
    #[prost(oneof = "playlist::ChildrenType", tags = "12, 13")]
    pub children_type: Option<playlist::ChildrenType>,
}

pub mod playlist {
    use super::*;
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum ChildrenType {
        #[prost(message, tag = "12")]
        Playlists(PlaylistArray),
        #[prost(message, tag = "13")]
        Items(PlaylistItems),
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct PlaylistDocument {
    #[prost(int32, tag = "2")]
    pub r#type: i32,
    #[prost(message, optional, tag = "3")]
    pub root_node: Option<Playlist>,
}
