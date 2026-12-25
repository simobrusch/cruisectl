//! Chooses among the annotations of a job.

use super::closing::{is_end, is_only_exit, names_exit};
use super::place::in_repository;
use super::steps::Step;
use super::weight::{is_retry, is_summary};
use super::{Annotation, Level, without_blank_edges};
use crate::domain::{FilePlace, Finding, LineKind, LogLine, Source};
use crate::github::log_text::tidy;

/// GitHub keeps no more of one job.
const MAX_NOTES: usize = 50;
const MAX_LINES: usize = 10;
const CUT_NOTE: &str = "More lines are left out.";

/// An annotation that says more than an exit code.
pub(super) struct Note<'a> {
    from: &'a Annotation,
    /// The first line of the message, by which a log has it.
    key: String,
    /// Only names what failed, not why.
    pub is_summary: bool,
}

pub(super) fn failures(notes: &[Annotation]) -> impl DoubleEndedIterator<Item = &Annotation> {
    notes.iter().filter(|note| note.level == Level::Failure)
}

/// The oldest first: GitHub delivers them the other way round.
pub(super) fn useful(notes: &[Annotation]) -> Vec<Note<'_>> {
    let failures = failures(notes).rev();
    failures.take(MAX_NOTES).filter_map(note).collect()
}

fn note(from: &Annotation) -> Option<Note<'_>> {
    let first = |text: &str| text.lines().map(tidy).find(|line| !line.trim().is_empty());
    let (title, message) = (first(&from.title), first(&from.message));
    let is_empty = |line: &String| is_end(line) || is_only_exit(line);
    if message.as_ref().is_some_and(is_empty) || title.as_ref().is_some_and(is_empty) {
        return None;
    }
    let key = message.or(title)?.trim().to_string();
    Some(Note {
        is_summary: is_summary(&key),
        from,
        key,
    })
}

/// The annotations that GitHub marked in the step, each with the index of its
/// line, in the order of the log.
pub(super) fn standing<'n, 'a>(
    notes: &'n [Note<'a>],
    log: &[LogLine],
    step: &Step,
) -> Vec<(usize, &'n Note<'a>)> {
    let place = |note: &Note| step.lines.clone().find(|at| is_marked_as(&log[*at], note));
    let found = notes.iter().filter_map(|note| Some((place(note)?, note)));
    let mut found: Vec<_> = found.collect();
    found.sort_by_key(|(at, _)| *at);
    found
}

fn is_marked_as(line: &LogLine, note: &Note) -> bool {
    line.kind == LineKind::Error && stands_in(&note.key, &line.text)
}

/// Whether the text has all of `part`, and not only inside of a word.
pub(super) fn stands_in(part: &str, text: &str) -> bool {
    let is_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let is_open = |start: usize| {
        let (before, after) = (&text[..start], &text[start + part.len()..]);
        let starts_inside = is_word(before.chars().next_back()) && is_word(part.chars().next());
        let ends_inside = is_word(after.chars().next()) && is_word(part.chars().next_back());
        !starts_inside && !ends_inside
    };
    !part.is_empty() && text.match_indices(part).any(|(start, _)| is_open(start))
}

/// An annotation that GitHub marked nowhere in the log, such as its note that
/// the job took too long.
pub(super) fn outside<'n, 'a>(notes: &'n [Note<'a>], log: &[LogLine]) -> Option<&'n Note<'a>> {
    notes.iter().find(|note| !is_in(log, note))
}

/// The first annotation that says why, if GitHub marked it before these lines.
pub(super) fn before<'n, 'a>(notes: &'n [Note<'a>], log: &[LogLine]) -> Option<&'n Note<'a>> {
    let mut earlier = notes.iter().take_while(|note| !is_in(log, note));
    earlier.find(|note| !note.is_summary)
}

fn is_in(log: &[LogLine], note: &Note) -> bool {
    log.iter().any(|line| is_marked_as(line, note))
}

impl Note<'_> {
    /// Whether it gives a reason, and not one of a try that was repeated.
    pub fn is_clear(&self) -> bool {
        !self.is_summary && !names_exit(&self.key) && !is_retry(&self.key)
    }

    pub fn finding(&self, is_sure: bool) -> Finding {
        let lines = self.from.title.lines().chain(self.from.message.lines());
        let lines = lines.filter(|line| !line.trim().is_empty());
        let text = without_blank_edges(lines.take(MAX_LINES + 1).map(tidy).collect());
        let cut = (text.len() > MAX_LINES).then(|| CUT_NOTE.to_string());
        // GitHub names the folder `.github` if it isn't about a file.
        let path = in_repository(&tidy(&self.from.path)).filter(|path| path != ".github");
        Finding {
            text: text.into_iter().take(MAX_LINES).chain(cut).collect(),
            place: path.map(|path| FilePlace {
                path,
                line: self.from.line.filter(|line| *line > 0),
            }),
            from: Source::Annotation,
            is_sure,
        }
    }
}
