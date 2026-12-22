//! The runs with their jobs, the failed ones first.

use ratatui::style::Style;
use ratatui::text::Span;

use super::Context;
use super::doc::{Doc, GAP};
use super::shorten::Long;
use super::words::{age, count, duration, run_mark};
use crate::domain::{Job, Run, RunState};
use crate::ui::text::{clean, pad, width};

/// How much of a log is shown.
const LOG_LINES: usize = 20;

/// The name of the part that holds a run.
pub fn part(id: u64) -> String {
    format!("run {id}")
}

pub fn draw(doc: &mut Doc, (current, earlier): (Vec<&Run>, Vec<&Run>), context: &Context) {
    if current.is_empty() {
        doc.note("No checks ran yet.");
        return;
    }
    draw_runs(doc, current, context);
    if !earlier.is_empty() {
        doc.gap();
        doc.part("earlier");
        doc.heading("Earlier runs", "");
        draw_runs(doc, earlier, context);
    }
}

fn draw_runs(doc: &mut Doc, mut runs: Vec<&Run>, context: &Context) {
    runs.sort_by_key(|run| urgency(run.state));
    for run in runs {
        doc.gap();
        draw_run(doc, run, context);
    }
}

pub fn draw_run(doc: &mut Doc, run: &Run, context: &Context) {
    doc.part(part(run.id));
    let mark = run_mark(run.state, context.theme);
    let symbol = Span::styled(format!("{} ", mark.symbol), mark.style);
    let name = Span::styled(clean(&run.workflow), context.theme.title());
    let word = Span::styled(format!("{GAP}{}", mark.word), mark.style);
    let at = doc.dim(format!("{GAP}{}", age(context.now, run.at)));
    doc.line_with(vec![symbol], Long::text(name), vec![word, at]);
    if run.state == RunState::WaitingForApproval {
        draw_approval(doc, run);
    }

    let mut jobs: Vec<&Job> = run.jobs.iter().collect();
    jobs.sort_by_key(|job| urgency(job.state));
    let failed = jobs.partition_point(|job| job.state == RunState::Failed);
    let names = jobs.iter().map(|job| width(&clean(&job.name)));
    let names = names.max().unwrap_or(0).min(context.width / 2);
    let (failed, others) = jobs.split_at(failed);
    for job in failed {
        draw_job(doc, job, names);
    }
    draw_log(doc, &run.log_excerpt);
    for job in others {
        draw_job(doc, job, names);
    }
}

/// What goes on once you agree.
fn draw_approval(doc: &mut Doc, run: &Run) {
    let waiting = run.jobs.iter();
    let waiting = waiting.filter(|job| job.state == RunState::WaitingForApproval);
    let names: Vec<_> = waiting.map(|job| job.name.as_str()).collect();
    let text = if names.is_empty() {
        "Waits for your approval.".into()
    } else {
        format!("Waits for your approval to run {}.", names.join(", "))
    };
    doc.wrapped(Span::raw("  "), &text, doc.theme.warning());
    doc.gap();
}

fn draw_job(doc: &mut Doc, job: &Job, names: usize) {
    let mark = run_mark(job.state, doc.theme);
    // Passed is the usual case, and its symbol says enough.
    let outcome = match (job.seconds, job.state) {
        (Some(seconds), _) => doc.dim(duration(seconds)),
        (None, RunState::Passed) => Span::raw(""),
        (None, _) => Span::styled(mark.word, mark.style),
    };
    doc.line(vec![
        Span::styled(format!("  {} ", mark.symbol), mark.style),
        Span::raw(format!("{}   ", pad(&clean(&job.name), names))),
        outcome,
    ]);
}

/// The end of the log, right below the jobs that failed.
fn draw_log(doc: &mut Doc, log: &str) {
    let lines: Vec<&str> = log.trim_end().lines().collect();
    if lines.is_empty() {
        return;
    }
    doc.gap();
    let hidden = lines.len().saturating_sub(LOG_LINES);
    let before = match hidden {
        0 => String::new(),
        hidden => format!("{} before", count(hidden, "line", "lines")),
    };
    doc.line(vec![
        Span::styled("    End of the log", doc.theme.title()),
        doc.dim(format!("   {before}")),
    ]);
    doc.recorded(4, &lines[hidden..].join("\n"), Style::new());
    doc.gap();
}

fn urgency(state: RunState) -> u8 {
    match state {
        RunState::Failed => 0,
        RunState::WaitingForApproval => 1,
        RunState::Running => 2,
        RunState::Queued => 3,
        RunState::Cancelled => 4,
        RunState::Passed => 5,
    }
}
