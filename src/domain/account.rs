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

/// The end of every address of Jira Cloud.
const CLOUD: &str = ".atlassian.net";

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
