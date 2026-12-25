//! The rows of the screen: why the jobs failed, and a whole log.

use std::borrow::Cow;

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::domain::{
    FailedJob, FailedStep, Failure, Finding, Job, LineKind, Log, LogLine, NoLog, Run, RunState,
    Source,
};
use crate::ui::screens::detail::doc::{Doc, GAP, Join, code, pieces};
use crate::ui::screens::looks::{BROKEN, NO_FAILED_JOB, place};
use crate::ui::screens::words::{count, run_mark};
use crate::ui::text::clean;
use crate::ui::theme::Theme;

/// The part of a log with the message.
pub const MESSAGE: &str = "message";
const INDENT: &str = "    ";
/// Before the line with the message.
const POINTER: &str = "  > ";

#[derive(Debug)]
pub struct Text {
    pub doc: Doc,
    /// The logs that open from the parts of the text.
    logs: Vec<LogOf>,
}

/// A log that can be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogOf {
    pub job: u64,
    pub name: String,
    /// Without one, it is the log of the whole job.
    pub step: Option<FailedStep>,
    pub state: RunState,
    /// The line with the message: where it should be, and what it says.
    pub message: Option<(Option<u64>, String)>,
}

impl LogOf {
    fn part(&self) -> String {
        format!("job {}", self.job)
    }
}

impl Text {
    fn new(width: usize, theme: Theme) -> Self {
        Self {
            doc: Doc::new(width, theme),
            logs: Vec::new(),
        }
    }

    /// The log that opens from this row.
    pub fn log_at(&self, row: usize) -> Option<&LogOf> {
        let part = &self.doc.rows.get(row)?.part;
        self.logs.iter().find(|log| log.part() == *part)
    }

    /// The row with the name of a job. What follows belongs to it.
    fn job(&mut self, log: LogOf) {
        let theme = self.doc.theme;
        self.doc.part(log.part());
        let mark = run_mark(log.state, theme);
        let step = log.step.as_ref().map(|step| clean(&step.name));
        self.doc.line(vec![
            Span::styled(format!("{} ", mark.symbol), mark.style),
            Span::styled(clean(&log.name), theme.title()),
            self.doc
                .dim(step.map_or_else(String::new, |step| format!("{GAP}{step}"))),
        ]);
        self.logs.push(log);
    }

    fn warning(&mut self, text: &str) {
        let style = self.doc.theme.warning();
        self.doc.wrapped(Span::raw("  "), text, style);
    }

    fn page_of(&mut self, run: &Run) {
        let text = format!("Look at the run on GitHub: {}", run.url);
        self.doc.wrapped(Span::raw("  "), &text, Style::new());
    }

    /// The lines as they are, with the message marked.
    fn lines(&mut self, lines: &[LogLine], message: Option<usize>) {
        for (index, line) in lines.iter().enumerate() {
            let lead = if message == Some(index) {
                POINTER
            } else {
                INDENT
            };
            self.log_line(lead, line, message == Some(index));
        }
    }

    fn log_line(&mut self, lead: &'static str, line: &LogLine, is_message: bool) {
        let theme = self.doc.theme;
        let style = match line.kind {
            _ if is_message => theme.danger(),
            LineKind::Plain => Style::new(),
            LineKind::Group => theme.title(),
            LineKind::Command => theme.active(),
            LineKind::Debug | LineKind::Cut => theme.dim(),
            LineKind::Notice => theme.good(),
            LineKind::Warning => theme.warning(),
            LineKind::Error => theme.danger().not_bold(),
            // Notes for GitHub's own page.
            LineKind::GroupEnd | LineKind::Action => return,
        };
        let indent = lead.len();
        let limit = self.doc.width.saturating_sub(indent).max(1);
        let text = code(&said(line));
        for (index, piece) in pieces(&text, limit).into_iter().enumerate() {
            let (join, lead) = match index {
                0 => (Join::None, Cow::Borrowed(lead)),
                _ => (Join::Direct, Cow::Owned(" ".repeat(indent))),
            };
            let lead = Span::styled(lead, theme.danger());
            let line = Line::from(vec![lead, Span::styled(piece, style)]);
            self.doc.push(line, indent, join);
        }
    }
}

/// A color alone would say nothing to some.
fn said(line: &LogLine) -> String {
    let kind = match line.kind {
        LineKind::Error => "Error: ",
        LineKind::Warning => "Warning: ",
        LineKind::Notice => "Notice: ",
        _ => "",
    };
    format!("{kind}{}", line.text)
}

/// Why the run failed. The reason comes first.
pub fn why(failure: Option<&Failure>, run: &Run, width: usize, theme: Theme) -> Text {
    let mut text = Text::new(width, theme);
    let Some(failure) = failure else {
        return text;
    };
    let mut jobs = failure.jobs.iter();
    if failure.is_workflow_broken {
        text.warning(BROKEN);
        text.page_of(run);
    } else if let Some(first) = jobs.next() {
        text.job(log_of(first));
        reason(&mut text, first);
    } else if failure.is_running {
        text.doc.note("No job has failed so far.");
    } else {
        text.warning(NO_FAILED_JOB);
        text.page_of(run);
    }
    if jobs.len() > 0 {
        text.doc.gap();
        text.doc.part("others");
        text.doc.heading("Other failed jobs", "");
        for job in jobs {
            text.job(log_of(job));
            in_short(&mut text, job);
        }
    }
    let has_failed = |job: &&Job| failure.jobs.iter().any(|failed| failed.id == job.id);
    let running = run.known_jobs().iter();
    let running = running.filter(|job| job.state == RunState::Running && !has_failed(job));
    let running: Vec<&Job> = running.filter(|_| failure.is_running).collect();
    if !running.is_empty() {
        text.doc.gap();
        text.doc.part("running");
        text.doc.heading("Still running", "");
        for job in running {
            text.job(LogOf {
                job: job.id,
                name: job.name.clone(),
                step: None,
                state: job.state,
                message: None,
            });
        }
    }
    text.doc.trim_end();
    text
}

