//! The settings file of a profile. It never holds a token.

#[cfg(test)]
mod account_tests;
mod ai;
#[cfg(test)]
mod ai_tests;
mod check;
pub mod edit;
mod github;
#[cfg(test)]
mod github_tests;
#[cfg(test)]
mod loop_tests;
pub mod setup;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use icu_normalizer::ComposingNormalizerBorrowed;

pub use ai::{AiConfig, AiProject, AiStories};
pub use github::{GitHubConfig, TokenFrom};

use crate::domain::Effort;
pub(crate) use crate::domain::{cloud_site, github_host};
use crate::files;
use crate::paths::with_profile;
use crate::pty::Network;

pub const DEFAULT_BRANCH: &str = "{type}/{key}-{title}";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub jira: Option<JiraConfig>,
    pub github: GitHubConfig,
    pub repos: Vec<RepoConfig>,
    /// Those that are left out of `repos` because their folder is missing.
    pub missing_repos: Vec<MissingRepo>,
    pub ai: AiConfig,
    pub of_loop: LoopConfig,
    /// Whether cruisectl reacts to clicks.
    pub mouse: bool,
    /// The key that leads out of a terminal, as the user wrote it.
    pub leave_terminal: Option<String>,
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
    /// `owner/name` on GitHub. Without it, the remote of the folder says it.
    pub github: Option<String>,
    /// The environments on GitHub that a deployment may go to after a yes. For all
    /// others, the user types the name.
    pub quick_environments: Vec<String>,
    pub jira_projects: Vec<String>,
    /// The agents that may see this code. Empty means none.
    pub agents: Vec<AgentEntry>,
    pub agent: Option<String>,
    pub reviewer: Option<String>,
    pub branch: String,
    pub test: Option<String>,
    pub ask_before_push: bool,
    /// How thoroughly Copilot reviews what agents built by themselves, if it does.
    /// Each review costs money.
    pub copilot_review: Option<Effort>,
    /// The pattern for the titles of their pull requests. Without it, the usual one
    /// of the repo counts.
    pub pr_title: Option<String>,
    /// The template for their descriptions, as a path in the repo. Without it, the usual
    /// one counts.
    pub pr_template: Option<String>,
    /// Whether their titles, commits and descriptions may tell everybody about a story.
    /// It only matters for a repo that is public.
    pub public_story: bool,
    /// The column of the stories that wait for the team. Without it, one is found by
    /// its name.
    pub review_column: Option<String>,
    /// The files with the text that new stories start with, by work type in
    /// lowercase. A relative path belongs to this repo.
    pub templates: BTreeMap<String, PathBuf>,
    /// What its tests may reach: servers with packages, and a port of this computer.
    /// Agents that change files get the servers as well.
    pub network: Network,
}

/// The limits for agents that work by themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopConfig {
    /// How many run at once in this profile. Another one has an engine of its own.
    pub agents: u32,
    /// No new story begins while so many pull requests of agents wait for the team.
    pub waiting_prs: u32,
    /// For one step of an agent.
    pub minutes: u32,
    pub turns: u32,
    /// For all steps of a story together.
    pub hours: u32,
    pub dollars: u32,
}

impl Default for LoopConfig {
    fn default() -> Self {
        Self {
            agents: 2,
            waiting_prs: 2,
            minutes: 60,
            turns: 200,
            hours: 4,
            dollars: 20,
        }
    }
}

/// What a repo without its folder still says, since another folder can have the same one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingRepo {
    /// The folder, as the user wrote it.
    pub folder: String,
    pub github: String,
    pub agents: Vec<AgentEntry>,
    pub quick_environments: Vec<String>,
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
            github: GitHubConfig::default(),
            repos: Vec::new(),
            missing_repos: Vec::new(),
            ai: AiConfig::default(),
            of_loop: LoopConfig::default(),
            mouse: true,
            leave_terminal: None,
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

    /// The same, or `None` if there is no such file. Whatever else is in the way, such as a
    /// link that leads nowhere, is a mistake: the user has settings then.
    pub fn load_if_there(file: &Path) -> Result<Option<Config>, Vec<ConfigProblem>> {
        if files::is_missing(file) {
            return Ok(None);
        }
        Self::load(file).map(Some)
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
