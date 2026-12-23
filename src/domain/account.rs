use serde::{Deserialize, Serialize};

/// The account and the board in the settings. What was read from one must not
/// be shown for another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JiraAccount {
    /// The host name.
    pub site: String,
    pub email: String,
    /// Jira's number of the board.
    pub board: u64,
}

impl JiraAccount {
    /// On the same site, a key means the same story, whoever is logged in.
    pub fn has_same_site(&self, other: &Self) -> bool {
        self.site.eq_ignore_ascii_case(&other.site)
    }

    pub fn has_same_email(&self, other: &Self) -> bool {
        self.email.eq_ignore_ascii_case(&other.email)
    }
}
