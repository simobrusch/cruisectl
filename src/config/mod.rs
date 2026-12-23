//! The settings file of a profile. It never holds a token.

#[cfg(test)]
mod account_tests;
mod check;
pub mod edit;
pub mod setup;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use icu_normalizer::ComposingNormalizerBorrowed;

use crate::paths::with_profile;

/// The end of every address of Jira Cloud.
const CLOUD: &str = ".atlassian.net";
pub const DEFAULT_BRANCH: &str = "{type}/{key}-{title}";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub jira: Option<JiraConfig>,
    pub repos: Vec<RepoConfig>,
    /// Whether cruisectl reacts to clicks.
    pub mouse: bool,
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
    /// Jira's number of the board to show. The setup asks for it if it is missing.
    pub board: Option<u64>,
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
    /// The files with the text that new stories start with, by work type in
    /// lowercase. A relative path belongs to this repo.
    pub templates: BTreeMap<String, PathBuf>,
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

impl Default for Config {
    fn default() -> Self {
        Self {
            jira: None,
            repos: Vec::new(),
            mouse: true,
            keys: BTreeMap::new(),
            key_lines: BTreeMap::new(),
            warnings: Vec::new(),
        }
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

/// The mistakes in a settings file as one text. `flags` name the profile in the
/// commands that it suggests.
pub fn explain(file: &Path, problems: &[ConfigProblem], flags: &str) -> String {
    let file = file.display();
    let text = match problems {
        // It names the file itself.
        [problem] if problem.line == 0 => problem.message.clone(),
        [problem] => format!("There is a mistake in {file}, {problem}"),
        _ => {
            let lines: Vec<_> = problems
                .iter()
                .map(|problem| format!("\n{problem}"))
                .collect();
            format!(
                "There are {} mistakes in {file}:{}",
                problems.len(),
                lines.concat()
            )
        }
    };
    with_profile(&text, flags)
}

/// The host name of a site in Jira Cloud, in small letters. The login goes there,
/// so nothing else is one: no address, no other domain, and no letters that only
/// look like others.
pub(crate) fn cloud_site(site: &str) -> Option<String> {
    let site = site.to_ascii_lowercase();
    let name = site.strip_suffix(CLOUD)?;
    let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let is_name = !name.is_empty() && name.chars().all(is_plain);
    let is_odd = name.starts_with('-') || name.ends_with('-') || name.starts_with("xn--");
    (is_name && !is_odd).then_some(site)
}

/// Whether this can be the email of an account. Only Jira knows if it is one.
/// A `:` is not possible, as it ends the email in a login.
pub(crate) fn is_email(email: &str) -> bool {
    let is_odd = |c: char| c.is_whitespace() || c.is_control() || c == ':';
    let parts = email.split_once('@').filter(|_| !email.contains(is_odd));
    parts.is_some_and(|(name, host)| !(name.is_empty() || host.is_empty() || host.contains('@')))
}

/// The name of a work type as a key. Upper and lower case make no difference,
/// nor how letters such as `é` are put together.
pub(crate) fn work_type_key(name: &str) -> String {
    let nfc = ComposingNormalizerBorrowed::new_nfc();
    let name = nfc.normalize(name).to_lowercase();
    nfc.normalize(&name).into_owned()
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
