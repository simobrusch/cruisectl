//! The checks for the `templates` of a repo.

use std::collections::BTreeMap;
use std::path::PathBuf;

use toml::de::{DeTable, DeValue};

use super::Checker;
use crate::config::{expand_home, work_type_key};

const TABLE_MESSAGE: &str = "\"templates\" must be a table, like { story = \"docs/story.md\" }.";

impl Checker<'_> {
    /// The paths by work type. Whether a file exists is only found out when a
    /// story is written: a missing one must not stop the start.
    pub(super) fn templates(&mut self, repo: &DeTable<'_>) -> BTreeMap<String, PathBuf> {
        let Some(value) = repo.get("templates") else {
            return BTreeMap::new();
        };
        let DeValue::Table(table) = value.get_ref() else {
            self.report(value.span().start, TABLE_MESSAGE);
            return BTreeMap::new();
        };
        let mut templates = BTreeMap::new();
        for key in table.keys() {
            let name: &str = key.get_ref();
            let Some(path) = self.template(table, name) else {
                continue;
            };
            // Work types can have any name, so there is no list to check against.
            if templates.insert(work_type_key(name), path).is_some() {
                let message =
                    format!("\"{name}\" is listed twice. Upper and lower case make no difference.");
                self.report(key.span().start, message);
            }
        }
        templates
    }

    fn template(&mut self, table: &DeTable<'_>, name: &str) -> Option<PathBuf> {
        let (written, at) = self.text(table, name)?;
        let path = expand_home(&written, self.home);
        // A `~` that is still there would be taken for a folder in the repo.
        if written.trim().is_empty() || path.starts_with("~") || is_other_home(&written) {
            let message =
                format!("\"{name}\" must be a path, like ~/team/story.md or docs/story.md.");
            self.report(at, message);
            return None;
        }
        Some(path)
    }
}

/// Whether it is written like the home folder of someone else, `~kim/story.md`.
fn is_other_home(written: &str) -> bool {
    written.starts_with('~') && !written.starts_with("~/")
}

#[cfg(test)]
#[path = "template_tests.rs"]
mod tests;
