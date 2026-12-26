//! Every deed on GitHub.

use uuid::Uuid;

use super::{alex, at, key, pr_id, review_draft, sha};
use crate::domain::*;

/// Fails to compile when a variant is added. Then add it below.
const _: fn(Deed, RerunWhat, Effort, Consent) = |deed, rerun, effort, consent| {
    match deed {
        Deed::Link { .. }
        | Deed::ForgetLink { .. }
        | Deed::Answer { .. }
        | Deed::ForgetAnswer { .. }
        | Deed::Comment { .. }
        | Deed::Reply { .. }
        | Deed::Resolve { .. }
        | Deed::Review { .. }
        | Deed::Open { .. }
        | Deed::SetDraft { .. }
        | Deed::AskReviewers { .. }
        | Deed::AskCopilot { .. }
        | Deed::Describe { .. }
        | Deed::Retitle { .. }
        | Deed::Merge { .. }
        | Deed::DeleteBranch { .. }
        | Deed::Rerun { .. }
        | Deed::Cancel { .. }
        | Deed::Start { .. }
        | Deed::Deploy { .. } => {}
    }
    match rerun {
        RerunWhat::All | RerunWhat::Failed | RerunWhat::Job(_) => {}
    }
    match effort {
        Effort::Lite | Effort::Balanced | Effort::Max => {}
    }
    match consent {
        Consent::None | Consent::Yes | Consent::Typed(_) => {}
    }
};

pub fn consents() -> [Consent; 3] {
    [
        Consent::None,
        Consent::Yes,
        Consent::Typed("production".into()),
    ]
}

/// A merge with what the user wants to happen after it.
pub fn errand() -> Errand {
    Errand {
        deed: Deed::Merge {
            pr: pr_id(),
            head: sha(),
            base: "main".into(),
            method: Some(MergeMethod::Squash),
            title: "Add card form".into(),
            body: String::new(),
        },
        then: Some(Deed::DeleteBranch {
            pr: pr_id(),
            branch: "feat/card".into(),
            head: sha(),
        }),
        text: Some(Uuid::nil().into()),
        start: None,
    }
}

/// A start with what the user saw before it.
pub fn start_errand() -> Errand {
    let start = Deed::Start {
        repo: "shop/pay".into(),
        workflow: 3,
        branch: "main".into(),
        inputs: vec![("target".into(), "staging".into())],
    };
    Errand {
        start: Some(StartNames {
            workflow: "Deploy".into(),
            file: "deploy.yml".into(),
            unset: vec!["note".into()],
        }),
        ..start.into()
    }
}

pub fn doubt() -> Doubt {
    Doubt {
        id: DeedId("0a1b".into()),
        at: at(5),
        what: "GitHub: comment".into(),
        target: "shop/pay#12".into(),
        since: at(6),
        is_taken: false,
    }
}

pub fn kept_text() -> KeptText {
    KeptText {
        notes: Vec::new(),
        id: Uuid::nil(),
        me: Some(alex().id),
        deed: Deed::Comment {
            pr: pr_id(),
            body: "Thanks!".into(),
        },
        at: at(5),
    }
}

pub fn deeds() -> Vec<Deed> {
    [
        on_this_computer(),
        talk(),
        changes_of_the_pr(),
        runs(),
        added_later(),
    ]
    .concat()
}

fn on_this_computer() -> Vec<Deed> {
    vec![
        Deed::Link {
            pr: pr_id(),
            story: Some(key()),
        },
        Deed::ForgetLink { pr: pr_id() },
        Deed::Answer {
            pr: pr_id(),
            remark: RemarkId("IC_1".into()),
            answer: Answered::Seen,
            edited: None,
        },
    ]
}

/// At the end, because saved rows are numbered by their place here.
fn added_later() -> Vec<Deed> {
    let remark = || RemarkId("IC_1".into());
    vec![
        Deed::ForgetAnswer {
            pr: pr_id(),
            remark: remark(),
        },
        Deed::Answer {
            pr: pr_id(),
            remark: remark(),
            answer: Answered::Seen,
            edited: Some(at(2)),
        },
        Deed::Resolve {
            pr: pr_id(),
            thread: ThreadId("PRRT_1".into()),
            resolved: true,
            seen: vec![SeenRemark {
                id: remark(),
                edited: Some(at(2)),
            }],
        },
    ]
}

fn talk() -> Vec<Deed> {
    let thread = || ThreadId("PRRT_1".into());
    let kinds = [
        ReviewKind::Approve,
        ReviewKind::RequestChanges,
        ReviewKind::Comment,
    ];
    let reviews = kinds.map(|verdict| Deed::Review {
        pr: pr_id(),
        head: sha(),
        verdict,
        body: "Almost there.".into(),
        lines: review_draft().lines,
    });
    let others = [
        Deed::Comment {
            pr: pr_id(),
            body: "Thanks!".into(),
        },
        Deed::Reply {
            pr: pr_id(),
            thread: thread(),
            body: "Done.".into(),
        },
        Deed::Resolve {
            pr: pr_id(),
            thread: thread(),
            resolved: true,
            seen: Vec::new(),
        },
    ];
    others.into_iter().chain(reviews).collect()
}

fn changes_of_the_pr() -> Vec<Deed> {
    let copilot = [Effort::Lite, Effort::Balanced, Effort::Max];
    let copilot = copilot.map(|effort| Deed::AskCopilot {
        pr: pr_id(),
        head: sha(),
        effort,
    });
    let drafts = [true, false].map(|draft| Deed::SetDraft {
        pr: pr_id(),
        head: sha(),
        draft,
    });
    let others = [
        Deed::Open {
            repo: "shop/pay".into(),
            branch: "feat/card".into(),
            base: "main".into(),
            title: "Add card form".into(),
            body: "## Why".into(),
            draft: true,
        },
        Deed::AskReviewers {
            pr: pr_id(),
            head: sha(),
            people: vec!["lena".into()],
        },
        Deed::Describe {
            pr: pr_id(),
            part: "How to test it".into(),
            was: PartHash(Some("9f8e".into())),
        },
        Deed::Retitle {
            pr: pr_id(),
            title: "feat: add card form".into(),
            was: "Add card form".into(),
        },
        Deed::Merge {
            pr: pr_id(),
            head: sha(),
            base: "main".into(),
            method: Some(MergeMethod::Squash),
            title: "Add card form (#12)".into(),
            body: "Closes PAY-1".into(),
        },
        Deed::DeleteBranch {
            pr: pr_id(),
            branch: "feat/card".into(),
            head: sha(),
        },
    ];
    others.into_iter().chain(copilot).chain(drafts).collect()
}

fn runs() -> Vec<Deed> {
    let repo = || "shop/pay".to_string();
    let reruns = [RerunWhat::All, RerunWhat::Failed, RerunWhat::Job(9)];
    let reruns = reruns.map(|what| Deed::Rerun {
        repo: repo(),
        run: 7,
        attempt: 2,
        what,
    });
    let deployments = [true, false].map(|approve| Deed::Deploy {
        repo: repo(),
        run: 7,
        attempt: 2,
        head: sha(),
        environments: vec![(5, "production".into())],
        approve,
        comment: "Go".into(),
    });
    let others = [
        Deed::Cancel {
            repo: repo(),
            run: 7,
            attempt: 2,
            force: false,
        },
        Deed::Start {
            repo: "shop/pay".into(),
            workflow: 3,
            branch: "main".into(),
            inputs: vec![("target".into(), "staging".into())],
        },
    ];
    others
        .into_iter()
        .chain(reruns)
        .chain(deployments)
        .collect()
}
