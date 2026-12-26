//! What GitHub has in the demo.

use super::*;
use crate::domain::{
    ChangeBody, Cleanliness, Content, Flaw, Gap, MergeBlock, MergeState, Pr, PrId, RowKind,
    RunState, Subject, is_mergeable,
};
use crate::ports::PortError;

const REPO: &str = "shop/billing-api";

async fn look(ports: &Ports, at: &Subject) -> Content {
    let content = ports.github.look(at).await;
    content.unwrap_or_else(|error| panic!("{at:?}: {error}"))
}

#[tokio::test]
async fn the_demo_has_each_pull_request_by_itself_too() {
    let ports = ports(now());
    for pr in github(&ports).await.prs {
        assert_eq!(ports.github.pr(&pr.id).await, Ok(Some(pr)));
    }
    let unknown = PrId {
        repo: REPO.into(),
        number: 9999,
    };
    assert_eq!(ports.github.pr(&unknown).await, Ok(None));
}

/// The old and new line counts that the `@@ -a,b +c,d @@` header announces.
fn announced(header: &str) -> Vec<usize> {
    let ranges = header.split(' ').skip(1).take(2);
    ranges
        .map(|range| {
            let count = range.split_once(',').map_or("1", |(_, count)| count);
            count.parse().expect("a line count")
        })
        .collect()
}

#[tokio::test]
async fn demo_diffs_add_up() {
    let ports = ports(now());
    for pr in github(&ports).await.prs {
        let Content::Changes(changes) = look(&ports, &Subject::Changes(pr.id)).await else {
            panic!("other content");
        };
        assert_eq!(changes.head, pr.head);
        for file in changes.files {
            let hunks = match file.body {
                ChangeBody::Rows(hunks) => hunks,
                ChangeBody::OnlyRenamed if (file.added, file.removed) == (0, 0) => continue,
                ChangeBody::TooLarge if file.added > 0 => continue,
                other => panic!("{}: {other:?}", file.path),
            };
            let rows = || hunks.iter().flat_map(|hunk| &hunk.lines);
            let count = |kind| rows().filter(|row| row.kind == kind).count();
            let [same, added, removed] =
                [RowKind::Same, RowKind::Added, RowKind::Removed].map(count);
            let header = announced(&hunks[0].header);
            assert_eq!(header, [same + removed, same + added], "{}", file.path);
            assert_eq!(file.added as usize, added, "{}", file.path);
            assert_eq!(file.removed as usize, removed, "{}", file.path);
        }
    }
}

#[tokio::test]
async fn some_files_come_without_lines() {
    let ports = ports(now());
    let at = Subject::Changes(PrId {
        repo: REPO.into(),
        number: 83,
    });
    let Content::Changes(changes) = look(&ports, &at).await else {
        panic!("other content");
    };

    let has = |body: &ChangeBody| changes.files.iter().any(|file| file.body == *body);
    assert!(has(&ChangeBody::OnlyRenamed));
    assert!(has(&ChangeBody::TooLarge));
}

#[tokio::test]
async fn every_case_has_a_pull_request() {
    let prs = github(&ports(now())).await.prs;
    let pr = |number| -> &Pr {
        let mut prs = prs.iter();
        prs.find(|pr| pr.id.number == number).expect("a known one")
    };

    assert_eq!(pr(88).clean, Cleanliness::Clean(pr(88).head.clone()));
    let Cleanliness::NotClean { flaws, .. } = &pr(90).clean else {
        panic!("{:?}", pr(90).clean);
    };
    assert!(flaws.contains(&Flaw::CheckFailed("unit tests".into())));
    let Cleanliness::Unknown(gaps) = &pr(85).clean else {
        panic!("{:?}", pr(85).clean);
    };
    assert!(gaps.contains(&Gap::StillRunning("unit tests".into())));
    let MergeState::Blocked { by, .. } = &pr(83).merge else {
        panic!("{:?}", pr(83).merge);
    };
    assert!(by.contains(&MergeBlock::ReviewMissing), "{by:?}");
    assert!(!prs.iter().any(is_mergeable));
}

