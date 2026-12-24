//! Lists that come page by page.

use std::fmt;
use std::marker::PhantomData;

use reqwest::Url;
use reqwest::header::{HeaderMap, LINK};
use serde::de::{Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::error::{Failed, SSO};

/// The items of one page. Some lists stand alone, and others are the only one in
/// an object that also counts them. Anything else is an error, so that it can't
/// look like an empty list.
pub(super) struct Page<T>(pub Vec<T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Page<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        from.deserialize_any(Items(PhantomData)).map(Self)
    }
}

struct Items<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for Items<T> {
    type Value = Vec<T>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a list, or an object with one")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Vec<T>, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = list.next_element()? {
            items.push(item);
        }
        Ok(items)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut object: A) -> Result<Vec<T>, A::Error> {
        let mut items = None;
        while let Some(name) = object.next_key::<String>()? {
            if matches!(name.as_str(), "total_count" | "incomplete_results") {
                object.next_value::<IgnoredAny>()?;
            } else if items.replace(object.next_value()?).is_some() {
                return Err(A::Error::custom("more than one list"));
            }
        }
        items.ok_or_else(|| A::Error::custom("no list"))
    }
}

/// Whether GitHub left something out because an organization wants another login.
pub(super) fn lacks_some(headers: &HeaderMap) -> bool {
    headers.contains_key(SSO)
}

/// Whether there is another page.
pub(super) fn goes_on(headers: &HeaderMap) -> bool {
    next_link(headers).is_some()
}

/// Whether GitHub says that it gave up on a search too early.
pub(super) fn is_incomplete(body: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Head {
        #[serde(default)]
        incomplete_results: Value,
    }
    let word = b"incomplete_results";
    // Most answers have no such word, so they aren't read twice.
    body.trim_ascii_start().starts_with(b"{")
        && body.windows(word.len()).any(|part| part == word)
        && serde_json::from_slice::<Head>(body)
            .is_ok_and(|head| !matches!(head.incomplete_results, Value::Null | Value::Bool(false)))
}

/// The address of the next page, as GitHub gives it. It has to be on the host of
/// `base`, since it gets the login.
pub(super) fn next(headers: &HeaderMap, base: &Url) -> Result<Option<Url>, Failed> {
    let foreign = || {
        Failed::Unreadable("GitHub named a next page that isn't its own, so it wasn't read.".into())
    };
    let Some(next) = next_link(headers) else {
        return Ok(None);
    };
    let url = Url::parse(&next).map_err(|_| foreign())?;
    let is_ours = url.origin() == base.origin();
    let is_plain = url.username().is_empty() && url.password().is_none();
    if is_ours && is_plain {
        Ok(Some(url))
    } else {
        Err(foreign())
    }
}

fn next_link(headers: &HeaderMap) -> Option<String> {
    let mut links = headers.get_all(LINK).iter();
    links.find_map(|value| next_in(&String::from_utf8_lossy(value.as_bytes())))
}

/// Looks for `<address>; rel="next"`. An address may have commas in it.
fn next_in(links: &str) -> Option<String> {
    let mut rest = links;
    while let Some((_, after)) = rest.split_once('<') {
        let (address, after) = after.split_once('>')?;
        let end = after.find('<').unwrap_or(after.len());
        let is_next = after[..end].split([';', ',']).any(|part| {
            let part = part.trim().to_lowercase();
            part == "rel=\"next\"" || part == "rel=next"
        });
        if is_next {
            return Some(address.into());
        }
        rest = &after[end..];
    }
    None
}
