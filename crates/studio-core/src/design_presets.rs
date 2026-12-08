//! The shipped title designs. Each is a complete [`Design`] with its fields, its box and how it
//! comes on and off; a person edits a copy (a design inside an overlay) or saves their own. Colours
//! are cool and neutral on purpose: no yellow, gold or amber in any default. Fonts are the bundled
//! families (see `crates/studio-video/assets/fonts/README.md`); an unknown family draws in Noto Sans.

use crate::bug::Anchor;
use crate::design::*;

/// A shipped look.
pub struct DesignPreset {
    pub id: &'static str,
    pub name: &'static str,
    /// What it is for: `lower_third`, `strap`, `headline`, `bug`, `card`, `quote`.
    pub group: &'static str,
    pub anchor: Anchor,
    pub margin_pct: f32,
    pub size_pct: f32,
    pub design: fn() -> Design,
}

const INK: &str = "#0f172a";
const INK2: &str = "#1e293b";
const WHITE: &str = "#ffffff";
const MIST: &str = "#cbd5e1";
const TEAL: &str = "#14b8a6";
const SKY: &str = "#38bdf8";
const VIOLET: &str = "#8b5cf6";
const ROSE: &str = "#f43f5e";

fn rect(x: f32, y: f32, w: f32, h: f32) -> LayerRect {
    LayerRect { x, y, w, h }
}

fn field(id: &str, label: &str, default: &str) -> DesignField {
    DesignField {
        id: id.into(),
        label: label.into(),
        default: default.into(),
    }
}

fn solid(id: &str, color: &str, r: LayerRect, radius: f32, step: u32) -> Layer {
    shape(
        id,
        Fill::Solid {
            color: color.into(),
        },
        r,
        radius,
        step,
    )
}

fn shape(id: &str, fill: Fill, r: LayerRect, radius: f32, step: u32) -> Layer {
    Layer {
        id: id.into(),
        rect: r,
        opacity: 1.0,
        step,
        kind: LayerKind::Shape(ShapeLayer {
            shape: ShapeKind::Rect,
            fill,
            radius,
            border: None,
        }),
    }
}

fn gradient(angle: f32, a: &str, b: &str) -> Fill {
    Fill::Gradient {
        angle,
        stops: vec![(0.0, a.into()), (1.0, b.into())],
    }
}

#[allow(clippy::too_many_arguments)]
fn text(
    id: &str,
    field: &str,
    family: &str,
    bold: bool,
    size: f32,
    color: &str,
    r: LayerRect,
    align: Align,
    step: u32,
) -> Layer {
    Layer {
        id: id.into(),
        rect: r,
        opacity: 1.0,
        step,
        kind: LayerKind::Text(TextLayer {
            field: Some(field.into()),
            text: String::new(),
            family: family.into(),
            bold,
            italic: false,
            size,
            color: color.into(),
            align,
            letter_spacing: 0.0,
            line_height: 1.15,
            uppercase: false,
            shadow: None,
            outline: None,
            fit: Fit::Shrink,
        }),
    }
}

fn spaced(mut l: Layer, spacing: f32, upper: bool) -> Layer {
    if let LayerKind::Text(t) = &mut l.kind {
        t.letter_spacing = spacing;
        t.uppercase = upper;
    }
    l
}

fn shadowed(mut l: Layer) -> Layer {
    if let LayerKind::Text(t) = &mut l.kind {
        t.shadow = Some(Shadow {
            dx: 0.0,
            dy: 0.06,
            blur: 0.18,
            color: "#00000099".into(),
        });
    }
    l
}

fn lower_third_bar() -> Design {
    Design {
        fields: vec![field("name", "Name", "Alex"), field("role", "Role", "Host")],
        layers: vec![
            solid("panel", INK, rect(0.0, 0.0, 1.0, 1.0), 0.12, 0),
            solid("accent", SKY, rect(0.0, 0.0, 0.022, 1.0), 0.0, 0),
            text(
                "name",
                "name",
                "Montserrat",
                true,
                0.36,
                WHITE,
                rect(0.06, 0.12, 0.9, 0.46),
                Align::Left,
                1,
            ),
            text(
                "role",
                "role",
                "Inter",
                false,
                0.24,
                MIST,
                rect(0.06, 0.60, 0.9, 0.3),
                Align::Left,
                1,
            ),
        ],
        aspect: 0.2,
        anim_in: DesignAnim::new(AnimKind::SlideLeft, 380).with(Easing::EaseOut, 110),
        anim_out: DesignAnim::new(AnimKind::SlideLeft, 300).with(Easing::EaseIn, 80),
    }
}