fn log_of(job: &FailedJob) -> LogOf {
    LogOf {
        job: job.id,
        name: job.name.clone(),
        step: job.step.clone(),
        state: RunState::Failed,
        message: message(job).map(|at| {
            let before = job.log.before;
            let line = before.map(|before| before + at as u64);
            (line, job.log.lines[at].text.clone())
        }),
    }
}

/// The line of the shown log with the message.
fn message(job: &FailedJob) -> Option<usize> {
    job.finding.as_ref()?.index_in(&job.log.lines)
}

fn reason(text: &mut Text, job: &FailedJob) {
    let lines = &job.log.lines;
    let theme = text.doc.theme;
    if let Some(finding) = &job.finding {
        let title = Span::styled(format!("  {}", why_word(finding)), theme.title());
        let place = finding.place.as_ref().map(place);
        let place = place.map(|place| Span::raw(format!("{GAP}{place}")));
        text.doc.line([title].into_iter().chain(place).collect());
        // The answer comes first, however long the lines before it are.
        let start = message(job).filter(|_| finding.from != Source::Annotation);
        let start = start.and_then(|at| {
            let mut said = finding.text.iter();
            said.position(|said| *said == lines[at].text)
        });
        let said = finding.text[start.unwrap_or(0)..].join("\n");
        text.doc.recorded(INDENT.len(), &said, theme.danger());
        if !lines.is_empty() {
            let title = match message(job) {
                Some(_) => "  The log around it",
                None => "  The end of the log",
            };
            text.doc.gap();
            text.doc.line(vec![Span::styled(title, theme.title())]);
        }
    } else if !lines.is_empty() {
        let title = "  No clear message. The log ends like this:";
        text.doc.line(vec![Span::styled(title, theme.title())]);
    }
    if !lines.is_empty() {
        if let Some(before) = job.log.before.filter(|before| *before > 0) {
            let before = usize::try_from(before).unwrap_or(usize::MAX);
            let before = count(before, "line", "lines");
            text.doc.note(&format!("{INDENT}{before} before"));
        }
        text.lines(lines, message(job));
    }
    if let Some(note) = note(&job.log) {
        text.warning(note);
    }
}

/// The message of a job that isn't the first one.
fn in_short(text: &mut Text, job: &FailedJob) {
    let line = message(job).map(|at| job.log.lines[at].text.as_str());
    let first = || job.finding.as_ref()?.text.first().map(String::as_str);
    if let Some(line) = line.or_else(first) {
        text.doc
            .line(vec![Span::raw(format!("{INDENT}{}", clean(line.trim())))]);
    } else if let Some(note) = note(&job.log) {
        text.warning(note);
    }
}

fn why_word(finding: &Finding) -> &'static str {
    if finding.is_sure {
        "Why it failed"
    } else {
        "Probably why it failed"
    }
}

/// What to know about a log that isn't complete.
fn note(log: &Log) -> Option<&'static str> {
    let is_empty = log.lines.is_empty();
    Some(match log.missing? {
        NoLog::Gone => "The log is no longer available.",
        NoLog::StillRunning => "The job still runs. The log of a step comes when it ends.",
        NoLog::TooLarge if is_empty => "The log is too large. Look at it on GitHub.",
        NoLog::TooLarge => "The log is too large, so only its end was read.",
        NoLog::Failed => "The log could not be read. cruisectl tries it again.",
    })
}

/// A log as far as GitHub has it. Without a known message, its end is in front.
pub fn whole(log: Option<&Log>, of: &LogOf, run: &Run, width: usize, theme: Theme) -> Text {
    let mut text = Text::new(width, theme);
    let Some(log) = log else {
        return text;
    };
    let message = of.message.as_ref();
    let message = message.and_then(|(at, line)| place_of(&log.lines, *at, line));
    text.doc.follows = of.message.is_none();
    // The end is the next best place.
    let end = || log.lines.len().checked_sub(1);
    let front = message.or_else(end).filter(|_| of.message.is_some());
    text.doc.part("before");
    match log.missing {
        Some(NoLog::TooLarge) if !log.lines.is_empty() => {
            text.warning("Only the end of the log is here, because it is too large.");
            text.page_of(run);
            text.doc.gap();
        }
        None if log.lines.is_empty() => text.doc.note("The log is empty."),
        _ => {}
    }
    for (index, line) in log.lines.iter().enumerate() {
        let is_message = message == Some(index);
        if front == Some(index) {
            text.doc.part(MESSAGE);
        }
        text.log_line(if is_message { POINTER } else { INDENT }, line, is_message);
        if front == Some(index) {
            text.doc.part("after");
        }
    }
    let is_told = log.missing == Some(NoLog::TooLarge) && !log.lines.is_empty();
    if let Some(note) = note(log).filter(|_| !is_told) {
        text.doc.gap();
        text.warning(note);
    }
    text
}

/// The line that says this, if possible the one with this number.
fn place_of(lines: &[LogLine], number: Option<u64>, text: &str) -> Option<usize> {
    let is_it = |index: &usize| lines.get(*index).is_some_and(|line| line.text == text);
    let number = number.and_then(|number| usize::try_from(number).ok());
    let last = || lines.iter().rposition(|line| line.text == text);
    number.filter(is_it).or_else(last)
}
