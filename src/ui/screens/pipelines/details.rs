//! One run with its jobs and the lines of its log that matter.

use std::collections::VecDeque;

use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use super::super::View;
use super::super::looks::{failure_of, missing_jobs, reasons};
use super::super::words::{age, duration, run_event, run_mark, run_word};
use super::Row;
use crate::domain::{Job, Run, RunState};
use crate::ui::text::{clean, fit, pad, width, wrap};
use crate::ui::theme::Theme;

const INDENT: &str = "  ";
const GAP: &str = "   ";
const CUT: &str = "  …";
/// The indent, the symbol and the space after it.
const SYMBOL_WIDTH: usize = 5;
/// The message or the log keeps this many lines, however many jobs there are.
const LEAST_LOG: usize = 5;
/// States that one line sums up if the jobs do not all fit.
const DULL: [RunState; 4] = [
    RunState::Passed,
    RunState::Cancelled,
    RunState::Skipped,
    RunState::Neutral,
];

/// What fits into the area. If there is more, the jobs that passed, were
/// cancelled or skipped become one line each, and the message is cut at its end. A
/// log without one shows its end.
pub fn lines(row: &Row, view: &View, area: Rect) -> Vec<Line<'static>> {
    let theme = view.theme;
    let [columns, height] = [area.width, area.height].map(usize::from);
    let mut lines = head(row, view, columns);
    let why = why(row.run, view);
    let log = why.rows(columns, height);
    // A blank line and the heading come before the log.
    let extra = if log.is_empty() { 0 } else { 2 };
    let room = height.saturating_sub(lines.len() + extra);
    let jobs = row.run.known_jobs();
    lines.extend(if row.run.jobs.is_none() {
        vec![Line::styled("  Jobs not read yet.", theme.dim())]
    } else if jobs.is_empty() || jobs.len() + log.len() <= room {
        all_jobs(row.run, columns, theme)
    } else {
        let room = room.saturating_sub(log.len().min(LEAST_LOG));
        some_jobs(jobs, columns, room, theme)
    });
    if !log.is_empty() {
        let room = height.saturating_sub(lines.len() + extra);
        lines.extend([
            Line::default(),
            Line::styled(fit(&why.title, columns), theme.title()),
        ]);
        lines.extend(why.fitting(log, room).into_iter().map(Line::raw));
    }
    lines
}

fn head(row: &Row, view: &View, columns: usize) -> Vec<Line<'static>> {
    let (run, theme) = (row.run, view.theme);
    let workflow = fit(&clean(&run.workflow), columns);
    let mut number = format!("Run {}, attempt {}", run.id, run.attempt);
    let event = run_event(&run.event);
    if !event.is_empty() {
        number = format!("{number}{GAP}{event}");
    }
    let mut lines = vec![
        Line::styled(workflow, theme.title()),
        Line::styled(origin(row, view, columns), theme.dim()),
        Line::styled(fit(&number, columns), theme.dim()),
    ];
    if let Some(pr) = row.pr {
        let text = format!("{}{GAP}{}", row.place, clean(&pr.title));
        lines.push(Line::raw(fit(&text, columns)));
    }
    let jobs = run.known_jobs();
    let passed = jobs.iter().filter(|job| job.state == RunState::Passed);
    let note = if jobs.is_empty() {
        String::new()
    } else {
        format!("  {} of {} passed", passed.count(), jobs.len())
    };
    let jobs = Line::from(vec![
        Span::styled("Jobs", theme.title()),
        Span::styled(note, theme.dim()),
    ]);
    lines.extend([Line::default(), jobs]);
    lines
}

/// The repo, the branch and the age. The age is never cut, and the repo only if
/// it takes more than half of the line. If the list names it, that is enough.
fn origin(row: &Row, view: &View, columns: usize) -> String {
    let run = row.run;
    let [mut repo, branch] = [&run.repo, &run.branch].map(|text| clean(text));
    let started = match age(view.now, run.at).as_str() {
        "now" => "now".to_string(),
        age => format!("{age} ago"),
    };
    let room = columns.saturating_sub(width(&started) + 2 * GAP.len());
    if !row.repo.is_empty() && width(&repo) + width(&branch) > room {
        repo.clone_from(&row.repo);
    }
    let repo = fit(&repo, (room / 2).max(room.saturating_sub(width(&branch))));
    let branch = fit(&branch, room.saturating_sub(width(&repo)));
    [repo, branch, started].join(GAP)
}

fn all_jobs(run: &Run, columns: usize, theme: Theme) -> Vec<Line<'static>> {
    let jobs = run.known_jobs();
    if jobs.is_empty() {
        let text = match run.state {
            RunState::Queued
            | RunState::Running
            | RunState::WaitingForApproval
            | RunState::ActionRequired
            | RunState::Other => "No jobs yet.",
            _ => "No job ran.",
        };
        return vec![Line::styled(format!("{INDENT}{text}"), theme.dim())];
    }
    job_lines(&jobs.iter().collect::<Vec<_>>(), columns, theme)
}

/// At most `room` lines, with the failed jobs first.
fn some_jobs(jobs: &[Job], columns: usize, room: usize, theme: Theme) -> Vec<Line<'static>> {
    let is_dull = |job: &&Job| DULL.contains(&job.state);
    let mut shown: Vec<&Job> = jobs.iter().filter(|job| !is_dull(job)).collect();
    shown.sort_by_key(|job| !job.state.has_failed());
    let more = if shown.is_empty() { "" } else { "more " };
    let sums: Vec<Line> = DULL
        .into_iter()
        .filter_map(|state| {
            let count = jobs.iter().filter(|job| job.state == state).count();
            let text = format!("{count} {more}{}", run_word(state));
            (count > 0).then(|| {
                let text = Span::styled(text, theme.dim());
                Line::from(vec![symbol(state, theme), text])
            })
        })
        .collect();
    let room = room.saturating_sub(sums.len());
    let hidden = if shown.len() > room {
        // The line that counts them takes a place too.
        shown.split_off(room.saturating_sub(1)).len()
    } else {
        0
    };
    let mut lines = job_lines(&shown, columns, theme);
    if hidden > 0 {
        let text = format!("  …  {hidden} more jobs");
        lines.push(Line::styled(text, theme.dim()));
    }
    lines.extend(sums);
    lines
}