fn lower_third_glass() -> Design {
    Design {
        fields: vec![field("name", "Name", "Alex"), field("role", "Role", "Host")],
        layers: vec![
            solid("glass", "#0f172ad9", rect(0.0, 0.0, 1.0, 1.0), 0.28, 0),
            solid("pill", TEAL, rect(0.035, 0.2, 0.014, 0.6), 0.5, 1),
            text(
                "name",
                "name",
                "Inter",
                true,
                0.34,
                WHITE,
                rect(0.075, 0.12, 0.88, 0.46),
                Align::Left,
                1,
            ),
            text(
                "role",
                "role",
                "Inter",
                false,
                0.22,
                "#99f6e4",
                rect(0.075, 0.6, 0.88, 0.3),
                Align::Left,
                2,
            ),
        ],
        aspect: 0.2,
        anim_in: DesignAnim::new(AnimKind::WipeLeft, 420).with(Easing::EaseInOut, 90),
        anim_out: DesignAnim::new(AnimKind::Fade, 260).with(Easing::Linear, 0),
    }
}

fn lower_third_split() -> Design {
    Design {
        fields: vec![field("name", "Name", "Alex"), field("role", "Role", "Host")],
        layers: vec![
            solid("name_block", ROSE, rect(0.0, 0.0, 0.92, 0.56), 0.0, 0),
            solid("role_block", WHITE, rect(0.0, 0.56, 0.78, 0.44), 0.0, 1),
            spaced(
                text(
                    "name",
                    "name",
                    "Oswald",
                    true,
                    0.42,
                    WHITE,
                    rect(0.04, 0.04, 0.86, 0.5),
                    Align::Left,
                    1,
                ),
                0.02,
                true,
            ),
            text(
                "role",
                "role",
                "Inter",
                true,
                0.26,
                INK,
                rect(0.04, 0.6, 0.72, 0.36),
                Align::Left,
                2,
            ),
        ],
        aspect: 0.2,
        anim_in: DesignAnim::new(AnimKind::SlideLeft, 320).with(Easing::Back, 120),
        anim_out: DesignAnim::new(AnimKind::SlideLeft, 260).with(Easing::EaseIn, 70),
    }
}

fn lower_third_gradient() -> Design {
    Design {
        fields: vec![field("name", "Name", "Alex"), field("role", "Role", "Host")],
        layers: vec![
            shape(
                "panel",
                gradient(90.0, VIOLET, SKY),
                rect(0.0, 0.0, 1.0, 1.0),
                0.18,
                0,
            ),
            text(
                "name",
                "name",
                "Montserrat",
                true,
                0.34,
                WHITE,
                rect(0.05, 0.1, 0.9, 0.48),
                Align::Left,
                1,
            ),
            text(
                "role",
                "role",
                "Inter",
                false,
                0.22,
                "#e0f2fe",
                rect(0.05, 0.6, 0.9, 0.3),
                Align::Left,
                1,
            ),
        ],
        aspect: 0.2,
        anim_in: DesignAnim::new(AnimKind::SlideUp, 360).with(Easing::EaseOut, 0),
        anim_out: DesignAnim::new(AnimKind::SlideUp, 280).with(Easing::EaseIn, 0),
    }
}

fn lower_third_minimal() -> Design {
    Design {
        fields: vec![field("name", "Name", "Alex"), field("role", "Role", "Host")],
        layers: vec![
            shadowed(text(
                "name",
                "name",
                "Inter",
                true,
                0.4,
                WHITE,
                rect(0.0, 0.0, 1.0, 0.52),
                Align::Left,
                1,
            )),
            solid("rule", SKY, rect(0.0, 0.56, 0.5, 0.025), 0.5, 0),
            shadowed(text(
                "role",
                "role",
                "Inter",
                false,
                0.26,
                WHITE,
                rect(0.0, 0.64, 1.0, 0.34),
                Align::Left,
                2,
            )),
        ],
        aspect: 0.22,
        anim_in: DesignAnim::new(AnimKind::Fade, 360).with(Easing::EaseOut, 120),
        anim_out: DesignAnim::new(AnimKind::Fade, 260).with(Easing::Linear, 60),
    }
}

