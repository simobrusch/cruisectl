//! The checks for `[github]` and for the repos on GitHub.

use toml::de::{DeTable, DeValue};

use super::Checker;
use crate::config::{GitHubConfig, TokenFrom, github_host};
use crate::domain::is_github_repo;

const TABLE_MESSAGE: &str = "\"github\" must be a table, like [github].";
const HOST_MESSAGE: &str = "Write github.com, or an address like example.ghe.com.";
const USER_MESSAGE: &str = "Write the name of your GitHub account, like alex, without an @.";
const LOGIN_MESSAGE: &str = "Write \"gh\" for the login of gh, or \"own\" for the token of \
    cruisectl login github. Remove the line to try both.";
const REPO_MESSAGE: &str = "Write the owner and the name of the repo, like shop/pay.";
const ENVIRONMENT_MESSAGE: &str = "Write the name of an environment, like staging.";

impl Checker<'_> {
    pub(super) fn github(&mut self, document: &DeTable<'_>) -> GitHubConfig {
        let usual = GitHubConfig::default();
        let Some(value) = document.get("github") else {
            return usual;
        };
        let DeValue::Table(table) = value.get_ref() else {
            self.report(value.span().start, TABLE_MESSAGE);
            return usual;
        };
        self.unknown_fields(table, &["host", "user", "login", "ai_reviewers"]);
        let host = self.checked(table, "host", github_host, HOST_MESSAGE);
        let user = |name: &str| is_user(name).then(|| name.to_string());
        let names = self.texts(table, "ai_reviewers").into_iter();
        GitHubConfig {
            host: host.unwrap_or(usual.host),
            user: self.checked(table, "user", user, USER_MESSAGE),
            token: self
                .checked(table, "login", token_from, LOGIN_MESSAGE)
                .unwrap_or_default(),
            ai_reviewers: names.map(|(name, _)| name).collect(),
        }
    }

    pub(super) fn github_repo(&mut self, table: &DeTable<'_>) -> Option<String> {
        let repo = |name: &str| is_github_repo(name).then(|| name.to_string());
        self.checked(table, "github", repo, REPO_MESSAGE)
    }

    /// They stay exactly as written, because GitHub's own names are compared with them.
    pub(super) fn quick_environments(&mut self, table: &DeTable<'_>) -> Vec<String> {
        let mut names = Vec::new();
        for (name, at) in self.texts(table, "quick_environments") {
            if name.trim().is_empty() {
                self.report(at, ENVIRONMENT_MESSAGE);
            } else {
                names.push(name);
            }
        }
        names
    }

    /// What `read` makes of a text, or the message if that is nothing.
    fn checked<T>(
        &mut self,
        table: &DeTable<'_>,
        key: &str,
        read: impl Fn(&str) -> Option<T>,
        message: &str,
    ) -> Option<T> {
        let (text, at) = self.text(table, key)?;
        let found = read(&text);
        if found.is_none() {
            self.report(at, message);
        }
        found
    }
}

/// Names of company accounts have a `_` too.
fn is_user(name: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    !name.is_empty() && name.chars().all(is_plain)
}

fn token_from(text: &str) -> Option<TokenFrom> {
    match text {
        "gh" => Some(TokenFrom::Gh),
        "own" => Some(TokenFrom::Own),
        _ => None,
    }
}
