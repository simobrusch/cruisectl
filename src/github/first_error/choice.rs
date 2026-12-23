//! Chooses the line of a failed step that explains the failure, and tells
//! whether something contradicts it.

use super::closing::{is_only_exit, is_timeout, names_exit};
use super::notes::stands_in;
use super::steps::Step;
use super::weight::{Weight, form, is_retry, message, weight};
use super::{is_marked, is_output};
use crate::domain::{LineKind, LogLine};

/// How close to the end a hint must be to count as the reason.
const LAST_WORDS: usize = 5;

/// A line that may be the reason.
#[derive(Clone, Copy)]
struct Candidate {
    at: usize,
    weight: Weight,
}

/// The index of the line, and whether nothing in the step contradicts it.
pub(super) fn choose(log: &[LogLine], step: &Step) -> Option<(usize, bool)> {
    if step.is_cancelled {
        // A tool that is stopped complains too. Only what GitHub marked counts.
        let marked = step.lines.clone().find(|at| is_marked(&log[*at]))?;
        return Some((marked, false));
    }
    let end = step.lines.end.checked_sub(1)?;
    if log[end].kind == LineKind::Error && is_timeout(&log[end].text) {
        return Some((end, true));
    }
    let all: Vec<usize> = step.lines.clone().collect();
    let whole = || Some((pick(log, &all)?, true));
    let has_mark = all.iter().any(|at| is_marked(&log[*at]));
    let part = failed_part(log, &all).filter(|_| !has_mark);
    let (chosen, is_known) = part.map_or_else(whole, |part| {
        let in_part = pick(log, &part.lines).map(|chosen| (chosen, part.is_only));
        in_part.or_else(|| Some((pick(log, &all)?, false)))
    })?;
    let is_vague = names_exit(&log[chosen.at].text) || is_retry(&log[chosen.at].text);
    let is_sure = is_known && !is_vague && is_clear(log, step, chosen);
    Some((chosen.at, is_sure))
}

/// The output of one part of a Docker build.
struct Part {
    lines: Vec<usize>,
    is_only: bool,
}

/// Docker runs the parts of a build side by side, puts `#9 ` before the lines
/// of the ninth and ends it with `#9 ERROR: ...` if it failed.
fn failed_part(log: &[LogLine], lines: &[usize]) -> Option<Part> {
    let number = |at: &usize| log[*at].text.strip_prefix('#')?.split_once(' ');
    let mut failed = lines
        .iter()
        .filter_map(number)
        .filter(|(_, text)| text.starts_with("ERROR: "))
        .map(|(number, _)| number)
        .filter(|number| number.parse::<u32>().is_ok());
    let first = failed.next()?;
    let is_part = |at: &&usize| number(at).is_some_and(|(number, _)| number == first);
    Some(Part {
        is_only: failed.all(|other| other == first),
        lines: lines.iter().filter(is_part).copied().collect(),
    })
}

fn candidates(log: &[LogLine], lines: &[usize]) -> impl Iterator<Item = Candidate> {
    lines
        .iter()
        .filter_map(|at| weight(&log[*at]).map(|weight| Candidate { at: *at, weight }))
}

fn pick(log: &[LogLine], lines: &[usize]) -> Option<Candidate> {
    let first = |weight| candidates(log, lines).find(|found| found.weight == weight);
    // A script ends when a command fails. So what it says last is the reason,
    // and an earlier error did no harm.
    let later = || {
        let both = [first(Weight::Likely), first(Weight::Possible)];
        both.into_iter().flatten().max_by_key(|found| found.at)
    };
    first(Weight::Exact)
        .or_else(|| last_hint(log, lines))
        .or_else(later)
        .or_else(|| first(Weight::Summary))
}

/// The last complaint, if it is a hint.
fn last_hint(log: &[LogLine], lines: &[usize]) -> Option<Candidate> {
    let is_empty = |at: &usize| log[*at].text.trim().is_empty();
    let last = lines.iter().rev().filter(|at| !is_empty(at));
    let last: Vec<usize> = last.take(LAST_WORDS).copied().collect();
    let last = candidates(log, &last).find(|found| found.weight != Weight::Summary);
    last.filter(|found| found.weight == Weight::Hint)
}

