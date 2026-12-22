//! The settings file of a profile. It never holds a token.

mod check;
pub mod setup;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use reqwest::Url;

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

/// Whether a site is a bare host name, without `https://`, a path or a login.
/// The login goes there, so nothing is left to interpretation: whoever parses
/// the address has to find the same host.
pub(crate) fn is_host_name(site: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let labels_are_fine = site
        .split('.')
        .all(|x| !x.is_empty() && x.chars().all(is_plain));
    // `domain` is empty for IP addresses, of which `127.1` is one too.
    let same_host = |url: Url| url.domain() == Some(site.to_lowercase().as_str());
    labels_are_fine && Url::parse(&format!("https://{site}")).is_ok_and(same_host)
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
