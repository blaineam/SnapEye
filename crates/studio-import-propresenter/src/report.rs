//! The import report: what was preserved, approximated and dropped, per source file. Nothing the
//! importer cannot carry over is silently lost; it is listed here.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Carried over faithfully.
    Preserved,
    /// Carried over with a visible difference (named in `detail`).
    Approximated,
    /// Not carried over (no equivalent in Studio); listed so nothing disappears silently.
    Dropped,
    /// Data the importer does not know the meaning of, kept as a note.
    Unknown,
    /// The file or part could not be read at all.
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportItem {
    pub severity: Severity,
    /// Short area name: "text", "fonts", "background", "arrangements", "macros", ...
    pub area: String,
    pub detail: String,
    /// The source file (library-relative name) this concerns; empty for whole-import items.
    pub source: String,
    /// How many times the same thing happened (merged duplicates).
    pub count: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportReport {
    pub items: Vec<ReportItem>,
    pub files_read: u32,
    pub files_failed: u32,
}

impl ImportReport {
    pub fn add(&mut self, severity: Severity, source: &str, area: &str, detail: impl Into<String>) {
        let detail = detail.into();
        if let Some(i) = self.items.iter_mut().find(|i| {
            i.severity == severity && i.area == area && i.source == source && i.detail == detail
        }) {
            i.count = i.count.saturating_add(1);
            return;
        }
        // A runaway file cannot make the report unbounded.
        if self.items.len() >= 20_000 {
            return;
        }
        self.items.push(ReportItem {
            severity,
            area: area.into(),
            detail,
            source: source.into(),
            count: 1,
        });
    }
    pub fn preserved(&mut self, source: &str, area: &str, detail: impl Into<String>) {
        self.add(Severity::Preserved, source, area, detail);
    }
    pub fn approximated(&mut self, source: &str, area: &str, detail: impl Into<String>) {
        self.add(Severity::Approximated, source, area, detail);
    }
    pub fn dropped(&mut self, source: &str, area: &str, detail: impl Into<String>) {
        self.add(Severity::Dropped, source, area, detail);
    }
    pub fn unknown(&mut self, source: &str, area: &str, detail: impl Into<String>) {
        self.add(Severity::Unknown, source, area, detail);
    }
    pub fn failed(&mut self, source: &str, area: &str, detail: impl Into<String>) {
        self.files_failed += 1;
        self.add(Severity::Failed, source, area, detail);
    }
    pub fn merge(&mut self, other: ImportReport) {
        self.files_read += other.files_read;
        self.files_failed += other.files_failed;
        for it in other.items {
            if let Some(i) = self.items.iter_mut().find(|i| {
                i.severity == it.severity
                    && i.area == it.area
                    && i.source == it.source
                    && i.detail == it.detail
            }) {
                i.count = i.count.saturating_add(it.count);
            } else if self.items.len() < 20_000 {
                self.items.push(it);
            }
        }
    }
    pub fn count(&self, s: Severity) -> u32 {
        self.items
            .iter()
            .filter(|i| i.severity == s)
            .fold(0u32, |a, i| a.saturating_add(i.count))
    }
    pub fn has(&self, s: Severity, area: &str) -> bool {
        self.items.iter().any(|i| i.severity == s && i.area == area)
    }
    /// Plain-text rendering for the import dialog and for saving next to the project.
    pub fn to_text(&self) -> String {
        let mut o = format!(
            "{} file(s) read, {} failed. Preserved {}, approximated {}, dropped {}, unknown {}.\n",
            self.files_read,
            self.files_failed,
            self.count(Severity::Preserved),
            self.count(Severity::Approximated),
            self.count(Severity::Dropped),
            self.count(Severity::Unknown),
        );
        for (sev, title) in [
            (Severity::Failed, "Could not read"),
            (Severity::Dropped, "Not carried over"),
            (Severity::Approximated, "Approximated"),
            (Severity::Unknown, "Unknown data (kept as a note)"),
            (Severity::Preserved, "Preserved"),
        ] {
            let mut any = false;
            for i in self.items.iter().filter(|i| i.severity == sev) {
                if !any {
                    o.push_str(&format!("\n{title}:\n"));
                    any = true;
                }
                let src = if i.source.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", i.source)
                };
                let n = if i.count > 1 {
                    format!(" x{}", i.count)
                } else {
                    String::new()
                };
                o.push_str(&format!("  - {}: {}{}{}\n", i.area, i.detail, n, src));
            }
        }
        o
    }
}
