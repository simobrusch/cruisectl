//! Decides where a login for Jira may go.

use reqwest::Url;

use crate::config::cloud_site;
use crate::http::address;
use crate::http::web::Web;
use crate::ports::PortError;

/// Where Atlassian takes tokens with scopes.
const API_HOST: &str = "api.atlassian.com";

/// The address of a site in Jira Cloud, which has to be a bare host name.
pub(super) fn site(web: &Web, site: &str) -> Result<Url, PortError> {
    let site = cloud_site(site);
    let url = site.and_then(|site| Url::parse(&format!("{}://{site}", web.scheme())).ok());
    url.ok_or_else(|| {
        PortError::Refused(
            "The Jira site in your settings isn't valid. \
             Write an address of Jira Cloud, like example.atlassian.net."
                .into(),
        )
    })
}

/// The address for tokens with scopes. The ID comes from outside.
pub(super) fn cloud(web: &Web, id: &str) -> Option<Url> {
    let is_id = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let url = format!("{}://{API_HOST}/ex/jira/{id}", web.scheme());
    is_id.then(|| Url::parse(&url).ok()).flatten()
}

/// The address of `path` below `base`. Story keys and IDs in it come from Jira,
/// so it must not be able to leave `base`.
pub(super) fn address(base: &Url, path: &str, query: &[(&str, &str)]) -> Result<Url, PortError> {
    let parts = path.strip_prefix('/').map(|path| path.split('/').collect());
    let url = parts.and_then(|parts: Vec<_>| address::address(base, &parts, query));
    url.ok_or_else(|| {
        PortError::Refused(
            "cruisectl built a wrong address for Jira, so nothing was sent. Please report this."
                .into(),
        )
    })
}