/// The names are as wide as the longest, unless the results need the room.
fn job_lines(jobs: &[&Job], columns: usize, theme: Theme) -> Vec<Line<'static>> {
    let result = |job: &Job| {
        let time = job.seconds.map(duration);
        time.unwrap_or_else(|| run_word(job.state).into())
    };
    let longest = |widths: &mut dyn Iterator<Item = usize>| widths.max().unwrap_or(0);
    let results = longest(&mut jobs.iter().map(|job| width(&result(job))));
    let names = longest(&mut jobs.iter().map(|job| width(&clean(&job.name))));
    let room = columns.saturating_sub(SYMBOL_WIDTH + INDENT.len() + results);
    let line = |job: &&Job| {
        Line::from(vec![
            symbol(job.state, theme),
            Span::raw(pad(&clean(&job.name), names.min(room))),
            Span::styled(format!("{INDENT}{}", result(job)), theme.dim()),
        ])
    };
    jobs.iter().map(line).collect()
}

fn symbol(state: RunState, theme: Theme) -> Span<'static> {
    let mark = run_mark(state, theme);
    Span::styled(format!("  {}  ", mark.symbol), mark.style)
}

/// Why the run failed, or what is in the way of knowing it.
#[derive(Default)]
struct Why {
    title: String,
    lines: Vec<String>,
    /// Whether the last lines matter most.
    is_log: bool,
}

impl Why {
    /// Not much more than `height` rows, without a cut mark.
    fn rows(&self, columns: usize, height: usize) -> Vec<String> {
        if self.is_log {
            return end_of_log(&self.lines, columns, height);
        }
        let rows = self.lines.iter();
        let rows = rows.flat_map(|line| log_line(&clean(line), columns));
        rows.take(height + 1).collect()
    }

    fn fitting(&self, mut rows: Vec<String>, room: usize) -> Vec<String> {
        if self.is_log {
            return end_of(rows, room);
        }
        if rows.len() > room {
            rows.truncate(room.saturating_sub(1));
            rows.push(CUT.into());
        }
        rows
    }
}

/// Only the first failed job, because the list names the others.
fn why(run: &Run, view: &View) -> Why {
    if !run.state.has_failed() {
        return Why::default();
    }
    let state = view.looks.state(&failure_of(run), view.now, view.theme);
    let state = state.map(|(text, _)| text).into_iter();
    let failure = view.looks.failure(run);
    let about_jobs = failure.and_then(missing_jobs).map(String::from);
    let reason = failure.map(reasons);
    let Some(reason) = reason.and_then(|reasons| reasons.into_iter().next()) else {
        return Why {
            title: "Log".into(),
            lines: state.chain(about_jobs).collect(),
            is_log: true,
        };
    };
    let is_log = reason.before.is_some();
    let place = reason.place.into_iter();
    let notes = reason.notes.into_iter().chain(about_jobs);
    let lines = reason.lines.into_iter();
    Why {
        title: reason.title,
        // A log is cut at its start and a message at its end. The notes may go missing
        // before the message does, as they are on the screen of the run too.
        lines: state.chain(place).chain(lines).chain(notes).collect(),
        is_log,
    }
}

/// The last rows of the log, more than `height` only if there is more to it.
/// The rest of a long log is not looked at, because that takes a while.
///
/// Line by line, because the space at the start of a line means something.
/// Lines that are too long continue below with the same space.
fn end_of_log(log: &[String], columns: usize, height: usize) -> Vec<String> {
    let mut rows = VecDeque::new();
    for line in log.iter().rev() {
        for row in log_line(&clean(line), columns).into_iter().rev() {
            rows.push_front(row);
        }
        if rows.len() > height {
            break;
        }
    }
    rows.into()
}

fn log_line(line: &str, columns: usize) -> Vec<String> {
    let whole = format!("{INDENT}{line}");
    if width(&whole) <= columns {
        return vec![whole];
    }
    let text = whole.trim_start();
    // A very deep indent would leave no room for the text.
    let indent = (width(&whole) - width(text)).min(columns / 2);
    let parts = wrap(text, columns.saturating_sub(indent)).into_iter();
    parts.map(|part| " ".repeat(indent) + &part).collect()
}

fn end_of(lines: Vec<String>, room: usize) -> Vec<String> {
    if lines.len() <= room {
        return lines;
    }
    let skipped = lines.len() - room.saturating_sub(1);
    let end = lines.into_iter().skip(skipped);
    [CUT.to_string()].into_iter().chain(end).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_end_of_a_long_log_is_prepared() {
        let lines = |count: usize| -> Vec<String> {
            let line = |n| format!("line {n} with a text that needs two rows");
            (1..=count).map(line).collect()
        };

        let whole = end_of_log(&lines(5000), 30, usize::MAX);
        let end = end_of_log(&lines(5000), 30, 9);
        assert_eq!(whole.len(), 10_000);
        assert_eq!(end, whole[whole.len() - 10..]);
        assert_eq!(end_of_log(&lines(4), 30, 9).len(), 8);
    }
}