fn name_strap() -> Design {
    Design {
        fields: vec![field("name", "Name", "Alex"), field("role", "Role", "Host")],
        layers: vec![
            solid("strap", INK, rect(0.0, 0.0, 1.0, 1.0), 0.5, 0),
            solid("dot", TEAL, rect(0.03, 0.3, 0.05, 0.4), 0.5, 1),
            text(
                "name",
                "name",
                "Montserrat",
                true,
                0.46,
                WHITE,
                rect(0.1, 0.12, 0.5, 0.76),
                Align::Left,
                1,
            ),
            text(
                "role",
                "role",
                "Inter",
                false,
                0.38,
                MIST,
                rect(0.55, 0.16, 0.41, 0.68),
                Align::Right,
                2,
            ),
        ],
        aspect: 0.085,
        anim_in: DesignAnim::new(AnimKind::WipeLeft, 420).with(Easing::EaseInOut, 100),
        anim_out: DesignAnim::new(AnimKind::WipeRight, 320).with(Easing::EaseIn, 60),
    }
}

fn headline_bar() -> Design {
    Design {
        fields: vec![
            field("label", "Label", "Live"),
            field("headline", "Headline", "Headline goes here"),
        ],
        layers: vec![
            solid("bar", INK2, rect(0.0, 0.0, 1.0, 1.0), 0.0, 0),
            solid("tag", ROSE, rect(0.0, 0.0, 0.17, 1.0), 0.0, 0),
            spaced(
                text(
                    "label",
                    "label",
                    "Oswald",
                    true,
                    0.44,
                    WHITE,
                    rect(0.0, 0.14, 0.17, 0.72),
                    Align::Center,
                    1,
                ),
                0.08,
                true,
            ),
            text(
                "headline",
                "headline",
                "Inter",
                true,
                0.42,
                WHITE,
                rect(0.2, 0.12, 0.77, 0.76),
                Align::Left,
                2,
            ),
        ],
        aspect: 0.09,
        anim_in: DesignAnim::new(AnimKind::SlideDown, 360).with(Easing::EaseOut, 100),
        anim_out: DesignAnim::new(AnimKind::SlideDown, 280).with(Easing::EaseIn, 60),
    }
}

fn corner_bug() -> Design {
    Design {
        fields: vec![field("text", "Text", "Live")],
        layers: vec![
            solid("pill", INK, rect(0.0, 0.0, 1.0, 1.0), 0.5, 0),
            solid("dot", ROSE, rect(0.1, 0.3, 0.16, 0.4), 0.5, 0),
            spaced(
                text(
                    "text",
                    "text",
                    "Oswald",
                    true,
                    0.46,
                    WHITE,
                    rect(0.32, 0.12, 0.62, 0.76),
                    Align::Left,
                    1,
                ),
                0.06,
                true,
            ),
        ],
        aspect: 0.3,
        anim_in: DesignAnim::new(AnimKind::Scale, 300).with(Easing::Back, 80),
        anim_out: DesignAnim::new(AnimKind::Fade, 220).with(Easing::Linear, 0),
    }
}

fn social_pill() -> Design {
    Design {
        fields: vec![
            field("handle", "Handle", "@yourname"),
            field("platform", "Platform", "Follow us"),
        ],
        layers: vec![
            solid("pill", INK, rect(0.0, 0.0, 1.0, 1.0), 0.5, 0),
            solid("badge", VIOLET, rect(0.05, 0.12, 0.2, 0.76), 0.5, 0),
            text(
                "platform",
                "platform",
                "Inter",
                false,
                0.2,
                MIST,
                rect(0.3, 0.1, 0.65, 0.32),
                Align::Left,
                1,
            ),
            text(
                "handle",
                "handle",
                "Montserrat",
                true,
                0.34,
                WHITE,
                rect(0.3, 0.42, 0.65, 0.48),
                Align::Left,
                1,
            ),
        ],
        aspect: 0.2,
        anim_in: DesignAnim::new(AnimKind::SlideRight, 340).with(Easing::EaseOut, 80),
        anim_out: DesignAnim::new(AnimKind::SlideRight, 260).with(Easing::EaseIn, 0),
    }
}

