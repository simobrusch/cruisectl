//! The open pull requests with their reviews and diffs.

use jiff::Timestamp;

use super::{REPO, ago, alex, diffs, jonas, key, lena, person};
use crate::domain::{Comment, FileChange, Person, Pr, PrId, Review, Verdict};

pub(in crate::demo) fn prs(now: Timestamp) -> Vec<Pr> {
    vec![
        audit_log(now),
        export_columns(now),
        webhooks(now),
        date_parsing(now),
        token_refresh(now),
    ]
}

/// An open pull request of Alex that nobody has been asked to review.
fn pr(number: u32, story: u32, title: &str, branch: &str, updated: Timestamp) -> Pr {
    Pr {
        id: PrId {
            repo: REPO.into(),
            number,
        },
        story: Some(key(story)),
        title: title.into(),
        branch: branch.into(),
        author: alex(),
        draft: false,
        merged: false,
        reviewers: Vec::new(),
        comments: Vec::new(),
        files: Vec::new(),
        updated,
    }
}

/// A changed file; its line counts are those of the patch.
fn file(path: &str, patch: &str) -> FileChange {
    let count = |sign| {
        let lines = patch.lines().filter(|line| line.starts_with(sign));
        lines.map(|_| 1).sum()
    };
    FileChange {
        path: path.into(),
        added: count('+'),
        removed: count('-'),
        patch: patch.into(),
    }
}

fn review(person: Person, verdict: Verdict, asked: Timestamp) -> Review {
    Review {
        person,
        verdict,
        asked,
    }
}

/// An open comment of a person.
fn comment(author: Person, at: Timestamp, place: &str, text: &str) -> Comment {
    Comment {
        author,
        from_ai: false,
        at,
        text: text.into(),
        place: Some(place.into()),
        resolved: false,
    }
}

/// A comment of the Copilot review that has been dealt with.
fn ai_comment(at: Timestamp, place: &str, text: &str) -> Comment {
    Comment {
        from_ai: true,
        resolved: true,
        ..comment(person("copilot", "Copilot"), at, place, text)
    }
}

fn audit_log(now: Timestamp) -> Pr {
    let asked = ago(now, 24 * 60);
    Pr {
        reviewers: vec![
            review(lena(), Verdict::Waiting, asked),
            review(jonas(), Verdict::Approved, asked),
        ],
        files: vec![file("src/audit.rs", diffs::AUDIT)],
        ..pr(
            83,
            133,
            "Add audit log endpoint",
            "PAY-133-audit-log-endpoint",
            ago(now, 20 * 60),
        )
    }
}

fn export_columns(now: Timestamp) -> Pr {
    Pr {
        reviewers: vec![review(jonas(), Verdict::Waiting, ago(now, 50))],
        comments: vec![
            comment(
                jonas(),
                ago(now, 8),
                "src/export.rs:52",
                "Finance imports the old name. Can we keep both until March?",
            ),
            comment(
                lena(),
                ago(now, 5),
                "tests/export.rs:12",
                "A shorter test name would be easier to read.",
            ),
        ],
        files: vec![
            file("src/export.rs", diffs::EXPORT),
            file("tests/export.rs", diffs::EXPORT_TEST),
        ],
        ..pr(
            85,
            139,
            "Rename export columns",
            "PAY-139-rename-export-columns",
            ago(now, 5),
        )
    }
}

fn webhook_review(now: Timestamp) -> Vec<Comment> {
    let at = ago(now, 52);
    vec![
        ai_comment(at, "src/webhook/retry.rs:43", "Cap the waiting time."),
        ai_comment(at, "src/webhook/retry.rs:12", "Name the constant."),
        ai_comment(at, "src/webhook/retry.rs:41", "Log every failed attempt."),
        ai_comment(at, "src/webhook/retry.rs:45", "Raise the alert only once."),
        ai_comment(
            at,
            "tests/webhook_retry.rs:40",
            "Check the number of calls.",
        ),
        ai_comment(
            at,
            "src/webhook/retry.rs:39",
            "Use a retry library. Rejected by the agent: the repo already has backoff(), \
             and a new dependency needs approval.",
        ),
    ]
}

fn webhooks(now: Timestamp) -> Pr {
    Pr {
        draft: true,
        comments: webhook_review(now),
        files: vec![
            file("src/webhook/retry.rs", diffs::RETRY),
            file("tests/webhook_retry.rs", diffs::RETRY_TEST),
            file("config/shared.toml", diffs::SHARED_CONFIG),
        ],
        ..pr(
            88,
            142,
            "Retry failed webhooks",
            "PAY-142-retry-webhooks",
            ago(now, 35),
        )
    }
}

fn date_parsing(now: Timestamp) -> Pr {
    Pr {
        draft: true,
        files: vec![file("src/date.rs", diffs::DATE)],
        ..pr(
            90,
            148,
            "Fix date parsing",
            "PAY-148-fix-date-parsing",
            ago(now, 4),
        )
    }
}

fn token_refresh(now: Timestamp) -> Pr {
    let asked = ago(now, 2 * 60);
    Pr {
        author: lena(),
        reviewers: vec![review(alex(), Verdict::Waiting, asked)],
        files: vec![file("src/auth/token.rs", diffs::TOKEN)],
        ..pr(91, 129, "Token refresh", "PAY-129-token-refresh", asked)
    }
}
