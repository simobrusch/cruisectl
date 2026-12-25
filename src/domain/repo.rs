//! The repos that we read from GitHub.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repo {
    /// With its owner, such as `shop/pay`.
    pub id: String,
    /// `None` if it is unknown.
    pub default_branch: Option<String>,
    pub right: RepoRight,
    /// When GitHub last answered about all of it. A repo that can't be read keeps
    /// its old data, and this says how old they are.
    pub synced_at: Option<Timestamp>,
    /// Whether its pull requests were ever read, so that one we don't know is gone.
    /// The login may have no right to the rest.
    #[serde(default)]
    pub knows_prs: bool,
    /// Environments that need only a yes instead of their typed name. The settings
    /// are read for each question about an approval, so nobody else fills this in.
    #[serde(default)]
    pub quick_environments: Vec<String>,
}

/// What the user may do in a repo, from the least to the most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RepoRight {
    Unknown,
    Read,
    Triage,
    Write,
    Maintain,
    Admin,
}

impl RepoRight {
    /// Whether the user may merge and start workflows. `None` if it is unknown.
    pub fn may_write(self) -> Option<bool> {
        (self != Self::Unknown).then_some(self >= Self::Write)
    }
}
