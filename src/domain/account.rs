use serde::{Deserialize, Serialize};

/// The account and the board in the settings. What was read from one must not
/// be shown for another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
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

/// The host of GitHub, and the end of those that it runs for companies.
const GITHUB: &str = "github.com";
const OF_COMPANIES: &str = ".ghe.com";

/// The host name of a site in Jira Cloud, in small letters. The login goes there,
/// so nothing else is one: no address, no other domain, and no letters that only
/// look like others.
pub(crate) fn cloud_site(site: &str) -> Option<String> {
    with_name(site, CLOUD)
}

/// A host of GitHub in small letters, as strict as [`cloud_site`] for the same reason.
pub(crate) fn github_host(host: &str) -> Option<String> {
    if host.eq_ignore_ascii_case(GITHUB) {
        return Some(GITHUB.into());
    }
    with_name(host, OF_COMPANIES)
}

/// `owner/name` of a repo on GitHub, which becomes a part of addresses.
pub(crate) fn is_github_repo(text: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    text.split_once('/').is_some_and(|(owner, name)| {
        let is_name = name.chars().all(|c| is_plain(c) || c == '.');
        let is_somewhere_else = ["", ".", ".."].contains(&name);
        !owner.is_empty() && owner.chars().all(is_plain) && is_name && !is_somewhere_else
    })
}

fn with_name(host: &str, end: &str) -> Option<String> {
    let host = host.to_ascii_lowercase();
    let name = host.strip_suffix(end)?;
    let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let is_name = !name.is_empty() && name.chars().all(is_plain);
    let is_odd = name.starts_with('-') || name.ends_with('-') || name.starts_with("xn--");
    (is_name && !is_odd).then_some(host)
}
