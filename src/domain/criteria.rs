//! Finds the acceptance criteria in a description.

mod content;
mod page;
mod parts;
mod rows;
mod runs;
mod scenarios;
mod steps;
mod titles;

use super::Block;
use page::Page;
use titles::Kind;
pub use titles::pieces;

/// In bytes, of all criteria together. Names and steps that go before several
/// criteria are only repeated below this.
const MOST_TEXT: usize = 256 * 1024;

/// What was found in the sections with criteria.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CriteriaReading {
    pub criteria: Vec<String>,
    /// The names of parts that can hide a criterion: a list, a table, a scenario,
    /// something open, or what nobody can read. They stop a story.
    pub unread: Vec<String>,
    /// The names of everything else that is no criterion. Somebody has to look
    /// at them, but they stop nothing.
    pub remarks: Vec<String>,
}

/// The entries of every list, the rows of every table, the scenarios in code and
/// the paragraphs before a list in the section that a title for criteria starts,
/// nested entries included. Without any of these it is the blocks of code.
///
/// If there is a title for acceptance criteria, only such titles count. A
/// definition of done never does, because it is the same in every story.
///
/// A title is a heading, an expand, a bold line, or the start of a line with a
/// colon. Only a heading ends the section: after a heading the next one of the
/// same or a higher level, after any other title each one. A panel, quote or
/// expand around the title that holds criteria is the limit of the section.
/// Inside it, the parts below titles that say something else are left out.
///
/// A scenario of Given, When and Then is one criterion with all its steps.
///
/// If there are several sections, each criterion starts with the name of its
/// own. Without any title for criteria, the scenarios below headings count.
pub fn read_criteria(blocks: &[Block]) -> CriteriaReading {
    let page = Page::of(blocks);
    let has = |kind| page.starts(kind).next().is_some();
    if has(Kind::Acceptance) {
        return page.read(Kind::Acceptance);
    }
    let mut found = if has(Kind::DoneWhen) || has(Kind::Expected) {
        let done = page.read(Kind::DoneWhen);
        if done.criteria.is_empty() {
            page.read(Kind::Expected)
        } else {
            done
        }
    } else {
        page.without_section()
    };
    found.remarks.extend(page.plain_title());
    found
}

pub fn criteria(blocks: &[Block]) -> Vec<String> {
    read_criteria(blocks).criteria
}

/// Whether the text says when a story in general is done.
pub fn has_definition_of_done(blocks: &[Block]) -> bool {
    !Page::of(blocks)
        .read(Kind::DefinitionOfDone)
        .criteria
        .is_empty()
}
