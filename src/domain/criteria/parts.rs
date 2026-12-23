//! Which lines of a section belong to the criteria.
//!
//! Every line has a rank. A title that says something else closes the part below
//! it, and the next line of the same or a higher rank decides again. So smaller
//! titles inside a closed part change nothing.

use std::ops::Range;

use super::content::{is_list, text};
use super::page::Line;
use super::steps::is_scenario;
use super::titles::{Kind, is_bold, is_similar, text_of};
use crate::domain::Block;

/// Below the headings, which have the ranks 1 to 6.
const TITLE: u8 = 7;
const TEXT: u8 = 8;
const ENTRY: u8 = 9;

/// What a line below a title for criteria is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Own,
    /// A smaller section with the definition of done. It belongs to the
    /// criteria, but they need more than that.
    General,
    /// Below a title that says something else.
    Aside,
    /// Below a bold title that we don't know.
    Unknown,
}

/// Where a line stands.
#[derive(Clone, Copy)]
pub(super) struct Place {
    pub part: Part,
    /// The line with the title that closed the part.
    pub title: Option<usize>,
}

/// What holds from one title to the next.
#[derive(Clone, Copy)]
struct State {
    place: Place,
    /// The rank of the title that closed the part.
    closed_by: u8,
    /// Whether bold lines are the names of groups.
    are_groups: bool,
}

/// The place of each line of a section, which `start` is the title of. What a
/// title in a frame closes or opens ends with the frame, unless the frame holds
/// only this title. `frames` are in reading order, outer ones first.
pub(super) fn places(start: &Line, lines: &[Line], frames: &[Range<usize>]) -> Vec<Place> {
    let mut state = State {
        place: Place {
            part: Part::Own,
            title: None,
        },
        closed_by: u8::MAX,
        are_groups: is_heading(start) || starts_groups(lines),
    };
    let mut frames = frames.iter().filter(|frame| frame.len() > 1).peekable();
    let mut around: Vec<(usize, State)> = Vec::new();
    let mut places = Vec::with_capacity(lines.len());
    for at in 0..lines.len() {
        while let Some((_, before)) = around.pop_if(|(end, _)| *end <= at) {
            state = before;
        }
        while let Some(frame) = frames.next_if(|frame| frame.start == at) {
            around.push((frame.end, state));
        }
        state = state.after(start, lines, at);
        places.push(state.place);
    }
    places
}

impl State {
    fn after(self, start: &Line, lines: &[Line], at: usize) -> Self {
        let (line, below) = (&lines[at], &lines[at + 1..]);
        let rank = rank(line);
        if rank > self.closed_by {
            return if self.is_left_by(lines, at) {
                let (part, title) = (Part::Unknown, Some(at));
                let place = Place { part, title };
                Self { place, ..self }
            } else {
                self
            };
        }
        let part = part_of(line, start, below, self.are_groups);
        let is_own = part == Part::Own;
        Self {
            place: Place {
                part,
                title: (!is_own).then_some(at),
            },
            closed_by: if is_own { u8::MAX } else { rank },
            are_groups: self.are_groups || is_heading(line),
        }
    }

    /// Whether the line looks like the title of the closed part, a plain one with
    /// a colon, and leads to a list. Nobody can say if that belongs to the part.
    fn is_left_by(self, lines: &[Line], at: usize) -> bool {
        let is_plain = |line: &Line| match &*line.block {
            Block::Paragraph(spans) => !is_bold(spans),
            _ => false,
        };
        let is_later = |title: usize| title + 1 < at && is_plain(&lines[title]);
        let has_list = lines.get(at + 1).is_some_and(is_list);
        self.place.title.is_some_and(is_later) && has_list && is_lead(&lines[at])
    }
}

fn is_heading(line: &Line) -> bool {
    line.joined.is_none() && matches!(*line.block, Block::Heading(..))
}

/// Whether this is a name of a group with nothing below it, so that the name may
/// be all that somebody wrote.
pub(super) fn has_nothing_below(line: &Line, next: Option<&Line>) -> bool {
    let is_end = |next: &Line| next.joined.is_none() && rank(next) <= rank(line);
    if line.joined.is_some() || !next.is_none_or(is_end) {
        return false;
    }
    match line.title {
        Some(Kind::Acceptance) => is_similar(&text(line)),
        Some(kind) => kind == Kind::Unknown,
        None => is_heading(line),
    }
}

fn rank(line: &Line) -> u8 {
    let joined = line.joined.as_ref();
    if joined.is_some_and(|joined| joined.scenarios.is_empty() && !joined.is_title) {
        // It belongs to the scenario before it.
        return u8::MAX;
    }
    let names_scenario = joined.is_some_and(|joined| joined.is_title) && line.title.is_some();
    match &*line.block {
        Block::Heading(level, _) => *level,
        // A further paragraph of an entry stands below it.
        Block::Item { depth, marker, .. } => ENTRY
            .saturating_add(*depth)
            .saturating_add(u8::from(marker.is_empty())),
        _ if line.is_title() || names_scenario => TITLE,
        _ => TEXT,
    }
}

fn part_of(line: &Line, start: &Line, below: &[Line], are_groups: bool) -> Part {
    let is_heading = is_heading(line);
    if line.joined.is_some() {
        return Part::Own;
    }
    if matches!(*line.block, Block::Item { .. }) && !has_entries(line, below) {
        return Part::Own;
    }
    match line.title {
        None | Some(Kind::Remark) => Part::Own,
        Some(Kind::Unknown | Kind::Usual) if are_groups => Part::Own,
        Some(Kind::Unknown) if names_scenario(line) => Part::Own,
        Some(Kind::Unknown) => Part::Unknown,
        Some(kind) if is_wanted(kind, start) => Part::Own,
        Some(Kind::Observed | Kind::Unwanted | Kind::Aside | Kind::Topic) => Part::Aside,
        Some(Kind::DefinitionOfDone) if is_heading => Part::General,
        Some(_) if is_heading => Part::Own,
        Some(_) => Part::Aside,
    }
}

/// Acceptance criteria can say for each case what is expected.
fn is_wanted(kind: Kind, start: &Line) -> bool {
    let has_cases = matches!(start.title, Some(Kind::Acceptance | Kind::DoneWhen));
    Some(kind) == start.title || (kind == Kind::Expected && has_cases)
}

fn names_scenario(line: &Line) -> bool {
    matches!(&*line.block, Block::Paragraph(spans) if is_scenario(&text_of(spans)))
}

fn has_entries(line: &Line, below: &[Line]) -> bool {
    let next = below.first();
    next.is_some_and(|next| matches!(*next.block, Block::Item { .. }) && rank(next) > rank(line))
}

/// Whether the bold lines of a section without a heading are the names of its
/// groups, because one stands right below the title. If that one is known, they
/// are the titles of the whole description.
fn starts_groups(below: &[Line]) -> bool {
    let is_skipped = |line: &Line| matches!(*line.block, Block::Rule) || is_lead(line);
    let first = below.iter().find(|line| !is_skipped(line));
    first.is_some_and(|line| line.joined.is_none() && line.title == Some(Kind::Unknown))
}

/// Whether the text ends with a colon and isn't a title that we know.
fn is_lead(line: &Line) -> bool {
    if line.joined.is_some() {
        return false;
    }
    match &*line.block {
        Block::Paragraph(spans) => line.title.is_none() && text_of(spans).trim_end().ends_with(':'),
        _ => false,
    }
}
