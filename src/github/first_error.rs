//! Finds the message that explains why a job failed.
//!
//! GitHub's own closing words, such as "Process completed with exit code 1",
//! explain nothing. If there is no clear message, the answer is `None`.
//!
//! Known: for some tools the message is true but says little, and the reason
//! stands near it in the log. These are govulncheck, Phoenix, Biome, setup-java
//! and the heading of Gradle's report.

use crate::domain::{Finding, LineKind, LogLine, Source};

mod choice;
mod closing;
mod notes;
mod place;
mod steps;
mod weight;

#[cfg(test)]
mod choice_tests;
#[cfg(test)]
mod harmless_tests;
#[cfg(test)]
mod sure_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tool_tests;

use closing::is_end;
use notes::Note;
use steps::{Failed, Step, failed_step};
use weight::{is_warning, weight};

const LINES_BEFORE: usize = 2;
const LINES_AFTER: usize = 7;

/// What GitHub or a tool noted about a job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annotation {
    /// `.github` if it isn't about a file.
    pub path: String,
    pub line: Option<u32>,
    pub level: Level,
    pub title: String,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Notice,
    Warning,
    Failure,
}

/// Looks at the annotations of a failed job first, then at its log.
///
/// With a log, an annotation counts if GitHub marked it in the step that failed.
/// The log of that step alone is better than the log of the whole job, where a
/// step that was allowed to fail looks the same.
///
/// The finding is sure only if one step failed and nothing contradicts it.
/// Otherwise it is a guess.
pub fn first_error(notes: &[Annotation], log: Option<&[LogLine]>) -> Option<Finding> {
    let is_single = notes::failures(notes).count() == 1;
    let notes = notes::useful(notes);
    let Some(log) = log else {
        let best = notes.iter().min_by_key(|note| note.is_summary)?;
        return Some(best.finding(is_single && best.is_clear()));
    };
    let from_step = failed_step(log).and_then(|failed| from_step(&notes, log, &failed));
    from_step.or_else(|| Some(notes::outside(&notes, log)?.finding(false)))
}

/// The same for the end of a log. The rest may say something else, so this is always
/// a guess. An annotation whose line isn't there is the best one if it is older than
/// the others.
pub fn guess_from_end(notes: &[Annotation], log: &[LogLine]) -> Option<Finding> {
    let useful = notes::useful(notes);
    let earlier = notes::before(&useful, log).map(|note| note.finding(false));
    let guess = |finding| Finding {
        is_sure: false,
        ..finding
    };
    earlier.or_else(|| first_error(notes, Some(log)).map(guess))
}

fn from_step(notes: &[Note], log: &[LogLine], failed: &Failed) -> Option<Finding> {
    let step = &failed.step;
    let standing = notes::standing(notes, log, step);
    let best = standing.iter().find(|(_, note)| !note.is_summary);
    let from_note = best.map(|(at, note)| {
        let is_clear = note.is_clear()
            && choice::is_first(log, step, *at)
            && choice::is_clear_mark(log, step, *at);
        note.finding(failed.is_certain && !step.is_cancelled && is_clear)
    });
    let from_log = || {
        let (at, is_clear) = choice::choose(log, step)?;
        Some(from_log(log, step, at, failed.is_certain && is_clear))
    };
    from_note
        .or_else(from_log)
        .or_else(|| Some(standing.first()?.1.finding(false)))
}

fn from_log(log: &[LogLine], step: &Step, at: usize, is_sure: bool) -> Finding {
    let start = first_shown(log, step, at);
    let end = step.lines.end.min(at + 1 + LINES_AFTER);
    let shown = log[start..end].iter().filter(|line| is_output(line));
    Finding {
        text: without_blank_edges(shown.map(|line| line.text.clone()).collect()),
        place: place::find(&log[start..end], at - start),
        from: Source::Log(at),
        is_sure,
    }
}

/// A few lines before the message, but nothing before a gap or a warning.
fn first_shown(log: &[LogLine], step: &Step, at: usize) -> usize {
    let first = step.lines.start.max(at.saturating_sub(LINES_BEFORE));
    let is_other =
        |line: &LogLine| line.text.trim().is_empty() || is_warning(line) || !is_output(line);
    let gap = (first..at).rev().find(|before| is_other(&log[*before]));
    gap.map_or(first, |gap| gap + 1)
}

/// Whether GitHub marked the line, which makes an action fail.
fn is_error(line: &LogLine) -> bool {
    line.kind == LineKind::Error && !is_end(&line.text) && !line.text.trim().is_empty()
}

/// Whether the marked line also says why.
fn is_marked(line: &LogLine) -> bool {
    line.kind == LineKind::Error && weight(line).is_some()
}

fn is_output(line: &LogLine) -> bool {
    let is_end = line.kind == LineKind::Error && is_end(&line.text);
    !is_end
        && !matches!(
            line.kind,
            LineKind::GroupEnd | LineKind::Action | LineKind::Cut
        )
}

fn without_blank_edges(mut lines: Vec<String>) -> Vec<String> {
    let is_blank = |line: &String| line.trim().is_empty();
    let end = lines
        .iter()
        .rposition(|l| !is_blank(l))
        .map_or(0, |at| at + 1);
    lines.truncate(end);
    lines.into_iter().skip_while(is_blank).collect()
}
