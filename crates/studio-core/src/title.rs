//! Titles and lower thirds: small HTML templates with fill-in fields, and the timing of their
//! animation in and out. The HTML is rendered by the app's web view; this crate only fills in the
//! fields (escaped) and says how far in or out the title is.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::time::Micros;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldDef {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub default: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleAnim {
    Fade,
    SlideLeft,
    SlideUp,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TitleTemplate {
    pub id: String,
    pub name: String,
    /// HTML with `{{field}}` placeholders.
    pub html: String,
    pub fields: Vec<FieldDef>,
    pub anim: TitleAnim,
    pub anim_us: Micros,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TitleError {
    #[error("the template uses {{{{{0}}}}} but has no such field")]
    UnknownPlaceholder(String),
    #[error("two fields are called '{0}'")]
    DuplicateField(String),
    #[error("a placeholder is never closed")]
    Unclosed,
}

fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

/// Split into literal and placeholder parts.
fn parts(html: &str) -> Result<Vec<(bool, &str)>, TitleError> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("{{") {
        out.push((false, &rest[..i]));
        let after = &rest[i + 2..];
        let j = after.find("}}").ok_or(TitleError::Unclosed)?;
        out.push((true, after[..j].trim()));
        rest = &after[j + 2..];
    }
    out.push((false, rest));
    Ok(out)
}

impl TitleTemplate {
    pub fn validate(&self) -> Result<(), TitleError> {
        for (i, f) in self.fields.iter().enumerate() {
            if self.fields[..i].iter().any(|g| g.id == f.id) {
                return Err(TitleError::DuplicateField(f.id.clone()));
            }
        }
        for (is_field, text) in parts(&self.html)? {
            if is_field && !self.fields.iter().any(|f| f.id == text) {
                return Err(TitleError::UnknownPlaceholder(text.into()));
            }
        }
        Ok(())
    }

    /// The HTML with every field replaced by its (escaped) value, or its default.
    pub fn render(&self, values: &BTreeMap<String, String>) -> Result<String, TitleError> {
        let mut out = String::new();
        for (is_field, text) in parts(&self.html)? {
            if !is_field {
                out.push_str(text);
                continue;
            }
            let f = self
                .fields
                .iter()
                .find(|f| f.id == text)
                .ok_or_else(|| TitleError::UnknownPlaceholder(text.into()))?;
            out.push_str(&escape(values.get(text).unwrap_or(&f.default)));
        }
        Ok(out)
    }
}

/// Two ready-made templates.
pub fn builtin_templates() -> Vec<TitleTemplate> {
    let f = |id: &str, label: &str, d: &str| FieldDef {
        id: id.into(),
        label: label.into(),
        default: d.into(),
    };
    vec![
        TitleTemplate {
            id: "lower-third".into(),
            name: "Lower third".into(),
            html: r#"<div class="lt"><b>{{name}}</b><span>{{role}}</span></div>"#.into(),
            fields: vec![f("name", "Name", "Name"), f("role", "Role", "")],
            anim: TitleAnim::SlideLeft,
            anim_us: 400_000,
        },
        TitleTemplate {
            id: "title".into(),
            name: "Title".into(),
            html: r#"<h1 class="t">{{title}}</h1><p>{{subtitle}}</p>"#.into(),
            fields: vec![
                f("title", "Title", "Welcome"),
                f("subtitle", "Subtitle", ""),
            ],
            anim: TitleAnim::Fade,
            anim_us: 600_000,
        },
    ]
}

/// How a title looks at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TitleLook {
    pub visible: bool,
    pub alpha: f32,
    pub dx: f32,
    pub dy: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Hidden,
    In(Micros),
    Shown,
    Out(Micros),
}

/// One title on air: show it, hide it, and ask how it looks now.
#[derive(Clone, Debug)]
pub struct TitlePlayer {
    pub template: String,
    pub values: BTreeMap<String, String>,
    anim: TitleAnim,
    anim_us: Micros,
    phase: Phase,
}

impl TitlePlayer {
    pub fn new(template: &TitleTemplate, values: BTreeMap<String, String>) -> Self {
        TitlePlayer {
            template: template.id.clone(),
            values,
            anim: template.anim,
            anim_us: template.anim_us,
            phase: Phase::Hidden,
        }
    }

