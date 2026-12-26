//! The open pull requests. There is one that is clean, one that isn't, one that
//! nobody can know it of yet, and one that waits for a review.

use jiff::Timestamp;

use super::talk::Talks;
use super::{ACTIONS, MAIN, PAGE, ago, alex, jonas, key, lena, pr_id, runs, talk};
use crate::domain::{
    Check, Cleanliness, Evidence, Gap, Link, MergeFacts, MergeQueue, MergeState, MergeStatus,
    Person, Pr, PrState, Required, Review, ReviewDecision, Run, Sha, Verdict, cleanliness,
    merge_state,
};

const REQUIRED: [&str; 2] = ["build", "unit tests"];

pub(super) fn prs(now: Timestamp, runs: &[Run], talks: &Talks) -> Vec<Pr> {
    let prs = [
        audit_log(now),
        export_columns(now),
        webhooks(now),
        date_parsing(now),
        token_refresh(now),
    ];
    let judged = |pr: Pr| {
        let run = runs.iter().find(|run| run.pr.as_ref() == Some(&pr.id));
        judged(pr, run, talks)
    };
    prs.map(judged).into()
}

/// An open pull request of Alex that nobody has been asked to review.
fn pr(number: u32, story: u32, title: &str, branch: &str, updated: Timestamp) -> Pr {
    Pr {
        id: pr_id(number),
        url: format!("{PAGE}/pull/{number}"),
        story: Some(key(story)),
        link: Link::Branch,
        also: Vec::new(),
        title: title.into(),
        branch: branch.into(),
        head: runs::head(branch),
        base: MAIN.into(),
        author: alex(),
        draft: false,
        state: PrState::Open,
        reviewers: Vec::new(),
        checks: Vec::new(),
        clean: Cleanliness::Unknown(vec![Gap::NotReadYet]),
        merge: MergeState::Unknown(vec![Gap::NotReadYet]),
        remarks: None,
        open_threads: None,
        resolved: Vec::new(),
        repeats: Vec::new(),
        updated,
    }
}

/// A new one of Alex. The engine finds the story by its branch.
pub(super) fn opened(number: u32, title: &str, branch: &str, now: Timestamp) -> Pr {
    Pr {
        story: None,
        link: Link::None,
        ..pr(number, 0, title, branch, now)
    }
}

/// With all that follows from its run and from what was said about it.
pub(super) fn judged(pr: Pr, run: Option<&Run>, talks: &Talks) -> Pr {
    let checks = run.map(runs::checks).unwrap_or_default();
    let talk = talk::of(&pr, talks);
    let evidence = Evidence {
        head: pr.head.clone(),
        checks: checks.clone(),
        runs: Some(run.map(runs::as_check).into_iter().collect()),
        required: required(),
        ai_remarks: talk.ai_remarks(),
        conflict: Some(false),
        changed_checks: Vec::new(),
        gaps: Vec::new(),
    };
    Pr {
        clean: cleanliness(&evidence),
        merge: merge_state(&facts(&pr, &checks)),
        remarks: Some(talk.heads()),
        open_threads: Some(talk::open_threads(&talk)),
        checks,
        ..pr
    }
}

fn required() -> Vec<Required> {
    let required = |name: &str| Required {
        name: name.into(),
        app: Some(ACTIONS),
    };
    REQUIRED.map(required).into()
}

/// The repo wants a review of everybody who was asked.
fn facts(pr: &Pr, checks: &[Check]) -> MergeFacts {
    let is_approved = |review: &Review| review.verdict == Verdict::Approved;
    let has_reviews = !pr.reviewers.is_empty() && pr.reviewers.iter().all(is_approved);
    MergeFacts {
        status: match (pr.draft, has_reviews) {
            (true, _) => MergeStatus::Draft,
            (false, true) => MergeStatus::Clean,
            (false, false) => MergeStatus::Blocked,
        },
        may_merge: Some(true),
        draft: pr.draft,
        conflict: Some(false),
        review: if has_reviews {
            ReviewDecision::Approved
        } else {
            ReviewDecision::Missing
        },
        rules: Vec::new(),
        code_owner_missing: false,
        last_push_unapproved: false,
        unsigned_commits: false,
        open_threads: 0,
        checks: checks.to_vec(),
        required: required(),
        queue: Some(MergeQueue::Absent),
        gaps: Vec::new(),
    }
}

pub(super) fn review(
    person: Person,
    verdict: Verdict,
    asked: Timestamp,
    commit: Option<Sha>,
) -> Review {
    Review {
        person,
        is_team: false,
        verdict,
        asked: Some(asked),
        commit,
        ai: None,
    }
}

fn audit_log(now: Timestamp) -> Pr {
    // Too long, whatever day it is.
    let asked = ago(now, 5 * 24 * 60);
    let pr = pr(
        83,
        133,
        "Add audit log endpoint",
        "PAY-133-audit-log-endpoint",
        ago(now, 20 * 60),
    );
    Pr {
        reviewers: vec![
            review(lena(), Verdict::Waiting, asked, None),
            review(jonas(), Verdict::Approved, asked, Some(pr.head.clone())),
        ],
        ..pr
    }
}

fn export_columns(now: Timestamp) -> Pr {
    Pr {
        reviewers: vec![review(jonas(), Verdict::Waiting, ago(now, 50), None)],
        ..pr(
            85,
            139,
            "Rename export columns",
            "PAY-139-rename-export-columns",
            ago(now, 5),
        )
    }
}

fn webhooks(now: Timestamp) -> Pr {
    Pr {
        draft: true,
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
        reviewers: vec![review(alex(), Verdict::Waiting, asked, None)],
        ..pr(91, 129, "Token refresh", "PAY-129-token-refresh", asked)
    }
}
