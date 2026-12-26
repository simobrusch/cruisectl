//! Our own part of a description, which stands between two hidden marks.
//!
//! People can write around it, move it and take it away. Only what is between the marks is
//! ever replaced, and only if there is no doubt where that is.

use pulldown_cmark::{Event, Parser, Tag};
use sha2::{Digest, Sha256};

use crate::domain::PartHash;

const START: &str =
    "<!-- cruisectl:start If you change this part, cruisectl stops updating it. -->";
const END: &str = "<!-- cruisectl:end -->";
/// What each mark is known by, also if somebody has changed the rest of its line.
const START_NAME: &str = "cruisectl:start";
const END_NAME: &str = "cruisectl:end";
/// GitHub takes no longer description, in characters.
const MOST: usize = 65_536;

/// Why nobody can tell which part of a description is ours, or nothing can be written there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PartMissing {
    /// There is no mark at all.
    #[error(
        "Somebody took cruisectl's part out of the description, so cruisectl leaves it as it is. \
         You don't have to do anything."
    )]
    Gone,
    #[error(
        "The description has more than one mark of cruisectl's part, so cruisectl leaves it as \
         it is. Keep only one part to get updates again."
    )]
    Doubled,
    /// One of the marks is gone or was changed, or they are in the wrong order.
    #[error(
        "The marks around cruisectl's part of the description were changed, so cruisectl leaves \
         it as it is. To get updates again, put the old text back: \"edited\" above it on GitHub \
         shows it."
    )]
    Damaged,
    #[error(
        "With cruisectl's part, the description is too long for GitHub. Shorten the text around \
         that part."
    )]
    TooLong,
}

/// The text with our part after it, for a description that has none yet. The text stays as it
/// is, to the byte.
///
/// If it leaves something open that would hide our part, such as a comment, our part comes
/// first.
pub fn add_part(text: &str, part: &str) -> Result<String, PartMissing> {
    match place(text) {
        Err(PartMissing::Gone) => {}
        Err(why) => return Err(why),
        Ok(_) => return Err(PartMissing::Doubled),
    }
    let part = format!("{START}\n\n{}\n\n{END}\n", without_marks(part).trim());
    let gap = match text.strip_suffix('\n') {
        _ if text.is_empty() => "",
        None => "\n\n",
        Some(before) if before.trim_end_matches([' ', '\r']).ends_with('\n') => "",
        Some(_) => "\n",
    };
    within_limit(if ends_open(text) {
        format!("{part}\n{text}")
    } else {
        format!("{text}{gap}{part}")
    })
}

/// What stands between the marks, without the blank space around it.
pub fn own_part(text: &str) -> Result<&str, PartMissing> {
    let (start, end) = place(text)?;
    Ok(text[start..end].trim())
}

/// The description with another part of ours. Everything outside of the marks stays as it
/// is, to the byte. If `part` has a mark in it, that is broken up, so it can't end early.
pub fn replace_part(text: &str, part: &str) -> Result<String, PartMissing> {
    let (start, end) = place(text)?;
    let part = without_marks(part);
    let (before, after) = (&text[..start], &text[end..]);
    within_limit(format!("{before}\n\n{}\n\n{after}", part.trim()))
}

fn within_limit(text: String) -> Result<String, PartMissing> {
    if text.chars().count() > MOST {
        return Err(PartMissing::TooLong);
    }
    Ok(text)
}

/// The same for all forms in which GitHub can give a part back to us: a browser changes the
/// ends of its lines.
pub fn part_hash(part: &str) -> PartHash {
    let part = without_marks(part).replace("\r\n", "\n");
    let hash = Sha256::digest(part.trim());
    PartHash(Some(
        hash.iter().map(|byte| format!("{byte:02x}")).collect(),
    ))
}

/// Where the text between the marks starts and ends. Each mark has to be there once, alone on
/// its line and as we wrote it.
fn place(text: &str) -> Result<(usize, usize), PartMissing> {
    let of = |name| text.match_indices(name).map(|(at, _)| at);
    let (starts, ends) = (of(START_NAME).count(), of(END_NAME).count());
    if starts + ends == 0 {
        return Err(PartMissing::Gone);
    }
    if starts > 1 || ends > 1 {
        return Err(PartMissing::Doubled);
    }
    let (_, start) = line_of(text, START).ok_or(PartMissing::Damaged)?;
    let (end, _) = line_of(text, END).ok_or(PartMissing::Damaged)?;
    if start > end {
        return Err(PartMissing::Damaged);
    }
    Ok((start, end))
}

/// Where the mark starts and ends if nothing else is on its line.
fn line_of(text: &str, mark: &str) -> Option<(usize, usize)> {
    let start = text.find(mark)?;
    let end = start + mark.len();
    let before = text[..start].rsplit('\n').next().unwrap_or_default();
    let after = text[end..].split('\n').next().unwrap_or_default();
    let is_alone = before.trim().is_empty() && after.trim().is_empty();
    is_alone.then_some((start, end))
}

/// The same text, in which nobody finds one of our marks.
pub(super) fn without_marks(text: &str) -> String {
    text.replace(START_NAME, "cruisectl: start")
        .replace(END_NAME, "cruisectl: end")
}

/// Whether something that comes after the text would become a part of what it has begun: a
/// comment, code, or what GitHub folds up.
fn ends_open(text: &str) -> bool {
    let whole = format!("{}\n\n{END}", text.trim_end());
    let end = whole.len() - END.len();
    let mut html = String::new();
    for (event, range) in Parser::new(&whole).into_offset_iter() {
        match event {
            // Within something else, there is no block that begins exactly here.
            Event::Start(Tag::HtmlBlock) if range.start == end => return is_folded(&html),
            Event::Html(part) | Event::InlineHtml(part) => html += &part,
            _ => {}
        }
    }
    true
}

/// Whether this HTML leaves something open that people have to unfold.
fn is_folded(html: &str) -> bool {
    let html = html.to_ascii_lowercase();
    let mut open = 0_usize;
    let mut rest = html.as_str();
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        open += usize::from(rest.starts_with("<details"));
        open = open.saturating_sub(usize::from(rest.starts_with("</details")));
        rest = &rest[1..];
    }
    open > 0
}

#[cfg(test)]
#[path = "part_tests.rs"]
mod tests;
