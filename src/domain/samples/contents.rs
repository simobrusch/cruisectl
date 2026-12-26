//! What is only read while somebody looks at it, with every variant.

use super::{alex, at, place, pr_id, settling, sha, spent};
use crate::domain::work::{
    HowEnded, PastEnd, PastStep, SeenPlan, SeenTests, Step, TestsEnd, ToSettle, WorkId, WorkPage,
};
use crate::domain::*;
use uuid::Uuid;

/// Fails to compile when a variant is added. Then add it below.
const _: fn(Subject, Content, ChangeBody, ChangeKind) = |subject, content, body, change| {
    match subject {
        Subject::Changes(_)
        | Subject::Talk(_)
        | Subject::MergePlan(_)
        | Subject::NewPr { .. }
        | Subject::Failure { .. }
        | Subject::Log { .. }
        | Subject::Workflows { .. }
        | Subject::Inputs { .. }
        | Subject::Deployments { .. }
        | Subject::Work(_) => {}
    }
    match content {
        Content::Changes(_)
        | Content::Talk(_)
        | Content::MergePlan(_)
        | Content::NewPr(_)
        | Content::Failure(_)
        | Content::Log(_)
        | Content::Workflows(_)
        | Content::Inputs(_)
        | Content::Deployments(_)
        | Content::Work(_) => {}
    }
    match body {
        ChangeBody::Rows(_)
        | ChangeBody::OnlyRenamed
        | ChangeBody::TooLarge
        | ChangeBody::Binary
        | ChangeBody::NoPatch
        | ChangeBody::Unreadable => {}
    }
    match change {
        ChangeKind::Added
        | ChangeKind::Removed
        | ChangeKind::Modified
        | ChangeKind::Renamed
        | ChangeKind::Copied
        | ChangeKind::Other => {}
    }
};

const _: fn(RowKind, LineKind, NoLog, Source) = |row, line, no_log, source| {
    match row {
        RowKind::Same | RowKind::Added | RowKind::Removed | RowKind::NoNewline | RowKind::Cut => {}
    }
    match line {
        LineKind::Plain
        | LineKind::Group
        | LineKind::GroupEnd
        | LineKind::Command
        | LineKind::Debug
        | LineKind::Notice
        | LineKind::Warning
        | LineKind::Error
        | LineKind::Action
        | LineKind::Cut => {}
    }
    match no_log {
        NoLog::Gone | NoLog::StillRunning | NoLog::TooLarge | NoLog::Failed | NoLog::Refused(_) => {
        }
    }
    match source {
        Source::Annotation | Source::Log(_) => {}
    }
};

const _: fn(ThreadKind, Answered, MergeMethod, InputKind) = |thread, answered, method, input| {
    match thread {
        ThreadKind::Lines | ThreadKind::Conversation | ThreadKind::Review => {}
    }
    match answered {
        Answered::Resolved | Answered::Fixed { .. } | Answered::Rejected(_) | Answered::Seen => {}
    }
    match method {
        MergeMethod::Merge | MergeMethod::Squash | MergeMethod::Rebase => {}
    }
    match input {
        InputKind::Text
        | InputKind::Yes
        | InputKind::Number
        | InputKind::Choice(_)
        | InputKind::Environment => {}
    }
};

const REPO: &str = "shop/pay";

pub fn subjects() -> Vec<Subject> {
    let log = |step| Subject::Log {
        repo: REPO.into(),
        run: 7,
        job: 9,
        step,
    };
    vec![
        Subject::Changes(pr_id()),
        Subject::Talk(pr_id()),
        Subject::MergePlan(pr_id()),
        Subject::NewPr {
            repo: REPO.into(),
            branch: "feat/card".into(),
        },
        Subject::Failure {
            repo: REPO.into(),
            run: 7,
            attempt: 2,
        },
        log(None),
        log(Some(3)),
        Subject::Workflows { repo: REPO.into() },
        Subject::Inputs {
            repo: REPO.into(),
            workflow: 3,
            branch: "main".into(),
        },
        Subject::Deployments {
            repo: REPO.into(),
            run: 7,
        },
        Subject::Work(WorkId(Uuid::from_u128(1))),
    ]
}

