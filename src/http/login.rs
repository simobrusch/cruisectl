//! Keeps a login with the service it's for.

use reqwest::header::{AUTHORIZATION, HeaderValue};
use reqwest::{Request, Url};

/// What a service wants to see in every request. It has no `Debug`, and it's
/// the only way to send a login: see [`super::web::Web::send_as`].
pub(crate) struct Login {
    home: Url,
    value: HeaderValue,
}

impl Login {
    /// `home` is any address of the service, and `value` the whole header, such
    /// as `Bearer` with a token. `None` if it can't be sent in a header.
    pub fn new(home: &Url, value: &str) -> Option<Self> {
        let mut value = HeaderValue::from_str(value).ok()?;
        value.set_sensitive(true);
        let home = home.clone();
        Some(Self { home, value })
    }

    /// Replaces the login of the request, or takes it away if there is none
    /// for this scheme, host and port.
    pub(super) fn put(login: Option<&Self>, request: &mut Request) {
        let origin = request.url().origin();
        let ours = login.filter(|login| login.home.origin() == origin);
        let headers = request.headers_mut();
        headers.remove(AUTHORIZATION);
        if let Some(login) = ours {
            headers.insert(AUTHORIZATION, login.value.clone());
        }
    }
}
