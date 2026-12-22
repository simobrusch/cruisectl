//! The settings file of a profile. It never holds a token.

mod check;
pub mod setup;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_BRANCH: &str = "{type}/{key}-{title}";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    pub jira: Option<JiraConfig>,
    pub repos: Vec<RepoConfig>,
    /// Keys the user changed, by action name.
    pub keys: BTreeMap<String, Vec<String>>,
    /// The line of each of these actions, to report mistakes in their keys.
    pub key_lines: BTreeMap<String, usize>,
    /// What is wrong but stops nothing, one line each.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JiraConfig {
    /// A host name such as `example.atlassian.net`.
    pub site: String,
    pub email: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoConfig {
    pub path: PathBuf,
    pub jira_projects: Vec<String>,
    /// The agents that may see this code. Empty means none.
    pub agents: Vec<AgentEntry>,
    pub agent: Option<String>,
    pub reviewer: Option<String>,
    pub branch: String,
    pub test: Option<String>,
    pub ask_before_push: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentEntry {
    pub name: String,
    /// The models the agent may use, such as `ollama/*`.
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigProblem {
    /// Starts at 1; 0 if the problem is not on a line.
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ConfigProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl Config {
    /// Reads a settings file and reports all its mistakes. A missing repo folder
    /// is only a warning, and that repo is left out.
    pub fn load(file: &Path) -> Result<Config, Vec<ConfigProblem>> {
        let text = fs::read_to_string(file).map_err(|error| {
            vec![ConfigProblem {
                line: 0,
                message: format!("Could not read {}: {}.", file.display(), error.kind()),
            }]
        })?;
        Self::parse(&text, std::env::home_dir().as_deref())
    }

    /// Like [`Config::load`], with the folder that `~` stands for.
    pub fn parse(text: &str, home: Option<&Path>) -> Result<Config, Vec<ConfigProblem>> {
        check::parse(text, home)
    }
}

/// A site is a bare host name, without `https://`, a path or a login.
fn is_host_name(site: &str) -> bool {
    !site.is_empty() && !site.contains([':', '/', '@', ' '])
}

fn expand_home(path: &str, home: Option<&Path>) -> PathBuf {
    match (path.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home.to_path_buf(),
        (Some(rest), Some(home)) if rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(path),
    }
}