fn title_card() -> Design {
    Design {
        fields: vec![
            field("title", "Title", "Welcome"),
            field("subtitle", "Subtitle", "Starting soon"),
        ],
        layers: vec![
            shape(
                "scrim",
                gradient(160.0, INK, INK2),
                rect(0.0, 0.0, 1.0, 1.0),
                0.0,
                0,
            ),
            solid("rule", TEAL, rect(0.44, 0.545, 0.12, 0.006), 0.5, 1),
            shadowed(text(
                "title",
                "title",
                "Oswald",
                true,
                0.11,
                WHITE,
                rect(0.05, 0.34, 0.9, 0.2),
                Align::Center,
                1,
            )),
            text(
                "subtitle",
                "subtitle",
                "Inter",
                false,
                0.045,
                MIST,
                rect(0.1, 0.58, 0.8, 0.09),
                Align::Center,
                2,
            ),
        ],
        aspect: 0.5625,
        anim_in: DesignAnim::new(AnimKind::Fade, 500).with(Easing::EaseInOut, 160),
        anim_out: DesignAnim::new(AnimKind::Fade, 400).with(Easing::EaseInOut, 80),
    }
}

fn end_card() -> Design {
    Design {
        fields: vec![
            field("title", "Title", "Thanks for watching"),
            field("handle", "Handle", "@yourname"),
        ],
        layers: vec![
            shape(
                "backdrop",
                gradient(135.0, "#312e81", "#0e7490"),
                rect(0.0, 0.0, 1.0, 1.0),
                0.0,
                0,
            ),
            solid("rule", "#a5f3fc", rect(0.44, 0.585, 0.12, 0.006), 0.5, 1),
            text(
                "title",
                "title",
                "Playfair Display",
                true,
                0.09,
                WHITE,
                rect(0.06, 0.4, 0.88, 0.16),
                Align::Center,
                1,
            ),
            text(
                "handle",
                "handle",
                "Inter",
                true,
                0.045,
                "#a5f3fc",
                rect(0.1, 0.62, 0.8, 0.08),
                Align::Center,
                2,
            ),
        ],
        aspect: 0.5625,
        anim_in: DesignAnim::new(AnimKind::Scale, 600).with(Easing::EaseOut, 180),
        anim_out: DesignAnim::new(AnimKind::Fade, 500).with(Easing::EaseInOut, 0),
    }
}

fn quote_card() -> Design {
    Design {
        fields: vec![
            field("quote", "Quote", "A short quote worth reading aloud."),
            field("author", "Author", "Name"),
        ],
        layers: vec![
            solid("panel", INK, rect(0.0, 0.0, 1.0, 1.0), 0.06, 0),
            solid("bar", VIOLET, rect(0.0, 0.0, 0.02, 1.0), 0.0, 0),
            text(
                "quote",
                "quote",
                "Playfair Display",
                false,
                0.17,
                WHITE,
                rect(0.07, 0.12, 0.86, 0.56),
                Align::Left,
                1,
            ),
            text(
                "author",
                "author",
                "Inter",
                true,
                0.075,
                "#c4b5fd",
                rect(0.07, 0.74, 0.86, 0.16),
                Align::Left,
                2,
            ),
        ],
        aspect: 0.32,
        anim_in: DesignAnim::new(AnimKind::WipeLeft, 480).with(Easing::EaseInOut, 140),
        anim_out: DesignAnim::new(AnimKind::Fade, 320).with(Easing::Linear, 60),
    }
}

/// The shipped designs, in the order a gallery shows them.
/// A shape of a given kind (circle, oval, line) with a fill.
fn round(id: &str, kind: ShapeKind, fill: Fill, r: LayerRect, step: u32) -> Layer {
    let mut l = shape(id, fill, r, 0.0, step);
    if let LayerKind::Shape(sh) = &mut l.kind {
        sh.shape = kind;
    }
    l
}

