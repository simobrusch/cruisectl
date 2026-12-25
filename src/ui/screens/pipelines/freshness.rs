//! What to say about repos whose runs are not known or not up to date, so that
//! nobody takes a missing run for a good sign.

use jiff::{SignedDuration, Timestamp};

use crate::domain::{Repo, Snapshot};
use crate::ui::screens::words::{LOADING, age, count, not_connected};
use crate::ui::text::clean;

/// Quiet repos are read less often, but never this rarely.
const OLD: SignedDuration = SignedDuration::from_mins(10);
const NO_RUNS: &str = "No pipeline runs yet. Runs of GitHub Actions show up here.";
const UNREAD: &str = "The pipeline runs were not read yet.";
const NO_ANSWER: &str = "No data from GitHub yet.";

/// The line above the list, if a repo was not read or not for a while. It names
/// the one that is missing the longest.
pub fn note(s: &Snapshot, now: Timestamp) -> Option<String> {
    let is_old = |repo: &&Repo| {
        repo.synced_at
            .is_none_or(|at| now.duration_since(at) >= OLD)
    };
    let mut old: Vec<&Repo> = s.repos.iter().filter(is_old).collect();
    // Then the empty screen says it.
    if s.runs.is_empty() && was_never_read(s) {
        return None;
    }
    old.sort_by_key(|repo| repo.synced_at);
    let (first, others) = old.split_first()?;
    let name = clean(&first.id);
    let first = match first.synced_at {
        None => format!("! {name} was not read yet."),
        Some(at) => format!("! {name} was last read {} ago.", age(now, at)),
    };
    Some(match others.len() {
        0 => first,
        1 => format!("{first} 1 more repo is old."),
        more => format!(
            "{first} {} are old.",
            count(more, "more repo", "more repos")
        ),
    })
}

/// What a group without runs says: `nothing` is only sure if all were read.
pub fn or_unread(s: &Snapshot, nothing: &'static str) -> &'static str {
    if s.repos.iter().any(|repo| repo.synced_at.is_none()) {
        "Not all repos were read."
    } else {
        nothing
    }
}

/// What the screen says without any run.
pub fn empty_text(s: &Snapshot) -> String {
    let otherwise = match (was_never_read(s), s.has_trouble()) {
        (false, _) => NO_RUNS,
        // The pull requests are there, so more than "no data" is known.
        (true, _) if s.github_me.is_some() => UNREAD,
        (true, true) => NO_ANSWER,
        (true, false) => LOADING,
    };
    not_connected(s, "GitHub").unwrap_or_else(|| otherwise.into())
}

/// Whoever has no repos is known all the same, once GitHub has answered.
fn was_never_read(s: &Snapshot) -> bool {
    let is_unread = s.repos.iter().all(|repo| repo.synced_at.is_none());
    is_unread && !(s.repos.is_empty() && s.github_me.is_some())
}
