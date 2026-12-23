//! What is certain without an AI, which costs usage.

use std::slice;

use super::is_blank;
use crate::domain::{
    Block, Readiness, Story, StoryDetails, has_definition_of_done, plain, plain_line, read_criteria,
};

const NO_TITLE: &str = "It has no title. Say in a few words what will be different.";
const NO_DESCRIPTION: &str = "It has no description. Write what should change, and why.";
const ONLY_HEADINGS: &str = "Its description has only headings. Write below them what should \
    change, and why.";
const NO_CRITERIA: &str = "No list of acceptance criteria was found. Add one under the heading \
    “Acceptance criteria”.";

const ONLY_DONE: &str = "It only has a general definition of done. Add what this story needs \
    under the heading “Acceptance criteria”.";

/// Enough to find the place, and short enough to read.
const MOST_NAMES: usize = 3;

/// `Unknown` if the comments could not be read, since an answer may be among
/// them; `comments_problem` says why. `None` means that an AI has to judge.
pub fn rules(story: &Story, details: &StoryDetails) -> Option<Readiness> {
    let unclear = |why: &str| Some(Readiness::Unclear(why.into()));
    if is_blank(&story.title) {
        return unclear(NO_TITLE);
    }
    if !has_text(&details.description) {
        let is_empty = is_blank(&plain(&details.description));
        return unclear(if is_empty {
            NO_DESCRIPTION
        } else {
            ONLY_HEADINGS
        });
    }
    if details.criteria.iter().all(|text| is_blank(text)) {
        return unclear(&without_criteria(&details.description));
    }
    let unread = read_criteria(&details.description).unread;
    if !unread.is_empty() {
        return unclear(&format!(
            "Not everything could be read as acceptance criteria: {}. Write each into the list of \
             criteria and fill in what is open, or, if it is none, put it below another heading.",
            quoted(&unread)
        ));
    }
    details
        .comments_problem
        .is_some()
        .then_some(Readiness::Unknown)
}

fn without_criteria(description: &[Block]) -> String {
    let found = read_criteria(description);
    let is_done = has_definition_of_done(description);
    let names = [found.unread, found.remarks].concat();
    if names.is_empty() {
        return if is_done { ONLY_DONE } else { NO_CRITERIA }.into();
    }
    let start = if is_done {
        "It has a general definition of done, and nothing else"
    } else {
        "Nothing"
    };
    format!(
        "{start} could be read as acceptance criteria. This stands there: {}. Write them as a \
         list right below the heading “Acceptance criteria”.",
        quoted(&names)
    )
}

/// The first names, and how many more there are.
fn quoted(names: &[String]) -> String {
    let first = names.iter().take(MOST_NAMES);
    let first: Vec<_> = first.map(|name| format!("“{name}”")).collect();
    let first = first.join(", ");
    match names.len().saturating_sub(MOST_NAMES) {
        0 => first,
        more => format!("{first} and {more} more"),
    }
}

/// Whether there is more than headings and the marks of empty entries.
fn has_text(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match block {
        Block::Heading(..) => false,
        Block::Item { spans, .. } => !is_blank(&plain_line(spans)),
        Block::Quote(blocks) | Block::Panel { blocks, .. } | Block::Expand { blocks, .. } => {
            has_text(blocks)
        }
        other => !is_blank(&plain(slice::from_ref(other))),
    })
}
