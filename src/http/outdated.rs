//! Notices addresses that a service removed or is going to remove.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use reqwest::Method;

use super::text::presentable;
use super::web::Reply;
use crate::secrets::Secret;

/// The outdated addresses that the log already has.
#[derive(Default)]
pub(crate) struct Outdated(Mutex<HashSet<String>>);

impl Outdated {
    /// What to log about this address, once for each. `shape` is its path
    /// without IDs. The caller logs it, so that the log names the right module.
    pub fn note(
        &self,
        service: &str,
        method: &Method,
        shape: &str,
        reply: &Reply,
        secrets: &[Secret],
    ) -> Option<String> {
        let header = |name| {
            let value = reply.headers.get(name)?;
            let text = String::from_utf8_lossy(value.as_bytes());
            Some(presentable(&text, secrets))
        };
        let since = header("Deprecation");
        if since.is_none() && reply.status != 410 {
            return None;
        }
        let address = format!("{method} {shape}");
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !known.insert(address.clone()) {
            return None;
        }
        if reply.status == 410 {
            return Some(format!("{service} removed {address}"));
        }
        let since = since.unwrap_or_default();
        let end = header("Sunset").unwrap_or_else(|| "unknown".into());
        Some(format!(
            "{service} will remove {address}: deprecated {since}, end {end}"
        ))
    }
}
