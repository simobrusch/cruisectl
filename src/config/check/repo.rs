//! The checks for one `[[repos]]` entry.

use toml::de::{DeTable, DeValue};

use super::{Checker, Value, suggestion};
use crate::config::{AgentEntry, AiProject, DEFAULT_BRANCH, MissingRepo, RepoConfig, expand_home};

const AGENTS: [&str; 4] = ["claude", "copilot", "gemini", "opencode"];
/// This reviewer can also run on GitHub, so it does not need to see the code here.
const GITHUB_REVIEWER: &str = "copilot";
const LIST_MESSAGE: &str = "\"repos\" must be a list of tables, like [[repos]].";
const FIELDS: [&str; 19] = [
    "path",
    "github",
    "quick_environments",
    "jira_projects",
    "agents",
    "agent",
    "reviewer",
    "branch",
    "test",
    "ask_before_push",
    "copilot_review",
    "pr_title",
    "pr_template",
    "public_story",
    "review_column",
    "templates",
    "ai_stories",
    "package_servers",
    "local_port",
];

impl Checker<'_> {
    pub(super) fn repos(&mut self, value: &Value<'_>) -> Vec<RepoConfig> {
        let DeValue::Array(items) = value.get_ref() else {
            self.report(value.span().start, LIST_MESSAGE);
            return Vec::new();
        };
        let mut repos = Vec::new();
        for item in items {
            match item.get_ref() {
                DeValue::Table(table) => repos.extend(self.repo(table, item.span().start)),
                _ => self.report(item.span().start, LIST_MESSAGE),
            }
        }
        repos
    }

    fn repo(&mut self, table: &DeTable<'_>, at: usize) -> Option<RepoConfig> {
        self.unknown_fields(table, &FIELDS);
        let written = self.required(table, "path", at);
        let path = written.as_ref();
        let path = path.and_then(|(path, at)| self.folder(path, *at));
        let agents = self.agents(table);
        let agent = self.chosen(table, "agent", &agents, None);
        let reviewer = self.chosen(table, "reviewer", &agents, Some(GITHUB_REVIEWER));
        let projects = self.texts(table, "jira_projects");
        let projects: Vec<_> = projects.into_iter().map(|(project, _)| project).collect();
        let stories = self.ai_stories(table);
        self.ai_projects.push(AiProject {
            jira_projects: projects.clone(),
            agents: agents.clone(),
            stories,
        });
        let branch = self.text(table, "branch").map(|(branch, _)| branch);
        let github = self.github_repo(table);
        let quick_environments = self.quick_environments(table);
        if let (None, Some((folder, _)), Some(github)) = (&path, written, &github) {
            self.missing_repos.push(MissingRepo {
                folder,
                github: github.clone(),
                agents: agents.clone(),
                quick_environments: quick_environments.clone(),
            });
        }
        Some(RepoConfig {
            github,
            quick_environments,
            jira_projects: projects,
            agent,
            reviewer,
            branch: branch.unwrap_or_else(|| DEFAULT_BRANCH.to_string()),
            test: self.text(table, "test").map(|(test, _)| test),
            ask_before_push: self.flag(table, "ask_before_push", false),
            copilot_review: self.copilot_review(table),
            pr_title: self.pr_title(table),
            pr_template: self.pr_template(table),
            public_story: self.flag(table, "public_story", false),
            review_column: self.review_column(table),
            templates: self.templates(table),
            network: self.network(table),
            agents,
            path: path?,
        })
    }

    fn folder(&mut self, written: &str, at: usize) -> Option<std::path::PathBuf> {
        let path = expand_home(written, self.home);
        if !path.is_absolute() {
            self.report(at, "\"path\" must start with / or ~/.");
            return None;
        }
        let real = path.canonicalize().ok().filter(|real| real.is_dir());
        let Some(real) = real else {
            // Perhaps on a disk that is not plugged in, so not a mistake.
            let warning = format!("The repo folder \"{written}\" is missing, so it is left out.");
            self.warnings.push(warning);
            return None;
        };
        if let Some((_, line)) = self.seen.iter().find(|(seen, _)| *seen == real) {
            let message =
                format!("This repo is already listed on line {line}. Remove one of the two.");
            self.report(at, message);
        } else {
            self.seen.push((real, self.line_of(at)));
        }
        Some(path)
    }

    fn agents(&mut self, table: &DeTable<'_>) -> Vec<AgentEntry> {
        let entries = self.entries(table, "agents");
        let mut agents = Vec::new();
        for (entry, at) in entries {
            if AGENTS.contains(&entry.name.as_str()) {
                agents.push(entry);
            } else {
                self.unknown_agent(&entry.name, at);
            }
        }
        agents
    }

    /// A list of names, each perhaps with a model, and where they are.
    pub(super) fn entries(&mut self, table: &DeTable<'_>, key: &str) -> Vec<(AgentEntry, usize)> {
        let mut entries = Vec::new();
        for (entry, at) in self.texts(table, key) {
            let (name, model) = match entry.split_once(':') {
                Some((name, model)) => (name.trim(), Some(model.trim())),
                None => (entry.trim(), None),
            };
            if name.is_empty() || model == Some("") {
                self.report(at, "An agent is a name, or \"name: model-pattern\".");
                continue;
            }
            let entry = AgentEntry {
                name: name.to_string(),
                model: model.map(str::to_string),
            };
            entries.push((entry, at));
        }
        entries
    }

    fn unknown_agent(&mut self, name: &str, at: usize) {
        let advice = match suggestion(name, &AGENTS) {
            Some(meant) => format!("Did you mean \"{meant}\"?"),
            None => "Use claude, copilot, gemini or opencode.".to_string(),
        };
        self.report(at, format!("\"{name}\" is not a known agent. {advice}"));
    }

    /// The `agent` or `reviewer` setting, which must be one of the listed agents.
    fn chosen(
        &mut self,
        table: &DeTable<'_>,
        key: &str,
        agents: &[AgentEntry],
        unlisted: Option<&str>,
    ) -> Option<String> {
        let (name, at) = self.text(table, key)?;
        let listed = agents.iter().any(|agent| agent.name == name);
        if !listed && unlisted != Some(name.as_str()) {
            let message =
                format!("\"{name}\" is not in \"agents\". Add it there or pick a listed one.");
            self.report(at, message);
        }
        Some(name)
    }

    pub(super) fn flag(&mut self, table: &DeTable<'_>, key: &str, default: bool) -> bool {
        let Some(value) = table.get(key) else {
            return default;
        };
        value.get_ref().as_bool().unwrap_or_else(|| {
            self.report(
                value.span().start,
                format!("\"{key}\" must be true or false."),
            );
            default
        })
    }
}
