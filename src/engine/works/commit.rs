//! The words of a commit.

use crate::clean::clean;
use crate::domain::closes_nothing;
use crate::store::SavedWork;

/// GitHub starts no checks for a commit that has one of these in its message.
const SKIPS: [&str; 5] = [
    "[skip ci]",
    "[ci skip]",
    "[no ci]",
    "[skip actions]",
    "[actions skip]",
];

/// The key and the title that the story had for the agent. Anybody can write anything
/// there.
pub(super) fn message(saved: &SavedWork) -> String {
    let title = saved.beside.told.as_ref();
    let title = title.map(|told| clean(&told.title)).unwrap_or_default();
    let words: Vec<&str> = title.split_whitespace().collect();
    let title = closes_nothing(&words.join(" "));
    let small = title.to_ascii_lowercase();
    let title = if SKIPS.iter().any(|skip| small.contains(skip)) {
        title.replace('[', "(").replace(']', ")")
    } else {
        title
    };
    let key = &saved.work.story;
    format!("{key} {title}").trim_end().into()
}
