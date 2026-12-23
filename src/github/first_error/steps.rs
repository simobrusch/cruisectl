//! Finds the step that failed in the log of a job.

use std::ops::Range;

use super::closing::{is_cancelled, is_end, is_timeout};
use super::is_error;
use crate::domain::{LineKind, LogLine};

/// The output of a step, without the script and its settings above it. The
/// output of a failed step ends where it failed.
#[derive(Clone)]
pub(super) struct Step {
    pub lines: Range<usize>,
    pub is_cancelled: bool,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Runs commands. Such a step fails with an exit code.
    Script,
    /// Fails if GitHub marked an error in it.
    Action,
    /// Its start is missing, or it cleans up.
    Unknown,
}

impl Step {
    /// Whether it fails by its marks, not by an exit code.
    pub fn is_action(&self) -> bool {
        self.kind == Kind::Action
    }
}

/// The step that failed first.
pub(super) struct Failed {
    pub step: Step,
    /// Whether this step ended the job: the log says that it failed, and that
    /// no other one did or was cancelled. If one was, the first may have been
    /// allowed to fail.
    pub is_certain: bool,
}

/// In a script a mark alone means little: tests can print one.
pub(super) fn failed_step(log: &[LogLine]) -> Option<Failed> {
    let steps = steps(log);
    let has_mark = |step: &Step| step.lines.clone().any(|at| is_error(&log[at]));
    let mut failed = steps.iter().filter_map(|step| {
        let ended = ended(log, step).map(|ended| (ended, true));
        let marked = || (step.kind != Kind::Script && has_mark(step)).then(|| step.clone());
        ended.or_else(|| marked().map(|marked| (marked, step.kind == Kind::Action)))
    });
    if let Some((step, is_said)) = failed.next() {
        return Some(Failed {
            step,
            is_certain: is_said && failed.next().is_none(),
        });
    }
    let step = steps.into_iter().find(has_mark)?;
    Some(Failed {
        step,
        is_certain: false,
    })
}

/// The step up to GitHub's closing words, if it has them.
fn ended(log: &[LogLine], step: &Step) -> Option<Step> {
    let is_marked = |at: &usize| log[*at].kind == LineKind::Error;
    let mut errors = step.lines.clone().filter(is_marked);
    let end = errors.find(|at| is_end(&log[*at].text) || is_timeout(&log[*at].text))?;
    // The words about the time limit are the reason themselves.
    let is_reason = is_timeout(&log[end].text);
    Some(Step {
        lines: step.lines.start..end + usize::from(is_reason),
        is_cancelled: is_cancelled(&log[end].text),
        ..step.clone()
    })
}

fn steps(log: &[LogLine]) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut start = 0;
    let mut kind = Kind::Unknown;
    for (at, line) in log.iter().enumerate() {
        let header = header(log, at);
        let is_border = line.kind == LineKind::Action || line.text == "Post job cleanup.";
        if header.is_none() && !is_border {
            continue;
        }
        steps.push((start..at, kind));
        (start, kind) = header.map_or((at + 1, Kind::Unknown), |h| (h.end, h.kind));
    }
    steps.push((start.min(log.len())..log.len(), kind));
    let steps = steps.into_iter().filter(|(lines, _)| !lines.is_empty());
    steps
        .map(|(lines, kind)| Step {
            lines,
            kind,
            is_cancelled: false,
        })
        .collect()
}

struct Header {
    end: usize,
    kind: Kind,
}

/// GitHub starts each step with a group: the script or the action, then its
/// settings. Programs can print a group with such a title too.
fn header(log: &[LogLine], at: usize) -> Option<Header> {
    let title = log[at].text.strip_prefix("Run ");
    let title = title.filter(|_| log[at].kind == LineKind::Group)?;
    let is_end = |line: &LogLine| matches!(line.kind, LineKind::Group | LineKind::GroupEnd);
    let rest = &log[at + 1..];
    let size = rest.iter().position(is_end).unwrap_or(0);
    let is_script = rest[..size]
        .iter()
        .any(|line| line.text.starts_with("shell: "));
    let name = title.split(' ').next().unwrap_or_default();
    let is_action = name.contains('@') || name.starts_with("./") || name.starts_with("docker://");
    (is_script || is_action).then_some(Header {
        end: at + 1 + size,
        kind: if is_script {
            Kind::Script
        } else {
            Kind::Action
        },
    })
}
