//! The rows of the screen: why the jobs failed, and a whole log.

use std::borrow::Cow;

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::domain::{
    FailedJob, FailedStep, Failure, Finding, Job, LineKind, Log, LogLine, NoLog, Run, RunState,
    Source,
};
use crate::ui::screens::detail::doc::{Doc, GAP, Join, code, pieces};
use crate::ui::screens::looks::{BROKEN, NO_FAILED_JOB, NO_NOTES, missing_jobs, place};
use crate::ui::screens::words::{count, run_mark};
use crate::ui::text::clean;
use crate::ui::theme::Theme;

/// The part of a log with the message.
pub const MESSAGE: &str = "message";
const EMPTY: &str = "The log is empty.";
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
    pub message: Option<Message>,
}

/// Where the message of a job stands in its log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// The number of its line, if the whole log was counted.
    line: Option<u64>,
    /// What stands around it, and which of these lines it is.
    lines: Vec<String>,
    at: usize,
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
    if let Some(note) = missing_jobs(failure) {
        text.doc.gap();
        text.warning(note);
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
    let is_unknown = failure.is_running && run.jobs.is_none();
    if !running.is_empty() || is_unknown {
        text.doc.gap();
        text.doc.part("running");
        text.doc.heading("Still running", "");
        if is_unknown {
            text.doc.note("  Jobs not read yet.");
        }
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
        message: message(job).map(|at| Message {
            line: job.log.before.map(|before| before + at as u64),
            lines: job.log.lines.iter().map(|line| line.text.clone()).collect(),
            at,
        }),
    }
}

/// The line of the shown log with the message.
fn message(job: &FailedJob) -> Option<usize> {
    job.finding.as_ref()?.index_in(&job.log.lines)
}

fn reason(text: &mut Text, job: &FailedJob) {
    let lines = &job.log.lines[..];
    let lines = if job.log.is_blank() { &[] } else { lines };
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
    notes(text, job);
}

/// Why something about a job is missing.
fn notes(text: &mut Text, job: &FailedJob) {
    if let Some(note) = note(&job.log) {
        text.warning(&note);
    } else if job.finding.is_none() && job.log.is_empty() {
        text.doc.note(&format!("  {EMPTY}"));
    }
    if job.lacks_notes {
        text.warning(NO_NOTES);
    }
}

/// The message of a job that isn't the first one.
fn in_short(text: &mut Text, job: &FailedJob) {
    let line = message(job).map(|at| job.log.lines[at].text.as_str());
    let first = || job.finding.as_ref()?.text.first().map(String::as_str);
    if let (Some(line), Some(finding)) = (line.or_else(first), &job.finding) {
        let guess = if finding.is_sure { "" } else { "Probably: " };
        let line = clean(line.trim());
        text.doc
            .line(vec![Span::raw(format!("{INDENT}{guess}{line}"))]);
    } else {
        notes(text, job);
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
fn note(log: &Log) -> Option<Cow<'static, str>> {
    let is_empty = log.lines.is_empty();
    let note = match log.missing.as_ref()? {
        NoLog::Refused(why) => return Some(format!("The log can't be read. {why}").into()),
        NoLog::Gone => "The log is no longer available.",
        NoLog::StillRunning => "The job still runs. The log of a step comes when it ends.",
        NoLog::TooLarge if is_empty => "The log is too large. Look at it on GitHub.",
        NoLog::TooLarge => "The log is too large, so only its end was read.",
        NoLog::Failed => "The log could not be read. cruisectl tries it again.",
    };
    Some(note.into())
}

/// A log as far as GitHub has it. Without a known message, its end is in front.
pub fn whole(log: Option<&Log>, of: &LogOf, run: &Run, width: usize, theme: Theme) -> Text {
    let mut text = Text::new(width, theme);
    let Some(log) = log else {
        return text;
    };
    let message = of.message.as_ref();
    let message = message.and_then(|message| place_of(&log.lines, message));
    text.doc.follows = of.message.is_none();
    // The end is the next best place.
    let end = || log.lines.len().checked_sub(1);
    let front = message.or_else(end).filter(|_| of.message.is_some());
    text.doc.part("before");
    // Nobody counts what comes before the end of a large log, also while it grows.
    let is_large = log.missing == Some(NoLog::TooLarge) || log.before.is_none();
    let is_told = is_large && !log.lines.is_empty();
    if is_told {
        text.warning("Only the end of the log is here, because it is too large.");
        text.page_of(run);
        text.doc.gap();
    } else if log.missing.is_none() && log.is_blank() {
        text.doc.note(EMPTY);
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
    let is_told = is_told && log.missing == Some(NoLog::TooLarge);
    if let Some(note) = note(log).filter(|_| !is_told) {
        text.doc.gap();
        text.warning(&note);
    }
    text
}

/// The line of the message, by its number, or else the one with the most of the same
/// lines around it: many tools repeat what failed at the end.
fn place_of(lines: &[LogLine], message: &Message) -> Option<usize> {
    let Message {
        line,
        lines: around,
        at,
    } = message;
    let text = around.get(*at)?;
    let is_it = |index: &usize| lines.get(*index).is_some_and(|line| line.text == *text);
    let number = line.and_then(|line| usize::try_from(line).ok());
    let same_around = |index: &usize| {
        let there = around.iter().enumerate().filter(|(other, text)| {
            let line = (index + other).checked_sub(*at);
            line.and_then(|line| lines.get(line))
                .is_some_and(|line| line.text == **text)
        });
        there.count()
    };
    let best = || (0..lines.len()).filter(is_it).max_by_key(same_around);
    number.filter(is_it).or_else(best)
}
