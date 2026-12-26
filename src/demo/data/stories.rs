//! The stories of the two sprints and the backlog.

use jiff::Timestamp;

use super::{
    IN_PROGRESS, IN_REVIEW, NEXT_SPRINT, RELEASED, SPRINT, TO_DO, ago, alex, jonas, key, lena,
    priya, status,
};
use crate::domain::{Comment, IssueId, Readiness, Story};

/// All stories, ranked within their sprint or the backlog in the order here.
pub(super) fn stories(now: Timestamp) -> Vec<Story> {
    let all = [to_do(), in_progress(now), review_and_done(), later()].concat();
    all.iter()
        .enumerate()
        .map(|(at, story)| {
            let earlier = all[..at].iter().filter(|s| s.sprint == story.sprint);
            Story {
                rank: 1 + earlier.map(|_| 1).sum::<u32>(),
                ..story.clone()
            }
        })
        .collect()
}

/// A story of the active sprint that nobody has taken.
fn story(number: u32, title: &str, status_name: &str, points: f32, description: &str) -> Story {
    Story {
        id: IssueId((10_000 + number).to_string()),
        key: key(number),
        title: title.into(),
        kind: "Story".into(),
        status: status(status_name),
        epic: None,
        sub_task_of: None,
        assignee: None,
        points: Some(points),
        sprint: Some(SPRINT),
        rank: 0,
        description: description.into(),
        criteria: Vec::new(),
        comments: Vec::new(),
        readiness: Readiness::Unknown,
        updated: None,
        mark: None,
    }
}

fn lines(texts: &[&str]) -> Vec<String> {
    texts.iter().map(ToString::to_string).collect()
}

fn to_do() -> Vec<Story> {
    let cache = Story {
        assignee: Some(alex()),
        criteria: lines(&[
            "Repeat lookups within 60s use the cache",
            "Updating a customer clears its entry",
        ]),
        readiness: Readiness::Ready,
        ..story(
            155,
            "Cache customer lookup",
            TO_DO,
            3.0,
            "Every invoice line looks the customer up again. Cache the lookup.",
        )
    };
    let errors = Story {
        assignee: Some(alex()),
        readiness: Readiness::Unclear(
            "No acceptance criteria. Two imports exist: customers and invoices.".into(),
        ),
        ..story(
            157,
            "Improve errors",
            TO_DO,
            5.0,
            "Improve error handling in the import.",
        )
    };
    let docs = Story {
        kind: "Task".into(),
        readiness: Readiness::Ready,
        ..story(
            158,
            "Update API docs",
            TO_DO,
            2.0,
            "The API docs miss the new export and audit log endpoints.",
        )
    };
    vec![cache, errors, docs]
}

fn webhooks(now: Timestamp) -> Story {
    let note = Comment {
        author: priya(),
        from_ai: false,
        at: ago(now, 26 * 60),
        text: "Please use the existing alert channel.".into(),
        place: None,
        resolved: false,
    };
    Story {
        assignee: Some(alex()),
        criteria: lines(&[
            "Retry up to 5 times",
            "Wait longer after each failure",
            "Alert when all retries fail",
        ]),
        comments: vec![note],
        ..story(
            142,
            "Retry failed webhooks",
            IN_PROGRESS,
            5.0,
            "As a payment operator I want failed webhooks retried so that customers don't miss events.",
        )
    }
}

fn in_progress(now: Timestamp) -> Vec<Story> {
    let limit = Story {
        assignee: Some(alex()),
        ..story(
            151,
            "Add rate limit",
            IN_PROGRESS,
            3.0,
            "Limit how many requests one client can send per minute, on every route.",
        )
    };
    let dates = Story {
        kind: "Bug".into(),
        assignee: Some(alex()),
        ..story(
            148,
            "Fix date parsing",
            IN_PROGRESS,
            2.0,
            "Dates around the change to summer time are off by one hour.",
        )
    };
    vec![webhooks(now), limit, dates]
}

fn review_and_done() -> Vec<Story> {
    let columns = Story {
        assignee: Some(alex()),
        ..story(
            139,
            "Rename export columns",
            IN_REVIEW,
            2.0,
            "Give the columns of the export the same names as the API fields.",
        )
    };
    let audit = Story {
        assignee: Some(alex()),
        ..story(
            133,
            "Audit log endpoint",
            IN_REVIEW,
            5.0,
            "Let admins read who changed an invoice, and when.",
        )
    };
    let token = Story {
        assignee: Some(lena()),
        ..story(
            129,
            "Token refresh",
            IN_REVIEW,
            3.0,
            "Refresh login tokens before they expire.",
        )
    };
    let cleanup = Story {
        kind: "Task".into(),
        assignee: Some(jonas()),
        ..story(
            130,
            "Clean up old jobs",
            RELEASED,
            1.0,
            "Delete the job records that are older than 90 days.",
        )
    };
    vec![columns, audit, token, cleanup]
}

/// The backlog and the next sprint.
fn later() -> Vec<Story> {
    [backlog(), next_sprint()].concat()
}

fn backlog() -> Vec<Story> {
    let refund = Story {
        sprint: None,
        criteria: lines(&[
            "Send refund.created after a refund",
            "Include the original payment id",
        ]),
        readiness: Readiness::Ready,
        ..story(
            160,
            "Refund webhook event",
            TO_DO,
            3.0,
            "Tell customers about refunds with a webhook.",
        )
    };
    let pdf = Story {
        kind: "Bug".into(),
        sprint: None,
        criteria: lines(&[
            "A 200-line invoice renders under 2s",
            "Memory stays under 300 MB",
            "Existing layouts stay the same",
        ]),
        readiness: Readiness::TooBig("Split speed and memory into two stories.".into()),
        ..story(
            161,
            "Invoice PDF is slow",
            TO_DO,
            8.0,
            "Long invoices take very long to render.",
        )
    };
    vec![refund, pdf]
}

fn next_sprint() -> Vec<Story> {
    let csv = Story {
        sprint: Some(NEXT_SPRINT),
        readiness: Readiness::Unclear("No acceptance criteria.".into()),
        ..story(163, "Export to CSV", TO_DO, 3.0, "Export to CSV.")
    };
    let login = Story {
        kind: "Task".into(),
        sprint: Some(NEXT_SPRINT),
        criteria: lines(&[
            "/login-old redirects to /login",
            "Old templates are deleted",
        ]),
        readiness: Readiness::Ready,
        ..story(
            164,
            "Remove old login page",
            TO_DO,
            2.0,
            "Nobody needs the old login page any more.",
        )
    };
    vec![csv, login]
}