pub fn contents() -> Vec<Content> {
    vec![
        Content::Changes(changes()),
        Content::Talk(talk()),
        Content::MergePlan(merge_plan()),
        Content::NewPr(NewPr {
            head: Some(sha()),
            base: "main".into(),
            title: "Add card form".into(),
            body: "## Why".into(),
            existing: Some(pr_id()),
        }),
        Content::Failure(failure()),
        Content::Log(log_lines()),
        Content::Workflows(Workflows {
            workflows: vec![Workflow {
                id: 3,
                name: "CI".into(),
                path: ".github/workflows/ci.yml".into(),
            }],
            is_cut: true,
        }),
        Content::Inputs(Inputs {
            inputs: Some(inputs()),
        }),
        Content::Deployments(Deployments {
            attempt: 2,
            head: sha(),
            title: "Add card form".into(),
            started_by: Some("lena".into()),
            is_mine: false,
            waiting: vec![Deployment {
                environment: 5,
                name: "production".into(),
                may_approve: Some(true),
                reviewers: vec!["Alex".into()],
                wait_minutes: 10,
            }],
        }),
    ]
    .into_iter()
    .chain(
        work_pages()
            .into_iter()
            .map(|page| Content::Work(Box::new(page))),
    )
    .collect()
}

/// One for each way in which tests can end. The first has every way in which a step can.
fn work_pages() -> Vec<WorkPage> {
    let _: fn(HowEnded, TestsEnd) = |how, tests| {
        match how {
            HowEnded::Done | HowEnded::Found(_) | HowEnded::Failed(_) | HowEnded::Unknown => {}
        }
        match tests {
            TestsEnd::NotRun
            | TestsEnd::Passed
            | TestsEnd::Code(_)
            | TestsEnd::Signal
            | TestsEnd::TimeUp => {}
        }
    };
    let ends = [
        None,
        Some(HowEnded::Done),
        Some(HowEnded::Found("the tests failed".into())),
        Some(HowEnded::Failed("The disk is full".into())),
        Some(HowEnded::Unknown),
    ];
    let steps = ends.into_iter().zip(1..).map(|(how, number)| PastStep {
        id: Uuid::from_u128(number),
        step: Step::Test,
        began: at(1),
        end: how.map(|how| PastEnd {
            at: at(2),
            how,
            spent: Some(spent()),
        }),
    });
    let tests = |how| SeenTests {
        command: Some("just test".into()),
        how,
        output: "1 failed".into(),
        blocked: vec!["example.com".into()],
        is_memory_open: true,
        at: at(2),
    };
    let first = WorkPage {
        title: Some("Pay by card".into()),
        story_changed: Some(at(3)),
        steps: steps.collect(),
        earlier: 2,
        to_settle: None,
        plan: Some(SeenPlan {
            text: "1. Add a form".into(),
            at: at(1),
            is_old: true,
        }),
        tests: Some(tests(TestsEnd::Code(1))),
        folder: Some("/home/alex/work/feat-pay-1".into()),
        is_folder_unread: true,
        unread: vec!["Something is missing.".into()],
    };
    let others = [
        TestsEnd::NotRun,
        TestsEnd::Passed,
        TestsEnd::Signal,
        TestsEnd::TimeUp,
    ];
    let others = others.map(|how| WorkPage {
        tests: Some(tests(how)),
        ..WorkPage::default()
    });
    let asking = settling::to_settle().into_iter().map(|what| WorkPage {
        to_settle: Some(ToSettle { since: at(3), what }),
        ..WorkPage::default()
    });
    [first].into_iter().chain(others).chain(asking).collect()
}

fn rows() -> Vec<Row> {
    let kinds = [
        RowKind::Same,
        RowKind::Added,
        RowKind::Removed,
        RowKind::NoNewline,
        RowKind::Cut,
    ];
    let row = |kind| Row {
        kind,
        old: Some(2),
        new: Some(3),
        text: "let card = 1;".into(),
    };
    kinds.map(row).into()
}

fn changes() -> Changes {
    let hunk = Hunk {
        header: "@@ -2,3 +3,3 @@".into(),
        lines: rows(),
    };
    let files = [
        (ChangeKind::Modified, ChangeBody::Rows(vec![hunk])),
        (ChangeKind::Renamed, ChangeBody::OnlyRenamed),
        (ChangeKind::Added, ChangeBody::TooLarge),
        (ChangeKind::Removed, ChangeBody::Binary),
        (ChangeKind::Copied, ChangeBody::NoPatch),
        (ChangeKind::Other, ChangeBody::Unreadable),
    ];
    let file = |(kind, body)| FileChange {
        path: "src/card.rs".into(),
        old_path: Some("src/form.rs".into()),
        kind,
        added: 1,
        removed: 1,
        body,
    };
    Changes {
        head: sha(),
        files: files.map(file).into(),
        is_cut: true,
    }
}