/// A ring: a circle with a border and a clear middle.
fn ring(id: &str, color: &str, width: f32, r: LayerRect, step: u32) -> Layer {
    let mut l = round(
        id,
        ShapeKind::Circle,
        Fill::Solid {
            color: "#00000000".into(),
        },
        r,
        step,
    );
    if let LayerKind::Shape(sh) = &mut l.kind {
        sh.border = Some(Outline {
            width,
            color: color.into(),
        });
    }
    l
}

fn centred(mut l: Layer) -> Layer {
    if let LayerKind::Text(t) = &mut l.kind {
        t.align = Align::Center;
    }
    l
}

fn lower_third_avatar() -> Design {
    Design {
        fields: vec![
            field("initials", "Initials", "AB"),
            field("name", "Name", "Alex Brown"),
            field("role", "Role", "Host"),
        ],
        layers: vec![
            solid("panel", "#0f172ae6", rect(0.08, 0.1, 0.92, 0.8), 0.5, 0),
            round(
                "disc",
                ShapeKind::Circle,
                gradient(135.0, VIOLET, SKY),
                rect(0.0, 0.0, 0.22, 1.0),
                0,
            ),
            ring("ring", "#ffffffcc", 3.0, rect(0.0, 0.0, 0.22, 1.0), 0),
            centred(text(
                "initials",
                "initials",
                "Montserrat",
                true,
                0.34,
                WHITE,
                rect(0.0, 0.0, 0.22, 1.0),
                Align::Center,
                1,
            )),
            text(
                "name",
                "name",
                "Montserrat",
                true,
                0.3,
                WHITE,
                rect(0.27, 0.2, 0.68, 0.38),
                Align::Left,
                1,
            ),
            text(
                "role",
                "role",
                "Inter",
                false,
                0.2,
                MIST,
                rect(0.27, 0.58, 0.68, 0.26),
                Align::Left,
                2,
            ),
        ],
        aspect: 0.2,
        anim_in: DesignAnim::new(AnimKind::Pop, 420).with(Easing::Back, 120),
        anim_out: DesignAnim::new(AnimKind::Fade, 260).with(Easing::Linear, 60),
    }
}

fn lower_third_ribbon() -> Design {
    Design {
        fields: vec![
            field("name", "Name", "Alex Brown"),
            field("role", "Role", "Host"),
        ],
        layers: vec![
            shape(
                "ribbon",
                gradient(90.0, "#0f172af2", "#0f172a99"),
                rect(0.0, 0.18, 1.0, 0.74),
                0.0,
                0,
            ),
            round(
                "top-line",
                ShapeKind::Line,
                gradient(90.0, TEAL, SKY),
                rect(0.0, 0.1, 1.0, 0.045),
                0,
            ),
            spaced(
                text(
                    "name",
                    "name",
                    "Oswald",
                    true,
                    0.34,
                    WHITE,
                    rect(0.05, 0.26, 0.9, 0.36),
                    Align::Left,
                    1,
                ),
                0.04,
                true,
            ),
            text(
                "role",
                "role",
                "Inter",
                false,
                0.2,
                MIST,
                rect(0.05, 0.64, 0.9, 0.24),
                Align::Left,
                2,
            ),
        ],
        aspect: 0.2,
        anim_in: DesignAnim::new(AnimKind::SplitH, 520).with(Easing::EaseOut, 120),
        anim_out: DesignAnim::new(AnimKind::SplitH, 360).with(Easing::EaseIn, 60),
    }
}

fn lower_third_tag() -> Design {
    Design {
        fields: vec![
            field("name", "Name", "Alex Brown"),
            field("role", "Role", "Host"),
        ],
        layers: vec![
            solid("tag", VIOLET, rect(0.0, 0.0, 0.38, 0.4), 0.3, 0),
            spaced(
                centred(text(
                    "role",
                    "role",
                    "Inter",
                    true,
                    0.22,
                    WHITE,
                    rect(0.02, 0.04, 0.34, 0.32),
                    Align::Center,
                    1,
                )),
                0.08,
                true,
            ),
            solid("name-box", WHITE, rect(0.0, 0.46, 1.0, 0.54), 0.25, 0),
            text(
                "name",
                "name",
                "Montserrat",
                true,
                0.3,
                INK,
                rect(0.05, 0.5, 0.9, 0.46),
                Align::Left,
                1,
            ),
        ],
        aspect: 0.22,
        anim_in: DesignAnim::new(AnimKind::Drop, 400).with(Easing::Back, 100),
        anim_out: DesignAnim::new(AnimKind::Rise, 260).with(Easing::EaseIn, 60),
    }
}

