//! The checks for what agents may do by themselves.

use std::ops::RangeInclusive;

use toml::de::{DeTable, DeValue};

use super::Checker;
use crate::config::LoopConfig;
use crate::domain::Effort;

const EFFORT_MESSAGE: &str = "\"copilot_review\" must be \"off\", \"lite\" or \"balanced\".";
const TEMPLATE_MESSAGE: &str =
    "\"pr_template\" must be the path of a file in the repo, like docs/pr.md.";
const PARTS: [&str; 3] = ["{type}", "{key}", "{title}"];

impl Checker<'_> {
    pub(super) fn of_loop(&mut self, document: &DeTable<'_>) -> LoopConfig {
        let usual = LoopConfig::default();
        let Some(value) = document.get("loop") else {
            return usual;
        };
        let DeValue::Table(table) = value.get_ref() else {
            self.report(value.span().start, "\"loop\" must be a table, like [loop].");
            return usual;
        };
        self.unknown_fields(
            table,
            &[
                "agents",
                "waiting_prs",
                "minutes",
                "turns",
                "hours",
                "dollars",
            ],
        );
        LoopConfig {
            agents: self.limit(table, "agents", 1..=20, usual.agents),
            waiting_prs: self.limit(table, "waiting_prs", 1..=100, usual.waiting_prs),
            minutes: self.limit(table, "minutes", 1..=24 * 60, usual.minutes),
            turns: self.limit(table, "turns", 1..=10_000, usual.turns),
            hours: self.limit(table, "hours", 1..=7 * 24, usual.hours),
            dollars: self.limit(table, "dollars", 1..=10_000, usual.dollars),
        }
    }

    fn limit(
        &mut self,
        table: &DeTable<'_>,
        key: &str,
        range: RangeInclusive<u32>,
        usual: u32,
    ) -> u32 {
        let Some(value) = table.get(key) else {
            return usual;
        };
        let number = value.get_ref().as_integer();
        let number = number.and_then(|x| u32::from_str_radix(x.as_str(), x.radix()).ok());
        number.filter(|x| range.contains(x)).unwrap_or_else(|| {
            let (least, most) = range.into_inner();
            let message = format!("\"{key}\" must be a whole number from {least} to {most}.");
            self.report(value.span().start, message);
            usual
        })
    }

    /// `None` if Copilot isn't asked.
    pub(super) fn copilot_review(&mut self, repo: &DeTable<'_>) -> Option<Effort> {
        let value = repo.get("copilot_review")?;
        match value.get_ref().as_str() {
            Some("off") => None,
            Some("lite") => Some(Effort::Lite),
            Some("balanced") => Some(Effort::Balanced),
            _ => {
                self.report(value.span().start, EFFORT_MESSAGE);
                None
            }
        }
    }

    pub(super) fn pr_title(&mut self, repo: &DeTable<'_>) -> Option<String> {
        let (pattern, at) = self.text(repo, "pr_title")?;
        let rest = PARTS
            .iter()
            .fold(pattern.clone(), |rest, part| rest.replace(part, ""));
        let message = if rest.contains(['{', '}']) {
            "\"pr_title\" can only have the parts {type}, {key} and {title}."
        } else if !pattern.contains("{title}") && !pattern.contains("{key}") {
            "\"pr_title\" needs {title} or {key}, or all pull requests would have the same one."
        } else if pattern.contains(char::is_control) {
            "\"pr_title\" must fit on one line."
        } else {
            return Some(pattern);
        };
        self.report(at, message);
        None
    }

    pub(super) fn pr_template(&mut self, repo: &DeTable<'_>) -> Option<String> {
        let (path, at) = self.text(repo, "pr_template")?;
        let path = path.trim().trim_start_matches("./");
        let is_inside = !path.is_empty() && path.split('/').all(|part| !["", ".."].contains(&part));
        if !is_inside || path.contains(char::is_control) {
            self.report(at, TEMPLATE_MESSAGE);
            return None;
        }
        Some(path.into())
    }

    pub(super) fn review_column(&mut self, repo: &DeTable<'_>) -> Option<String> {
        let (column, at) = self.text(repo, "review_column")?;
        let column = column.trim();
        if column.is_empty() {
            self.report(at, "\"review_column\" must be the name of a column.");
            return None;
        }
        Some(column.into())
    }
}
