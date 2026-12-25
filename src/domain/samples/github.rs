//! What GitHub has, with every variant.

use uuid::Uuid;

use super::{alex, at, key, pr_id};
use crate::domain::*;

const BUILD: &str = "build";

fn build() -> String {
    BUILD.into()
}

pub fn sha() -> Sha {
    Sha("a1b2c3".into())
}

pub fn place() -> FilePlace {
    FilePlace {
        path: "src/card.rs".into(),
        line: Some(3),
    }
}

pub fn repo() -> Repo {
    Repo {
        id: "shop/pay".into(),
        default_branch: Some("main".into()),
        right: RepoRight::Write,
        synced_at: Some(at(5)),
        // As in rows that do not say so yet.
        knows_prs: false,
        quick_environments: vec!["staging".into()],
    }
}

/// One with every right.
pub fn repos() -> Vec<Repo> {
    let rights = [
        RepoRight::Unknown,
        RepoRight::Read,
        RepoRight::Triage,
        RepoRight::Write,
        RepoRight::Maintain,
        RepoRight::Admin,
    ];
    let repo = |right| Repo { right, ..repo() };
    let unread = Repo {
        default_branch: None,
        right: RepoRight::Unknown,
        synced_at: None,
        ..self::repo()
    };
    rights.map(repo).into_iter().chain([unread]).collect()
}

fn checks() -> Vec<Check> {
    let states = [
        CheckState::Waiting,
        CheckState::Running,
        CheckState::Passed,
        CheckState::Skipped,
        CheckState::Neutral,
        CheckState::Failed,
        CheckState::TimedOut,
        CheckState::Cancelled,
        CheckState::ActionRequired,
        CheckState::StartupFailure,
        CheckState::AwaitingApproval,
        CheckState::Stale,
        CheckState::Other,
    ];
    let needs = [Need::Required, Need::Optional, Need::Unknown];
    let check = |(state, need)| Check {
        name: build(),
        workflow: Some("CI".into()),
        workflow_id: Some(3),
        event: Some("push".into()),
        pr: Some(12),
        app: Some(15368),
        run: Some(7),
        attempt: Some(1),
        state,
        need,
        job: Some(9),
        url: Some("https://github.com/shop/pay/actions/runs/7/job/9".into()),
        at: Some(at(4)),
    };
    let needs = needs.into_iter().cycle();
    states.into_iter().zip(needs).map(check).collect()
}

fn flaws() -> Vec<Flaw> {
    vec![
        Flaw::Conflict,
        Flaw::CheckFailed(build()),
        Flaw::CheckCancelled(build()),
        Flaw::FailedInRun {
            check: build(),
            workflow: Some("CI".into()),
            run: 7,
        },
        Flaw::OpenAiRemark(RemarkId("IC_1".into())),
    ]
}

fn gaps() -> Vec<Gap> {
    vec![
        Gap::NotReadYet,
        Gap::ChecksNotReadable,
        Gap::SourceFailed("the rules of shop/pay".into()),
        Gap::MoreThanWeRead("comments".into()),
        Gap::ChecksChanged(".github/workflows/ci.yml".into()),
        Gap::MaybeReplaced(build()),
        Gap::RequiredUnknown,
        Gap::RequiredMissing(build()),
        Gap::RequiredAppUnknown(build()),
        Gap::NoCheckRan,
        Gap::CheckUnclear(build()),
        Gap::ApprovalPending(build()),
        Gap::FixUnconfirmed(RemarkId("IC_1".into())),
        Gap::RightUnknown,
        Gap::QueueUnknown,
        Gap::MergeStateUnclear,
        Gap::CancelledThenSkipped {
            check: build(),
            run: 7,
        },
        Gap::CheckStale(build()),
        Gap::StillRunning(build()),
        Gap::AiReviewPending("copilot".into()),
        Gap::MergeStatePending,
    ]
}

fn blocks() -> Vec<MergeBlock> {
    vec![
        MergeBlock::NoRight,
        MergeBlock::InQueue,
        MergeBlock::Draft,
        MergeBlock::Conflict,
        MergeBlock::Behind,
        MergeBlock::ChangesRequested,
        MergeBlock::CheckFailed(build()),
        MergeBlock::CheckMissing(build()),
        MergeBlock::CheckStale(build()),
        MergeBlock::CheckNeedsApproval(build()),
        MergeBlock::NotSigned,
        MergeBlock::OpenThreads(2),
        MergeBlock::ReviewMissing,
        MergeBlock::CodeOwnerMissing,
        MergeBlock::LastPushNotApproved,
        MergeBlock::CheckRunning(build()),
        MergeBlock::UnknownReason,
    ]
}

fn reviews() -> Vec<Review> {
    let verdicts = [
        Verdict::Waiting,
        Verdict::Approved,
        Verdict::ChangesRequested,
        Verdict::Commented,
        Verdict::Dismissed,
    ];
    let review = |verdict| Review {
        person: alex(),
        is_team: false,
        verdict,
        asked: Some(at(2)),
        commit: Some(sha()),
        ai: Some(AiReview {
            effort: Some("balanced".into()),
            first_line: "Read 3 of 3 files.".into(),
        }),
    };
    verdicts.map(review).into()
}

/// GitHub doesn't tell when a team was asked.
fn team_review() -> Review {
    Review {
        person: Person {
            id: "T_1".into(),
            name: "payments".into(),
        },
        is_team: true,
        verdict: Verdict::Waiting,
        asked: None,
        commit: None,
        ai: None,
    }
}

