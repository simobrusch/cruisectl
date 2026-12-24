//! The checks for what the settings say about AI.

use std::mem;

use toml::de::{DeTable, DeValue};

use super::Checker;
use crate::config::{AgentEntry, AiConfig, AiStories};

const PROGRAMS: [&str; 3] = ["claude", "copilot", "opencode"];

impl Checker<'_> {
    /// Call this after the repos were read.
    pub(super) fn ai(&mut self, document: &DeTable<'_>) -> AiConfig {
        let projects = mem::take(&mut self.ai_projects);
        let nothing = AiConfig {
            projects,
            ..AiConfig::default()
        };
        let Some(value) = document.get("ai") else {
            return nothing;
        };
        let DeValue::Table(table) = value.get_ref() else {
            self.report(value.span().start, "\"ai\" must be a table, like [ai].");
            return nothing;
        };
        self.unknown_fields(table, &["programs", "variables"]);
        let has_list = table.get("programs").is_some();
        let programs = self.programs(table);
        let variables = self.texts(table, "variables").into_iter();
        AiConfig {
            programs: has_list.then_some(programs),
            variables: variables.map(|(name, _)| name).collect(),
            ..nothing
        }
    }

    fn programs(&mut self, table: &DeTable<'_>) -> Vec<AgentEntry> {
        let mut programs = Vec::new();
        for (entry, at) in self.entries(table, "programs") {
            if PROGRAMS.contains(&entry.name.as_str()) {
                programs.push(entry);
                continue;
            }
            let name = entry.name;
            let text = "can't write stories. Use claude, copilot or opencode.";
            self.report(at, format!("\"{name}\" {text}"));
        }
        programs
    }

    pub(super) fn ai_stories(&mut self, table: &DeTable<'_>) -> Option<AiStories> {
        let value = table.get("ai_stories")?;
        match value.get_ref().as_str() {
            Some("create") => Some(AiStories::Create),
            Some("draft") => Some(AiStories::Draft),
            _ => {
                let text = "\"ai_stories\" must be \"create\" or \"draft\".";
                self.report(value.span().start, text);
                None
            }
        }
    }
}
