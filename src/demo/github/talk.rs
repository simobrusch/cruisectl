//! What was said about the pull requests.

use std::collections::BTreeMap;

use jiff::Timestamp;

use super::{ago, copilot, diffs, jonas, lena};
use crate::domain::{
    Answered, FilePlace, Person, Pr, Remark, RemarkId, RemarkKind, Row, Talk, Thread, ThreadId,
    ThreadKind, ThreadRights,
};
use crate::github::patch;

/// By the numbers of the pull requests. One without a talk isn't here.
pub(super) type Talks = BTreeMap<u32, Talk>;

pub(super) fn all(now: Timestamp) -> Talks {
    let talks = [
        (85, export_columns(now)),
        (88, webhooks(now)),
        (90, date_parsing(now)),
    ];
    let numbered = |(number, threads): (u32, Vec<Thread>)| {
        let threads = (1..).zip(threads);
        let threads = threads.map(|(index, thread)| numbered(number * 100 + index * 10, thread));
        let talk = Talk {
            threads: threads.collect(),
            ..none()
        };
        (number, talk)
    };
    talks.map(numbered).into()
}

pub(super) fn none() -> Talk {
    Talk {
        threads: Vec::new(),
        has_pending_review: false,
        is_cut: false,
        is_refused: false,
    }
}

fn numbered(id: u32, thread: Thread) -> Thread {
    let remarks = (0..).zip(thread.remarks);
    let remarks = remarks.map(|(at, remark): (u32, _)| Remark {
        id: RemarkId(format!("PRRC_{}", id + at)),
        ..remark
    });
    Thread {
        id: ThreadId(format!("PRRT_{id}")),
        remarks: remarks.collect(),
        ..thread
    }
}

/// What was said about this one so far.
pub(super) fn of(pr: &Pr, talks: &Talks) -> Talk {
    let talk = talks.get(&pr.id.number).cloned().unwrap_or_else(none);
    talk.with_open(&pr.author, &[])
}

pub(super) fn open_threads(talk: &Talk) -> u32 {
    let is_open = |thread: &&Thread| thread.kind == ThreadKind::Lines && !thread.is_resolved;
    let open = talk.threads.iter().filter(is_open);
    u32::try_from(open.count()).unwrap_or(u32::MAX)
}

/// A remark of a person.
pub(super) fn remark(author: Person, at: Timestamp, text: &str) -> Remark {
    Remark {
        id: RemarkId(String::new()),
        author,
        from_ai: false,
        kind: RemarkKind::Thread,
        at,
        edited: None,
        text: text.into(),
        is_cut: false,
        answer: None,
        open: true,
    }
}

/// An open thread with one remark about a line.
fn thread(author: Person, at: Timestamp, (path, line): (&str, u32), text: &str) -> Thread {
    Thread {
        id: ThreadId(String::new()),
        kind: ThreadKind::Lines,
        place: Some(FilePlace {
            path: path.into(),
            line: Some(line),
        }),
        lines: lines_to(path, line),
        about: Some((line, line)),
        is_resolved: false,
        is_outdated: false,
        can: ThreadRights {
            reply: true,
            resolve: true,
            reopen: false,
        },
        remarks: vec![remark(author, at, text)],
    }
}

/// The changes up to this line of the new file.
fn lines_to(path: &str, line: u32) -> Vec<Row> {
    let text = match path {
        "src/export.rs" => diffs::EXPORT,
        "tests/export.rs" => diffs::EXPORT_TEST,
        "src/webhook/retry.rs" => diffs::RETRY,
        "tests/webhook_retry.rs" => diffs::RETRY_TEST,
        "src/date.rs" => diffs::DATE,
        _ => return Vec::new(),
    };
    let hunks = patch(text).unwrap_or_default().into_iter();
    let mut rows: Vec<_> = hunks.flat_map(|hunk| hunk.lines).collect();
    let last = rows.iter().position(|row| row.new == Some(line));
    rows.truncate(last.map_or(0, |last| last + 1));
    rows
}

/// Below the pull request, where nobody can answer in a thread.
pub(super) fn below(remark: Remark, kind: ThreadKind) -> Thread {
    Thread {
        id: ThreadId(String::new()),
        kind,
        place: None,
        lines: Vec::new(),
        about: None,
        is_resolved: false,
        is_outdated: false,
        can: ThreadRights {
            reply: false,
            resolve: false,
            reopen: false,
        },
        remarks: vec![remark],
    }
}

fn from_ai(thread: Thread) -> Thread {
    let remarks = thread.remarks.into_iter().map(|remark| Remark {
        from_ai: true,
        ..remark
    });
    Thread {
        remarks: remarks.collect(),
        ..thread
    }
}

/// The same once it is resolved on GitHub, or once it is open again.
pub(super) fn resolved(thread: Thread, is_resolved: bool) -> Thread {
    let remarks = thread.remarks.into_iter().map(|remark| Remark {
        answer: is_resolved.then_some(Answered::Resolved),
        ..remark
    });
    Thread {
        is_resolved,
        can: ThreadRights {
            resolve: !is_resolved,
            reopen: is_resolved,
            ..thread.can
        },
        remarks: remarks.collect(),
        ..thread
    }
}

fn export_columns(now: Timestamp) -> Vec<Thread> {
    let outdated = Thread {
        is_outdated: true,
        ..thread(
            lena(),
            ago(now, 5),
            ("tests/export.rs", 12),
            "A shorter test name would be easier to read.",
        )
    };
    let below = |author, minutes, text| {
        let remark = remark(author, ago(now, minutes), text);
        below(remark, ThreadKind::Conversation)
    };
    vec![
        below(lena(), 40, "Does the API use the new name already?"),
        below(super::alex(), 30, "Yes, since the last release."),
        thread(
            jonas(),
            ago(now, 8),
            ("src/export.rs", 52),
            "Finance imports the old name. Can we keep both until March?\n\n\
             ```suggestion\n        \"customer\",\n        \"customer_ref\",\n```",
        ),
        outdated,
    ]
}

/// A review of Copilot that has been dealt with.
fn webhooks(now: Timestamp) -> Vec<Thread> {
    let retry = "src/webhook/retry.rs";
    let remarks = [
        ((retry, 43), "Cap the waiting time."),
        ((retry, 12), "Name the constant."),
        ((retry, 41), "Log every failed attempt."),
        ((retry, 45), "Raise the alert only once."),
        (("tests/webhook_retry.rs", 40), "Check the number of calls."),
        (
            (retry, 39),
            "Use a retry library. Rejected by the agent: the repo already has backoff(), \
             and a new dependency needs approval.",
        ),
    ];
    let at = ago(now, 52);
    let done = |(place, text)| resolved(from_ai(thread(copilot(), at, place, text)), true);
    remarks.map(done).into()
}

fn date_parsing(now: Timestamp) -> Vec<Thread> {
    let summary = Remark {
        kind: RemarkKind::Summary,
        ..remark(
            copilot(),
            ago(now, 3),
            "This reads dates in the time zone of the account. One comment.",
        )
    };
    let place = ("src/date.rs", 22);
    let text = "`to_zoned` fails for a time that a change of the clocks skips. \
        Say what should happen then.";
    let threads = [
        below(summary, ThreadKind::Review),
        thread(copilot(), ago(now, 3), place, text),
    ];
    threads.map(from_ai).into()
}