fn breaking_banner() -> Design {
    Design {
        fields: vec![
            field("label", "Label", "Breaking"),
            field("headline", "Headline", "Something just happened"),
        ],
        layers: vec![
            solid("bar", INK, rect(0.0, 0.18, 1.0, 0.64), 0.0, 0),
            solid("label-box", ROSE, rect(0.0, 0.18, 0.2, 0.64), 0.0, 0),
            spaced(
                centred(text(
                    "label",
                    "label",
                    "Oswald",
                    true,
                    0.3,
                    WHITE,
                    rect(0.01, 0.22, 0.18, 0.56),
                    Align::Center,
                    1,
                )),
                0.08,
                true,
            ),
            text(
                "headline",
                "headline",
                "Inter",
                true,
                0.3,
                WHITE,
                rect(0.23, 0.26, 0.74, 0.48),
                Align::Left,
                1,
            ),
            round(
                "underline",
                ShapeKind::Line,
                gradient(90.0, ROSE, VIOLET),
                rect(0.0, 0.84, 1.0, 0.05),
                2,
            ),
        ],
        aspect: 0.12,
        anim_in: DesignAnim::new(AnimKind::WipeLeft, 420).with(Easing::EaseOut, 100),
        anim_out: DesignAnim::new(AnimKind::WipeRight, 300).with(Easing::EaseIn, 60),
    }
}

fn spotlight_title() -> Design {
    Design {
        fields: vec![
            field("title", "Title", "Tonight"),
            field("subtitle", "Subtitle", "Live from the studio"),
        ],
        layers: vec![
            shape(
                "backdrop",
                gradient(180.0, "#020617", INK2),
                rect(0.0, 0.0, 1.0, 1.0),
                0.0,
                0,
            ),
            round(
                "glow",
                ShapeKind::Circle,
                gradient(135.0, "#8b5cf655", "#38bdf833"),
                rect(0.3, 0.05, 0.4, 0.9),
                0,
            ),
            ring("ring", "#ffffff40", 2.0, rect(0.3, 0.05, 0.4, 0.9), 0),
            shadowed(text(
                "title",
                "title",
                "Bebas Neue",
                false,
                0.17,
                WHITE,
                rect(0.1, 0.36, 0.8, 0.26),
                Align::Center,
                1,
            )),
            round(
                "rule",
                ShapeKind::Line,
                gradient(90.0, TEAL, SKY),
                rect(0.4, 0.66, 0.2, 0.012),
                2,
            ),
            text(
                "subtitle",
                "subtitle",
                "Inter",
                false,
                0.05,
                MIST,
                rect(0.15, 0.7, 0.7, 0.09),
                Align::Center,
                2,
            ),
        ],
        aspect: 0.5625,
        anim_in: DesignAnim::new(AnimKind::ZoomOut, 700).with(Easing::EaseOut, 180),
        anim_out: DesignAnim::new(AnimKind::Fade, 450).with(Easing::EaseInOut, 80),
    }
}

fn stat_badge() -> Design {
    Design {
        fields: vec![
            field("value", "Number", "42"),
            field("label", "Label", "Viewers"),
        ],
        layers: vec![
            round(
                "disc",
                ShapeKind::Circle,
                gradient(160.0, VIOLET, "#4f46e5"),
                rect(0.0, 0.0, 1.0, 1.0),
                0,
            ),
            ring("ring", "#ffffff99", 3.0, rect(0.04, 0.04, 0.92, 0.92), 0),
            shadowed(centred(text(
                "value",
                "value",
                "Montserrat",
                true,
                0.3,
                WHITE,
                rect(0.12, 0.2, 0.76, 0.34),
                Align::Center,
                1,
            ))),
            spaced(
                centred(text(
                    "label",
                    "label",
                    "Inter",
                    true,
                    0.1,
                    "#e0e7ff",
                    rect(0.12, 0.58, 0.76, 0.14),
                    Align::Center,
                    2,
                )),
                0.1,
                true,
            ),
        ],
        aspect: 1.0,
        anim_in: DesignAnim::new(AnimKind::Pop, 460).with(Easing::Back, 110),
        anim_out: DesignAnim::new(AnimKind::Scale, 260).with(Easing::EaseIn, 0),
    }
}