/// Whether nothing speaks against the chosen line.
fn is_clear(log: &[LogLine], step: &Step, chosen: Candidate) -> bool {
    let at = chosen.at;
    match chosen.weight {
        Weight::Exact if is_marked(&log[at]) => is_clear_mark(log, step, at),
        Weight::Exact => {
            let lines: Vec<usize> = step.lines.clone().collect();
            let last = last_hint(log, &lines).map(|found| found.at);
            let is_survived = last.is_some_and(|last| !is_repeated(&log[at], &log[last]));
            !is_survived && !later(log, step, at).any(|found| speaks_against(log, at, found))
        }
        Weight::Likely => {
            let before: Vec<usize> = (step.lines.start..at).collect();
            let has_place = candidates(log, &before).any(|found| found.weight == Weight::Possible);
            let mut after = log[at + 1..step.lines.end].iter();
            !has_place && after.all(|line| belongs_to(&log[at], line))
        }
        Weight::Possible | Weight::Summary | Weight::Hint => false,
    }
}

/// Whether nothing speaks against a line that GitHub marked.
///
/// A script can print a mark and go on, so nothing else may complain later. An
/// action fails by its marks. In both, a mark of another kind that follows after
/// other output shows that the first one did no harm.
pub(super) fn is_clear_mark(log: &[LogLine], step: &Step, at: usize) -> bool {
    let is_silent = || {
        let complaints = [Weight::Exact, Weight::Likely, Weight::Hint];
        let is_complaint = |found: &Candidate| complaints.contains(&found.weight);
        let mut found = later(log, step, at).filter(is_complaint);
        found.all(|found| is_marked(&log[found.at]))
    };
    let is_same = |line: &LogLine| is_marked(line) && has_same_form(&log[at], line);
    let mut rest = log[at + 1..step.lines.end]
        .iter()
        .skip_while(|line| line.kind == LineKind::Error || line.text.trim().is_empty())
        .filter(|line| is_marked(line));
    (step.is_action() || is_silent())
        && rest.all(|line| is_same(line) || is_repeated(&log[at], line))
}

/// What may be a reason below the line, except for its repetitions.
fn later(log: &[LogLine], step: &Step, at: usize) -> impl Iterator<Item = Candidate> {
    let lines: Vec<usize> = (at + 1..step.lines.end).collect();
    let found: Vec<Candidate> = candidates(log, &lines).collect();
    let is_other = move |found: &Candidate| !is_repeated(&log[at], &log[found.at]);
    found.into_iter().filter(is_other)
}

/// Whether a later line says that the program survived a clear error. More
/// errors of the same form come from the same tool.
fn speaks_against(log: &[LogLine], at: usize, later: Candidate) -> bool {
    match later.weight {
        Weight::Likely => true,
        Weight::Exact => !has_same_form(&log[at], &log[later.at]),
        _ => false,
    }
}

fn has_same_form(a: &LogLine, b: &LogLine) -> bool {
    let form = form(&a.text);
    form.is_some() && form == self::form(&b.text)
}

/// Whether a line below an error is a part of it. A program that prints a line
/// of its own went on.
fn belongs_to(error: &LogLine, line: &LogLine) -> bool {
    let text = &line.text;
    text.trim().is_empty()
        || !is_output(line)
        || text.starts_with(char::is_whitespace)
        || text.starts_with("at ")
        || is_only_exit(text)
        || is_repeated(error, line)
}

/// Whether one of the lines only repeats the other, perhaps with more words.
fn is_repeated(a: &LogLine, b: &LogLine) -> bool {
    let (a, b) = (message(&a.text), message(&b.text));
    stands_in(a, b) || stands_in(b, a)
}

/// Whether something clear that GitHub didn't mark stands above the line.
pub(super) fn is_first(log: &[LogLine], step: &Step, at: usize) -> bool {
    let above: Vec<usize> = (step.lines.start..at).collect();
    let mut clear = candidates(log, &above).filter(|found| found.weight == Weight::Exact);
    !clear.any(|found| !is_marked(&log[found.at]) && !is_repeated(&log[found.at], &log[at]))
}