    pub fn show(&mut self, now: Micros) {
        // Interrupting an animation out resumes from the matching point in.
        self.phase = match self.phase {
            Phase::Hidden => Phase::In(now),
            Phase::Out(t) => {
                let left = self.anim_us.saturating_sub(now.saturating_sub(t));
                Phase::In(now.saturating_sub(left))
            }
            p => p,
        };
    }

    pub fn hide(&mut self, now: Micros) {
        self.phase = match self.phase {
            Phase::Shown => Phase::Out(now),
            Phase::In(t) => {
                let done = now.saturating_sub(t).min(self.anim_us);
                Phase::Out(now.saturating_sub(self.anim_us - done))
            }
            p => p,
        };
    }

    pub fn on_air(&self) -> bool {
        !matches!(self.phase, Phase::Hidden)
    }

    pub fn look(&mut self, now: Micros) -> TitleLook {
        let p = match self.phase {
            Phase::Hidden => 0.0,
            Phase::Shown => 1.0,
            Phase::In(t) => self.ratio(now, t),
            Phase::Out(t) => 1.0 - self.ratio(now, t),
        };
        match self.phase {
            Phase::In(t) if now.saturating_sub(t) >= self.anim_us => self.phase = Phase::Shown,
            Phase::Out(t) if now.saturating_sub(t) >= self.anim_us => self.phase = Phase::Hidden,
            _ => {}
        }
        let (dx, dy) = match self.anim {
            TitleAnim::Fade => (0.0, 0.0),
            TitleAnim::SlideLeft => (-(1.0 - p) * 0.1, 0.0),
            TitleAnim::SlideUp => (0.0, (1.0 - p) * 0.1),
        };
        TitleLook {
            visible: p > 0.0,
            alpha: p,
            dx,
            dy,
        }
    }

    fn ratio(&self, now: Micros, start: Micros) -> f32 {
        if self.anim_us == 0 {
            return 1.0;
        }
        (now.saturating_sub(start).min(self.anim_us) as f32) / self.anim_us as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_are_valid() {
        for t in builtin_templates() {
            t.validate().unwrap();
        }
    }

    #[test]
    fn fields_fill_in_and_are_escaped() {
        let t = &builtin_templates()[0];
        let mut v = BTreeMap::new();
        v.insert("name".to_string(), "Ann <b>&\"Co\"".to_string());
        let html = t.render(&v).unwrap();
        assert_eq!(
            html,
            r#"<div class="lt"><b>Ann &lt;b&gt;&amp;&quot;Co&quot;</b><span></span></div>"#
        );
    }

    #[test]
    fn defaults_fill_missing_fields() {
        let html = builtin_templates()[1].render(&BTreeMap::new()).unwrap();
        assert!(html.contains("Welcome"));
    }

    #[test]
    fn bad_templates_are_caught() {
        let mut t = builtin_templates()[0].clone();
        t.html = "{{nope}}".into();
        assert_eq!(
            t.validate(),
            Err(TitleError::UnknownPlaceholder("nope".into()))
        );
        t.html = "{{name".into();
        assert_eq!(t.validate(), Err(TitleError::Unclosed));
        let mut t = builtin_templates()[0].clone();
        t.fields.push(t.fields[0].clone());
        assert_eq!(t.validate(), Err(TitleError::DuplicateField("name".into())));
    }

    #[test]
    fn animates_in_holds_and_out() {
        let mut p = TitlePlayer::new(&builtin_templates()[1], BTreeMap::new());
        assert!(!p.look(0).visible);
        p.show(1_000_000);
        assert!(p.on_air());
        assert!((p.look(1_300_000).alpha - 0.5).abs() < 1e-5);
        assert_eq!(p.look(5_000_000).alpha, 1.0);
        p.hide(6_000_000);
        assert!((p.look(6_300_000).alpha - 0.5).abs() < 1e-5);
        assert!(!p.look(7_000_000).visible);
        assert!(!p.on_air());
    }

    #[test]
    fn hiding_mid_animation_does_not_jump() {
        let mut p = TitlePlayer::new(&builtin_templates()[1], BTreeMap::new());
        p.show(0);
        let before = p.look(300_000).alpha; // halfway in
        p.hide(300_000);
        let after = p.look(300_000).alpha;
        assert!((before - after).abs() < 1e-5);
    }

    #[test]
    fn slide_title_moves_in() {
        let mut p = TitlePlayer::new(&builtin_templates()[0], BTreeMap::new());
        p.show(0);
        assert!(p.look(100_000).dx < 0.0);
        assert_eq!(p.look(900_000).dx, 0.0);
    }
}