fn remark() -> RemarkHead {
    RemarkHead {
        id: RemarkId("IC_1".into()),
        author: alex(),
        from_ai: true,
        kind: RemarkKind::ChangesRequested,
        at: at(1),
        place: Some(place()),
        open: true,
        edited: None,
        thread: None,
    }
}

pub fn pr() -> Pr {
    Pr {
        id: pr_id(),
        url: "https://github.com/shop/pay/pull/12".into(),
        story: Some(key()),
        link: Link::Branch,
        also: vec![StoryKey("PAY-2".into())],
        title: "Add card form".into(),
        branch: "feat/card".into(),
        head: sha(),
        base: "main".into(),
        author: alex(),
        draft: true,
        state: PrState::Open,
        reviewers: reviews(),
        checks: checks(),
        clean: Cleanliness::NotClean {
            flaws: flaws(),
            gaps: gaps(),
        },
        merge: MergeState::Blocked {
            by: blocks(),
            gaps: gaps(),
        },
        remarks: Some(vec![remark()]),
        open_threads: Some(2),
        updated: at(3),
        resolved: Vec::new(),
        repeats: Vec::new(),
    }
}

/// Apart from `gaps`, since rows that were saved with those must stay as they are.
fn ai_review_gaps() -> Vec<Gap> {
    vec![
        Gap::AiReviewUnclear {
            who: "copilot".into(),
            says: "I was unable to review this pull request.".into(),
        },
        Gap::AiReviewOutdated("copilot".into()),
    ]
}

/// One with every link, state, cleanliness and merge state that `pr` leaves out.
pub fn prs() -> Vec<Pr> {
    let numbered = |number, change: fn(Pr) -> Pr| {
        let id = PrId { number, ..pr_id() };
        change(Pr { id, ..pr() })
    };
    vec![
        pr(),
        numbered(13, |pr| Pr {
            link: Link::Manual,
            state: PrState::Merged(at(8)),
            clean: Cleanliness::Clean(sha()),
            merge: MergeState::Ready,
            ..pr
        }),
        numbered(14, |pr| Pr {
            link: Link::Title,
            state: PrState::Closed(at(8)),
            clean: Cleanliness::Unknown(vec![Gap::NoCheckRan]),
            merge: MergeState::Unknown(vec![Gap::QueueUnknown]),
            ..pr
        }),
        numbered(15, |pr| Pr {
            link: Link::Guess,
            remarks: None,
            open_threads: None,
            reviewers: vec![team_review()],
            ..pr
        }),
        numbered(16, |pr| Pr {
            link: Link::None,
            story: None,
            ..pr
        }),
        numbered(17, |pr| Pr {
            clean: Cleanliness::Unknown(ai_review_gaps()),
            ..pr
        }),
        numbered(18, |pr| Pr {
            remarks: Some(vec![RemarkHead {
                edited: Some(at(2)),
                thread: Some(ThreadHead {
                    id: ThreadId("PRRT_1".into()),
                    is_resolved: true,
                }),
                ..remark()
            }]),
            resolved: vec![ResolvedThread {
                id: ThreadId("PRRT_1".into()),
                remarks: vec![RemarkId("IC_1".into())],
                is_shown: true,
            }],
            ..pr
        }),
    ]
}

pub fn review_draft() -> ReviewDraft {
    let remark = |side, from| LineRemark {
        path: "src/card.rs".into(),
        side,
        line: 3,
        from,
        id: Uuid::from_u128(u128::from(from.unwrap_or(0)) + 1),
        near: from.map(|_| Near {
            before: Some("if open {".into()),
            after: None,
            is_alone: true,
        }),
        written_at: from.map(|_| 2),
        code: "pay();".into(),
        body: "Why twice?".into(),
    };
    ReviewDraft {
        pr: pr_id(),
        head: sha(),
        verdict: Some(ReviewKind::RequestChanges),
        body: "Almost there.".into(),
        lines: vec![remark(Side::Old, None), remark(Side::New, Some(1))],
        lost: vec![remark(Side::New, None)],
        at: at(6),
    }
}

pub fn run() -> Run {
    let states = [
        RunState::Queued,
        RunState::Running,
        RunState::Passed,
        RunState::Failed,
        RunState::WaitingForApproval,
        RunState::Cancelled,
        RunState::Skipped,
        RunState::TimedOut,
        RunState::ActionRequired,
        RunState::StartupFailure,
        RunState::Neutral,
        RunState::Stale,
        RunState::Other,
    ];
    let job = |state| Job {
        id: 9,
        name: build(),
        state,
        seconds: Some(40),
        steps: vec![StepState {
            number: 1,
            name: "Run tests".into(),
            state,
        }],
    };
    Run {
        id: 7,
        attempt: 2,
        repo: "shop/pay".into(),
        workflow: "deploy".into(),
        series: "1".into(),
        branch: "main".into(),
        head: sha(),
        event: "push".into(),
        url: "https://github.com/shop/pay/actions/runs/7".into(),
        pr: Some(pr_id()),
        state: RunState::Failed,
        jobs: Some(states.map(job).into()),
        at: at(4),
    }
}

/// One with its jobs, and one of which only the run itself was read.
pub fn runs() -> Vec<Run> {
    let unread = Run {
        id: 8,
        jobs: None,
        ..run()
    };
    vec![run(), unread]
}