fn chapter_marker() -> Design {
    Design {
        fields: vec![
            field("number", "Number", "1"),
            field("title", "Title", "Getting started"),
        ],
        layers: vec![
            round(
                "disc",
                ShapeKind::Circle,
                Fill::Solid { color: TEAL.into() },
                rect(0.0, 0.0, 0.2, 1.0),
                0,
            ),
            centred(text(
                "number",
                "number",
                "Oswald",
                true,
                0.55,
                INK,
                rect(0.0, 0.0, 0.2, 1.0),
                Align::Center,
                1,
            )),
            round(
                "line",
                ShapeKind::Line,
                gradient(90.0, TEAL, "#14b8a600"),
                rect(0.25, 0.5, 0.75, 0.04),
                1,
            ),
            text(
                "title",
                "title",
                "Montserrat",
                true,
                0.4,
                WHITE,
                rect(0.25, 0.04, 0.73, 0.4),
                Align::Left,
                2,
            ),
        ],
        aspect: 0.16,
        anim_in: DesignAnim::new(AnimKind::ZoomOut, 420).with(Easing::EaseOut, 140),
        anim_out: DesignAnim::new(AnimKind::Fade, 260).with(Easing::Linear, 40),
    }
}

fn round_bug() -> Design {
    Design {
        fields: vec![field("text", "Text", "Live")],
        layers: vec![
            round(
                "disc",
                ShapeKind::Circle,
                gradient(160.0, ROSE, "#be123c"),
                rect(0.0, 0.0, 1.0, 1.0),
                0,
            ),
            ring("ring", "#ffffffcc", 3.0, rect(0.05, 0.05, 0.9, 0.9), 0),
            spaced(
                centred(text(
                    "text",
                    "text",
                    "Oswald",
                    true,
                    0.26,
                    WHITE,
                    rect(0.1, 0.3, 0.8, 0.4),
                    Align::Center,
                    1,
                )),
                0.06,
                true,
            ),
        ],
        aspect: 1.0,
        anim_in: DesignAnim::new(AnimKind::Pop, 380).with(Easing::Back, 80),
        anim_out: DesignAnim::new(AnimKind::Pop, 240).with(Easing::EaseIn, 0),
    }
}

