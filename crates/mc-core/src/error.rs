//! Fatal error types (`net.minecraft.util.MinecraftError`, `ReportedException`).
//!
//! Java signals unrecoverable conditions by throwing `ReportedException`, which
//! carries a `CrashReport` (a description, a cause and named categories of
//! key/value detail lines). The Rust port models the same data as an error
//! value so it can travel through `Result` instead of unwinding. Rendering a
//! full `crash-reports/crash-<date>-server.txt` file belongs to `CrashReport`
//! (Phase B1); this type already holds everything that file needs.

use std::error::Error;
use std::fmt;

/// `net.minecraft.util.MinecraftError`: an empty, unrecoverable error used to
/// abort the game loop without producing a crash report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, thiserror::Error)]
#[error("MinecraftError")]
pub struct MinecraftError;

/// One named category of a crash report (`CrashReportCategory`), holding
/// `addCrashSection(key, value)` entries in insertion order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashCategory {
    /// Category heading, e.g. `"NBT Tag"`.
    pub name: String,
    /// `(key, value)` detail lines.
    pub sections: Vec<(String, String)>,
}

impl CrashCategory {
    /// Creates an empty category.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            sections: Vec::new(),
        }
    }

    /// `addCrashSection(key, value)`.
    pub fn add_section(mut self, key: impl Into<String>, value: impl fmt::Display) -> Self {
        self.sections.push((key.into(), value.to_string()));
        self
    }
}

/// `net.minecraft.util.ReportedException`: a crash with a description
/// (`getMessage()`), an optional cause (`getCause()`) and detail categories.
#[derive(Debug)]
pub struct ReportedException {
    description: String,
    cause: Option<Box<dyn Error + Send + Sync + 'static>>,
    categories: Vec<CrashCategory>,
}

impl ReportedException {
    /// `CrashReport.makeCrashReport(cause, description)`.
    pub fn new(
        description: impl Into<String>,
        cause: Option<Box<dyn Error + Send + Sync + 'static>>,
    ) -> Self {
        Self {
            description: description.into(),
            cause,
            categories: Vec::new(),
        }
    }

    /// Appends a detail category (`makeCategory`).
    pub fn with_category(mut self, category: CrashCategory) -> Self {
        self.categories.push(category);
        self
    }

    /// The crash description (`getMessage()`).
    pub fn description(&self) -> &str {
        &self.description
    }

    /// Detail categories in insertion order.
    pub fn categories(&self) -> &[CrashCategory] {
        &self.categories
    }
}

impl fmt::Display for ReportedException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.description)
    }
}

impl Error for ReportedException {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause.as_deref().map(|e| e as &(dyn Error + 'static))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reported_exception_exposes_description_cause_and_categories() {
        let cause: Box<dyn Error + Send + Sync> = Box::new(std::io::Error::other("eof"));
        let ex = ReportedException::new("Loading NBT data", Some(cause)).with_category(
            CrashCategory::new("NBT Tag")
                .add_section("Tag name", "[UNNAMED TAG]")
                .add_section("Tag type", 10),
        );
        assert_eq!(ex.to_string(), "Loading NBT data");
        assert_eq!(ex.source().map(|e| e.to_string()).as_deref(), Some("eof"));
        assert_eq!(
            ex.categories()[0].sections,
            vec![
                ("Tag name".to_owned(), "[UNNAMED TAG]".to_owned()),
                ("Tag type".to_owned(), "10".to_owned())
            ]
        );
        assert_eq!(MinecraftError.to_string(), "MinecraftError");
    }
}
