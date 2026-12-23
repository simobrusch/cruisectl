//! Finds out where a token works and who it belongs to.

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use reqwest::header::HeaderValue;
use reqwest::{Method, Request};
use serde::Deserialize;

use super::client::Client;
use super::error::{Failure, explain};
use super::wait;
use super::web::{Web, address};
use zeroize::Zeroizing;

use crate::clean::clean;
use crate::domain::Person;
use crate::ports::{LoginProblem, PortError};
use crate::secrets::{Secret, encoded_forms};

pub(super) const MYSELF: &str = "/rest/api/3/myself";
const TENANT: &str = "/_edge/tenant_info";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Myself {
    account_id: String,
    display_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tenant {
    cloud_id: String,
}

/// Finds out which base URL the token works with, and who the user is.
pub async fn connect(
    site: &str,
    email: &str,
    token: Secret,
) -> Result<(Client, Person), PortError> {
    connect_over(Web::new()?, site, email, &token).await
}

/// A token doesn't show whether it has scopes, and Jira takes those with scopes
/// only at another address. After too many wrong logins Jira blocks the account,
/// so each address is tried once.
pub(crate) async fn connect_over(
    web: Web,
    site: &str,
    email: &str,
    token: &Secret,
) -> Result<(Client, Person), PortError> {
    let base = web.site(site)?;
    let client = Client::new(web.clone(), base.clone(), email, token);
    let rejected = match who(&client).await {
        Ok(me) => return Ok((client, me)),
        Err(error @ PortError::Login(LoginProblem::Rejected | LoginProblem::MissingScope)) => error,
        Err(error) => return Err(error),
    };
    let tenant = Request::new(Method::GET, address(&base, TENANT, &[])?);
    let tenant = web.send(tenant).await.map_err(Failure::of_read)?;
    if let Some(pause) = wait::after_refusal(&tenant) {
        return Err(wait::busy_for(pause));
    }
    if tenant.status >= 500 {
        return Err(explain(&Method::GET, TENANT, &tenant, &[]));
    }
    let tenant = serde_json::from_slice::<Tenant>(&tenant.body).ok();
    let Some(base) = tenant.and_then(|tenant| web.cloud(&tenant.cloud_id)) else {
        return Err(rejected);
    };
    let client = Client::new(web, base, email, token);
    let me = who(&client).await?;
    Ok((client, me))
}

async fn who(client: &Client) -> Result<Person, PortError> {
    let me: Myself = client.get(MYSELF, &[]).await?;
    Ok(Person {
        id: me.account_id,
        name: clean(&me.display_name),
    })
}

/// The login as Jira wants it in every request.
pub(super) fn basic(email: &str, token: &Secret) -> HeaderValue {
    let login = Zeroizing::new(format!("{email}:{}", token.expose()));
    let header = Zeroizing::new(format!("Basic {}", BASE64_STANDARD.encode(&*login)));
    let mut value = HeaderValue::from_str(&header).expect("Base64 is plain text");
    value.set_sensitive(true);
    value
}

/// The token and the login, in every form that can turn up. All of them must stay hidden.
pub fn secret_forms(email: &str, token: &Secret) -> Vec<Secret> {
    let login = Secret::from(format!("{email}:{}", token.expose()));
    let encoded = encoded_forms(&login).into_iter().skip(1);
    encoded_forms(token).into_iter().chain(encoded).collect()
}
