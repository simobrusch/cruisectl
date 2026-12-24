//! Asks a service whose login this is. Only its own answer counts, since an agent can
//! write anything beside a login.

use async_trait::async_trait;
use reqwest::header::HeaderValue;
use reqwest::{Method, Request, Url};
use serde_json::Value;

use super::account::Account;
use crate::http::login::Login;
use crate::http::web::Web;

/// Not in the public documentation of the service, but its own programs ask there.
/// Without a clear answer no login is taken back, so a change costs a new login at
/// worst.
const PLACE: &str = "api.anthropic.com/api/oauth/profile";
const VERSION: (&str, &str) = ("anthropic-beta", "oauth-2025-04-20");

/// It has no `Debug`, so that no account gets into a log.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Owner {
    Is(Account),
    /// The service doesn't take it.
    Nobody,
    /// Nobody could be asked, or the answer isn't clear.
    NoAnswer,
}

#[async_trait]
pub(super) trait Registry: Send + Sync {
    async fn owner(&self, token: &str) -> Owner;
}

/// The service of Claude Code.
pub(super) struct Claude;

#[async_trait]
impl Registry for Claude {
    async fn owner(&self, token: &str) -> Owner {
        match Web::new() {
            Ok(web) => ask(&web, token).await,
            Err(_) => Owner::NoAnswer,
        }
    }
}

async fn ask(web: &Web, token: &str) -> Owner {
    let Ok(place) = Url::parse(&format!("{}://{PLACE}", web.scheme())) else {
        return Owner::NoAnswer;
    };
    let Some(login) = Login::new(&place, &format!("Bearer {token}")) else {
        return Owner::Nobody;
    };
    let mut request = Request::new(Method::GET, place);
    let (name, value) = VERSION;
    request
        .headers_mut()
        .insert(name, HeaderValue::from_static(value));
    match web.send_as(&login, request).await {
        Ok(reply) if reply.is_success() => read(&reply.body).map_or(Owner::NoAnswer, Owner::Is),
        Ok(reply) if matches!(reply.status, 401 | 403) => Owner::Nobody,
        _ => Owner::NoAnswer,
    }
}

fn read(body: &[u8]) -> Option<Account> {
    let body: Value = serde_json::from_slice(body).ok()?;
    Account::new(&body["account"]["uuid"], &body["organization"]["uuid"])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::http::fake::{Fake, Reply, Seen, Service};

    const PATH: &str = "/api/oauth/profile";

    /// Only answers what a test prepared.
    struct Silent;

    impl Service for Silent {
        fn answer(&mut self, _: &Seen) -> Option<Reply> {
            None
        }

        fn missing(_: &str) -> Reply {
            Reply::text(404, "")
        }
    }

    async fn answer(reply: Option<Reply>) -> Owner {
        let fake = Fake::<Silent>::start();
        if let Some(reply) = reply {
            fake.on("GET", "api.anthropic.com", PATH, reply);
        } else {
            fake.disappear();
        }
        ask(&Web::to_fake(&fake), "made-up").await
    }

    #[tokio::test]
    async fn the_service_says_whose_login_it_is() {
        let body = json!({"account": {"uuid": "sam", "email": "sam@example.com"},
            "organization": {"uuid": "shop"}});
        let sam = Account::new(&"sam".into(), &"shop".into()).expect("an account");
        assert!(answer(Some(Reply::json(200, &body))).await == Owner::Is(sam));
    }

    #[tokio::test]
    async fn only_a_clear_answer_counts() {
        for status in [401, 403] {
            assert!(answer(Some(Reply::text(status, "no"))).await == Owner::Nobody);
        }
        for reply in [
            Some(Reply::text(200, "not JSON")),
            Some(Reply::json(200, &json!({"account": {}}))),
            Some(Reply::text(302, "")),
            Some(Reply::text(404, "")),
            Some(Reply::text(429, "")),
            Some(Reply::text(500, "")),
            None,
        ] {
            assert!(answer(reply).await == Owner::NoAnswer);
        }
    }

    #[tokio::test]
    async fn what_can_not_be_sent_is_nobodys() {
        let fake = Fake::<Silent>::start();
        assert!(ask(&Web::to_fake(&fake), "a\nb").await == Owner::Nobody);
        assert!(fake.seen().is_empty());
    }
}
