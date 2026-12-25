//! Which GitHub is used, and as whom.

/// The settings about GitHub, which work without any of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubConfig {
    /// `github.com`, or the host of a company such as `example.ghe.com`.
    pub host: String,
    /// Whoever this profile is for. Any other login is refused.
    pub user: Option<String>,
    pub token: TokenFrom,
    /// Accounts that count as an AI, although GitHub calls them a person.
    pub ai_reviewers: Vec<String>,
}

/// Where the login comes from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TokenFrom {
    /// From gh if it is logged in, else the user's own token.
    #[default]
    Any,
    Gh,
    /// What `cruisectl login github` saved.
    Own,
}

impl Default for GitHubConfig {
    fn default() -> Self {
        Self {
            host: "github.com".into(),
            user: None,
            token: TokenFrom::default(),
            ai_reviewers: Vec::new(),
        }
    }
}
