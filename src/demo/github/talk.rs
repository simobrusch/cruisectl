//! What was said about the pull requests.

use jiff::Timestamp;

use super::{ago, copilot, jonas, lena};
use crate::domain::{
    Answered, FilePlace, Person, Remark, RemarkHead, RemarkId, RemarkKind, Talk, Thread, ThreadId,
    ThreadKind, ThreadRights,
};

pub(super) fn of(number: u32, now: Timestamp) -> Talk {
    let threads = match number {
        85 => export_columns(now),
        88 => webhooks(now),
        _ => Vec::new(),
    };
    let numbered = |(index, thread): (u32, Thread)| {
        let id = number * 100 + index;
        let remarks = thread.remarks.into_iter();
        let remarks = remarks.map(|remark| Remark {
            id: RemarkId(format!("PRRC_{id}")),
            ..remark
        });
        Thread {
            id: ThreadId(format!("PRRT_{id}")),
            remarks: remarks.collect(),
            ..thread
        }
    };
    Talk {
        threads: (1..).zip(threads).map(numbered).collect(),
        has_pending_review: false,
        is_cut: false,
    }
}

/// The same without the texts.
pub(super) fn heads(talk: &Talk) -> Vec<RemarkHead> {
    let of_thread = |thread: &Thread| {
        let head = |remark: &Remark| RemarkHead {
            id: remark.id.clone(),
            author: remark.author.clone(),
            from_ai: remark.from_ai,
            kind: remark.kind,
            at: remark.at,
            place: thread.place.clone(),
            open: !remark.is_settled(),
        };
        thread.remarks.iter().map(head).collect::<Vec<_>>()
    };
    talk.threads.iter().flat_map(of_thread).collect()
}

pub(super) fn open_threads(talk: &Talk) -> u32 {
    let open = talk.threads.iter().filter(|thread| !thread.is_resolved);
    u32::try_from(open.count()).unwrap_or(u32::MAX)
}

/// An open thread with one remark about a line.
fn thread(author: Person, at: Timestamp, (path, line): (&str, u32), text: &str) -> Thread {
    let remark = Remark {
        id: RemarkId(String::new()),
        author,
        from_ai: false,
        kind: RemarkKind::Thread,
        at,
        text: text.into(),
        answer: None,
    };
    Thread {
        id: ThreadId(String::new()),
        kind: ThreadKind::Lines,
        place: Some(FilePlace {
            path: path.into(),
            line: Some(line),
        }),
        lines: Vec::new(),
        is_resolved: false,
        is_outdated: false,
        can: ThreadRights {
            reply: true,
            resolve: true,
        },
        remarks: vec![remark],
    }
}

/// A thread of the Copilot review that has been dealt with.
fn ai_thread(at: Timestamp, place: (&str, u32), text: &str) -> Thread {
    let open = thread(copilot(), at, place, text);
    let remarks = open.remarks.into_iter().map(|remark| Remark {
        from_ai: true,
        answer: Some(Answered::Resolved),
        ..remark
    });
    Thread {
        is_resolved: true,
        remarks: remarks.collect(),
        ..open
    }
}

fn export_columns(now: Timestamp) -> Vec<Thread> {
    vec![
        thread(
            jonas(),
            ago(now, 8),
            ("src/export.rs", 52),
            "Finance imports the old name. Can we keep both until March?",
        ),
        thread(
            lena(),
            ago(now, 5),
            ("tests/export.rs", 12),
            "A shorter test name would be easier to read.",
        ),
    ]
}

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
    remarks
        .map(|(place, text)| ai_thread(at, place, text))
        .into()
}