#[tokio::test]
async fn the_demo_answers_every_question() {
    let ports = ports(now());
    let data = github(&ports).await;
    let repo = || REPO.to_string();
    let of_pr = |pr: &Pr| {
        let id = || pr.id.clone();
        [
            Subject::Changes(id()),
            Subject::Talk(id()),
            Subject::MergePlan(id()),
        ]
    };
    let of_runs = data.runs.iter().map(|run| Subject::Failure {
        repo: run.repo.clone(),
        run: run.id,
        attempt: run.attempt,
    });
    let logs = data.runs.iter().flat_map(|run| {
        let log = |job: &crate::domain::Job| Subject::Log {
            repo: run.repo.clone(),
            run: run.id,
            job: job.id,
            step: None,
        };
        run.known_jobs().iter().map(log)
    });
    let others = [
        Subject::NewPr {
            repo: repo(),
            branch: "PAY-151-rate-limit".into(),
        },
        Subject::Workflows { repo: repo() },
        Subject::Deployments {
            repo: repo(),
            run: 3,
        },
    ];
    let prs = data.prs.iter().flat_map(of_pr);
    for at in prs.chain(of_runs).chain(logs).chain(others) {
        look(&ports, &at).await;
    }

    for repo in data.repos {
        let at = Subject::Workflows {
            repo: repo.id.clone(),
        };
        let Content::Workflows(known) = look(&ports, &at).await else {
            panic!("other content");
        };
        assert!(!known.workflows.is_empty(), "{}", repo.id);
        for workflow in known.workflows {
            let at = Subject::Inputs {
                repo: repo.id.clone(),
                workflow: workflow.id,
                branch: "main".into(),
            };
            let Content::Inputs(inputs) = look(&ports, &at).await else {
                panic!("other content");
            };
            assert!(inputs.inputs.is_some(), "{}", workflow.name);
        }
    }
}

#[tokio::test]
async fn failed_runs_have_a_log_and_the_waiting_one_a_deployment() {
    let ports = ports(now());
    for run in github(&ports).await.runs {
        let at = Subject::Failure {
            repo: run.repo.clone(),
            run: run.id,
            attempt: run.attempt,
        };
        let Content::Failure(failure) = look(&ports, &at).await else {
            panic!("other content");
        };
        let has_log = failure.jobs.iter().any(|job| !job.log.lines.is_empty());
        assert_eq!(has_log, run.state.has_failed(), "{}", run.id);

        let at = Subject::Deployments {
            repo: run.repo.clone(),
            run: run.id,
        };
        let Content::Deployments(deployments) = look(&ports, &at).await else {
            panic!("other content");
        };
        let is_waiting = run.state == RunState::WaitingForApproval;
        assert_eq!(!deployments.waiting.is_empty(), is_waiting, "{}", run.id);
    }
}

#[tokio::test]
async fn what_the_demo_does_not_have_is_refused() {
    let github = ports(now()).github;
    let elsewhere = PrId {
        repo: "shop/pay".into(),
        number: 88,
    };
    let ours = || REPO.to_string();
    let log = |repo, job, step| Subject::Log {
        repo,
        run: 1,
        job,
        step,
    };
    let failure = |repo, attempt| Subject::Failure {
        repo,
        run: 1,
        attempt,
    };
    for at in [
        Subject::Changes(elsewhere.clone()),
        Subject::Talk(elsewhere),
        failure(ours(), 9),
        failure("shop/pay".into(), 1),
        log(ours(), 1, None),
        log(ours(), 103, Some(9)),
        log("shop/pay".into(), 103, None),
        Subject::Deployments {
            repo: "shop/pay".into(),
            run: 3,
        },
        Subject::Workflows {
            repo: "shop/pay".into(),
        },
    ] {
        let answer = github.look(&at).await;
        assert!(matches!(answer, Err(PortError::Refused(_))), "{answer:?}");
    }
}