pub fn presets() -> Vec<DesignPreset> {
    let p = |id, name, group, anchor, margin_pct, size_pct, design| DesignPreset {
        id,
        name,
        group,
        anchor,
        margin_pct,
        size_pct,
        design,
    };
    vec![
        p(
            "lower-third-avatar",
            "Lower third: avatar",
            "lower_third",
            Anchor::BottomLeft,
            4.0,
            38.0,
            lower_third_avatar,
        ),
        p(
            "lower-third-ribbon",
            "Lower third: ribbon",
            "lower_third",
            Anchor::BottomLeft,
            4.0,
            42.0,
            lower_third_ribbon,
        ),
        p(
            "lower-third-tag",
            "Lower third: tag",
            "lower_third",
            Anchor::BottomLeft,
            4.0,
            34.0,
            lower_third_tag,
        ),
        p(
            "breaking-banner",
            "Breaking banner",
            "headline",
            Anchor::TopCenter,
            3.0,
            80.0,
            breaking_banner,
        ),
        p(
            "chapter-marker",
            "Chapter marker",
            "strap",
            Anchor::TopLeft,
            4.0,
            34.0,
            chapter_marker,
        ),
        p(
            "stat-badge",
            "Stat badge",
            "bug",
            Anchor::TopRight,
            3.0,
            12.0,
            stat_badge,
        ),
        p(
            "round-bug",
            "Round bug",
            "bug",
            Anchor::TopRight,
            2.5,
            8.0,
            round_bug,
        ),
        p(
            "spotlight-title",
            "Spotlight title",
            "card",
            Anchor::Center,
            0.0,
            100.0,
            spotlight_title,
        ),
        p(
            "lower-third-bar",
            "Lower third: bar",
            "lower_third",
            Anchor::BottomLeft,
            4.0,
            36.0,
            lower_third_bar,
        ),
        p(
            "lower-third-glass",
            "Lower third: glass",
            "lower_third",
            Anchor::BottomLeft,
            4.0,
            36.0,
            lower_third_glass,
        ),
        p(
            "lower-third-split",
            "Lower third: split",
            "lower_third",
            Anchor::BottomLeft,
            4.0,
            34.0,
            lower_third_split,
        ),
        p(
            "lower-third-gradient",
            "Lower third: gradient",
            "lower_third",
            Anchor::BottomLeft,
            4.0,
            36.0,
            lower_third_gradient,
        ),
        p(
            "lower-third-minimal",
            "Lower third: minimal",
            "lower_third",
            Anchor::BottomLeft,
            4.0,
            30.0,
            lower_third_minimal,
        ),
        p(
            "name-strap",
            "Name strap",
            "strap",
            Anchor::BottomCenter,
            3.0,
            62.0,
            name_strap,
        ),
        p(
            "headline-bar",
            "Headline bar",
            "headline",
            Anchor::TopCenter,
            3.0,
            70.0,
            headline_bar,
        ),
        p(
            "corner-bug",
            "Corner bug",
            "bug",
            Anchor::TopRight,
            2.5,
            11.0,
            corner_bug,
        ),
        p(
            "social-pill",
            "Social handle",
            "bug",
            Anchor::BottomRight,
            3.0,
            22.0,
            social_pill,
        ),
        p(
            "title-card",
            "Title card",
            "card",
            Anchor::Center,
            0.0,
            100.0,
            title_card,
        ),
        p(
            "end-card",
            "End card",
            "card",
            Anchor::Center,
            0.0,
            100.0,
            end_card,
        ),
        p(
            "quote-card",
            "Quote",
            "quote",
            Anchor::BottomCenter,
            5.0,
            58.0,
            quote_card,
        ),
    ]
}

pub fn preset(id: &str) -> Option<DesignPreset> {
    presets().into_iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_is_valid_and_has_a_unique_id() {
        let all = presets();
        let mut seen = std::collections::BTreeSet::new();
        for p in &all {
            assert!(seen.insert(p.id), "{}", p.id);
            let d = (p.design)();
            assert!(d.problems().is_empty(), "{}: {:?}", p.id, d.problems());
            assert!(!d.fields.is_empty(), "{}", p.id);
        }
        assert!(all.len() >= 20);
    }

    #[test]
    fn no_default_uses_yellow_gold_or_amber() {
        let hue_bad = |c: [u8; 4]| {
            let (r, g, b) = (f32::from(c[0]), f32::from(c[1]), f32::from(c[2]));
            // Warm yellows and ambers: red and green high, blue low.
            r > 180.0 && g > 120.0 && b < 110.0 && r >= g
        };
        for p in presets() {
            let d = (p.design)();
            let mut colours: Vec<String> = Vec::new();
            for l in &d.layers {
                match &l.kind {
                    LayerKind::Text(t) => {
                        colours.push(t.color.clone());
                        colours.extend(t.shadow.iter().map(|s| s.color.clone()));
                        colours.extend(t.outline.iter().map(|s| s.color.clone()));
                    }
                    LayerKind::Shape(s) => match &s.fill {
                        Fill::Solid { color } => colours.push(color.clone()),
                        Fill::Gradient { stops, .. } => {
                            colours.extend(stops.iter().map(|(_, c)| c.clone()))
                        }
                    },
                    LayerKind::Image(_) => {}
                }
            }
            for c in colours {
                let rgba = parse_color(&c).unwrap_or_else(|| panic!("{}: {c}", p.id));
                assert!(!hue_bad(rgba), "{}: {c} is yellow, gold or amber", p.id);
            }
        }
    }

    #[test]
    fn staggered_presets_have_more_than_one_step() {
        let d = lower_third_bar();
        assert_eq!(d.steps(), 2);
        assert!(d.total(Dir::In) > d.anim_in.duration_us);
    }
}
