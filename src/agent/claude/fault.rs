//! What Claude Code says when it got no answer from the provider.

use jiff::Timestamp;

use crate::ai;
use crate::domain::work::StepEnd;

/// Claude Code's word for a login that is missing or not valid any more.
pub(super) const BAD_LOGIN: &str = "authentication_failed";

/// Why the last request failed.
pub(super) struct Fault {
    /// Claude Code's word for it.
    pub kind: String,
    pub text: String,
}

/// The provider doesn't answer any more until this moment, if it is known.
#[derive(Clone, Copy)]
pub(super) struct Limit {
    pub until: Option<Timestamp>,
}

/// The end of a step that lacks a login, or whose provider's limit is reached.
/// The text is only looked at if there is no clear word for the fault.
pub(super) fn explain(kind: Option<&str>, text: &str, limit: Option<Limit>) -> Option<StepEnd> {
    let kind = kind.filter(|kind| *kind != "unknown");
    let text = text.to_lowercase();
    if is_login(kind, &text) {
        let command = ai::Program::Claude.login_command();
        return Some(StepEnd::Login(command.into()));
    }
    let limit = reached(kind, &text, limit)?;
    Some(StepEnd::UsageLimit { until: limit.until })
}

/// Whether the program says this when it lacks a login or a limit is reached.
pub(super) fn is_known(text: &str) -> bool {
    explain(None, text, None).is_some()
}

fn is_login(kind: Option<&str>, text: &str) -> bool {
    const LOGIN: [&str; 5] = [
        "not logged in",
        "login expired",
        "run /login",
        "failed to authenticate",
        "invalid api key",
    ];
    match kind {
        Some(kind) => kind == BAD_LOGIN,
        None => LOGIN.iter().any(|words| text.contains(words)),
    }
}

/// The limit that ended the run. Servers that are busy are none.
fn reached(kind: Option<&str>, text: &str, limit: Option<Limit>) -> Option<Limit> {
    const HIT: [&str; 4] = [
        // Without the apostrophe, which can have two forms.
        "ve hit your",
        "spend limit reached",
        "exceeds your group",
        "usage credits required",
    ];
    let is_hit = match kind {
        Some("billing_error") => true,
        Some("rate_limit") | None => HIT.iter().any(|words| text.contains(words)),
        Some(_) => return None,
    };
    limit.or(is_hit.then_some(Limit { until: None }))
}