fn talk() -> Talk {
    let answers = [
        None,
        Some(Answered::Resolved),
        Some(Answered::Fixed {
            commit: sha(),
            in_branch: Some(true),
        }),
        Some(Answered::Rejected("It is on purpose.".into())),
        Some(Answered::Seen),
    ];
    let remarks = answers.map(|answer| Remark {
        id: RemarkId("IC_1".into()),
        author: alex(),
        from_ai: true,
        kind: RemarkKind::Thread,
        at: at(1),
        text: "Why twice?".into(),
        answer,
        open: true,
        edited: Some(at(2)),
        is_cut: true,
    });
    let kinds = [
        ThreadKind::Lines,
        ThreadKind::Conversation,
        ThreadKind::Review,
    ];
    let thread = |kind| Thread {
        id: ThreadId("PRRT_1".into()),
        kind,
        place: Some(place()),
        lines: rows(),
        about: Some((1, 2)),
        is_resolved: true,
        is_outdated: true,
        can: ThreadRights {
            reply: true,
            resolve: true,
            reopen: true,
        },
        remarks: remarks.to_vec(),
    };
    Talk {
        threads: kinds.map(thread).into(),
        has_pending_review: true,
        is_cut: true,
        is_refused: true,
    }
}

fn merge_plan() -> MergePlan {
    let methods = [MergeMethod::Merge, MergeMethod::Squash, MergeMethod::Rebase];
    let way = |method| MergeWay {
        method,
        title: "Add card form (#12)".into(),
        body: "Closes PAY-1".into(),
    };
    MergePlan {
        head: sha(),
        base: "main".into(),
        merge: MergeState::Ready,
        clean: Cleanliness::Clean(sha()),
        remarks: Some(Vec::new()),
        ways: methods.map(way).into(),
        has_queue: true,
        is_stacked: true,
        deletes_branch: true,
    }
}

fn log_lines() -> Log {
    let kinds = [
        LineKind::Plain,
        LineKind::Group,
        LineKind::GroupEnd,
        LineKind::Command,
        LineKind::Debug,
        LineKind::Notice,
        LineKind::Warning,
        LineKind::Error,
        LineKind::Action,
        LineKind::Cut,
    ];
    let line = |kind| LogLine {
        at: Some(at(4)),
        kind,
        text: "test failed".into(),
    };
    Log {
        lines: kinds.map(line).into(),
        before: Some(120),
        missing: None,
    }
}

fn failure() -> Failure {
    let job = |from, log| FailedJob {
        id: 9,
        name: "build".into(),
        step: Some(FailedStep {
            number: 4,
            name: "Run tests".into(),
        }),
        finding: Some(Finding {
            text: vec!["test failed".into()],
            place: Some(place()),
            from,
            is_sure: true,
        }),
        lacks_notes: true,
        log,
    };
    let reasons = [
        NoLog::Gone,
        NoLog::StillRunning,
        NoLog::TooLarge,
        NoLog::Failed,
        NoLog::Refused("No.".into()),
    ];
    let without_log = reasons.map(|reason| {
        let missing = Some(reason);
        let log = Log {
            missing,
            ..Log::default()
        };
        job(Source::Annotation, log)
    });
    let jobs = [job(Source::Log(3), log_lines())];
    Failure {
        jobs: jobs.into_iter().chain(without_log).collect(),
        is_workflow_broken: true,
        is_running: true,
        missing: Some(NoJobs::Failed),
    }
}

fn inputs() -> Vec<Input> {
    let given = || Given {
        raw: "staging".into(),
        shown: "staging".into(),
    };
    let kinds = [
        InputKind::Text,
        InputKind::Yes,
        InputKind::Number,
        InputKind::Choice(vec![given()]),
        InputKind::Environment,
    ];
    let input = |kind| Input {
        name: "target".into(),
        about: "Where it goes".into(),
        kind,
        required: true,
        default: Some(given()),
    };
    kinds.map(input).into()
}
