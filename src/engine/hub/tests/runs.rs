//! What a run keeps from older answers, and which pull request it belongs to.

use super::*;
use crate::domain::{Job, Sha};
use crate::ports::RunId;

/// What the hub has after an answer with these runs.
fn after(hub: &mut Hub, prs: Vec<Pr>, runs: Vec<Run>) -> Vec<Run> {
    let answer = GitHubData {
        prs,
        runs,
        ..data(&[&repo_id()], 1)
    };
    sync(hub, fetched(answer, Vec::new()), 9);
    hub.data.runs.clone()
}

fn with_jobs(run: Run) -> Run {
    let job = Job {
        id: 100,
        name: "build".into(),
        state: RunState::Failed,
        seconds: None,
        steps: Vec::new(),
    };
    Run {
        jobs: Some(vec![job]),
        ..run
    }
}

#[test]
fn jobs_stay_as_long_as_the_run_is_the_same() {
    let old = with_jobs(run(1, RunState::Failed));
    let same = run(1, RunState::Failed);
    let ended = run(1, RunState::Passed);
    let again = Run {
        attempt: 2,
        ..same.clone()
    };
    for (new, stay) in [(same, true), (ended, false), (again, false)] {
        let mut hub = Hub::of_saved(GitHubData {
            runs: vec![old.clone()],
            ..GitHubData::default()
        });
        let runs = after(&mut hub, Vec::new(), vec![new.clone()]);
        let expected = if stay { old.clone() } else { new };
        assert_eq!(runs, [expected]);
    }

    let mut hub = Hub::of_saved(GitHubData {
        runs: vec![old],
        ..GitHubData::default()
    });
    let read = Run {
        jobs: Some(Vec::new()),
        ..run(1, RunState::Failed)
    };
    assert_eq!(after(&mut hub, Vec::new(), vec![read.clone()]), [read]);
}

fn of_pr(id: u64, pr: &Pr) -> Run {
    Run {
        branch: pr.branch.clone(),
        head: pr.head.clone(),
        ..run(id, RunState::Passed)
    }
}

#[test]
fn a_run_belongs_to_the_pr_with_its_branch_and_commit() {
    let ours = pr(1);
    let same = of_pr(1, &ours);
    let fork = Run {
        branch: format!("octocat:{}", ours.branch),
        ..same.clone()
    };
    let other_commit = Run {
        head: Sha("other".into()),
        ..same.clone()
    };
    let other_branch = Run {
        branch: "main".into(),
        ..same.clone()
    };
    for (run, belongs) in [
        (same, true),
        (fork, false),
        (other_commit, false),
        (other_branch, false),
    ] {
        let runs = after(&mut Hub::default(), vec![ours.clone()], vec![run]);
        assert_eq!(runs[0].pr, belongs.then(|| pr_id(1)), "{:?}", runs[0]);
    }
}

/// The pull request was only found after the run had left the list.
#[test]
fn a_run_from_before_still_finds_its_pr() {
    let ours = pr(1);
    let mut hub = Hub::of_saved(GitHubData {
        runs: vec![of_pr(1, &ours)],
        ..data(&[&repo_id()], 1)
    });
    let new = GitHubData {
        prs: vec![ours],
        ..data(&[&repo_id()], 2)
    };
    let cut = GitHubFetched {
        cut: vec![GitHubPart::Runs(repo_id())],
        ..fetched(new, Vec::new())
    };
    sync(&mut hub, cut, 9);

    let kept = hub.data.runs.iter().find(|run| run.id == 1);
    assert_eq!(kept.expect("the run").pr, Some(pr_id(1)));
}

#[test]
fn a_run_of_another_repo_is_not_of_our_pr() {
    let elsewhere = Run {
        repo: "shop/web".into(),
        ..of_pr(1, &pr(1))
    };
    let answer = GitHubData {
        prs: vec![pr(1)],
        runs: vec![elsewhere],
        ..data(&[&repo_id(), "shop/web"], 1)
    };
    let mut hub = Hub::default();
    sync(&mut hub, fetched(answer, Vec::new()), 9);

    assert_eq!(hub.data.runs[0].pr, None);
}

#[test]
fn a_run_stays_with_its_pr_after_the_next_push() {
    let mut hub = Hub::default();
    let run = of_pr(1, &pr(1));
    after(&mut hub, vec![pr(1)], vec![run.clone()]);

    let pushed = Pr {
        head: Sha("newer".into()),
        ..pr(1)
    };
    let runs = after(&mut hub, vec![pushed], vec![run]);

    assert_eq!(runs[0].pr, Some(pr_id(1)));
}

#[test]
fn of_several_prs_only_a_clear_one_counts() {
    let twin = |number, state| Pr {
        id: pr_id(number),
        state,
        ..pr(1)
    };
    let run = of_pr(1, &pr(1));
    let closed = twin(2, PrState::Closed(at(5)));
    let runs = after(
        &mut Hub::default(),
        vec![closed.clone(), pr(1)],
        vec![run.clone()],
    );
    assert_eq!(runs[0].pr, Some(pr_id(1)), "the open one");

    let runs = after(&mut Hub::default(), vec![closed], vec![run.clone()]);
    assert_eq!(runs[0].pr, Some(pr_id(2)));

    // Such as the same branch for two others. The run is about both.
    let open = twin(3, PrState::Open);
    let runs = after(&mut Hub::default(), vec![pr(1), open], vec![run]);
    assert_eq!(runs[0].pr, None);
}

/// The list doesn't reach down to it, and only its repo tells where to ask.
#[test]
fn the_run_on_the_screen_is_asked_for_by_name() {
    let mut hub = Hub::of_saved(GitHubData {
        runs: vec![run(1, RunState::Passed)],
        ..GitHubData::default()
    });
    let client = Uuid::from_u128(1);
    assert_eq!(hub.next_ask(at(0)).runs, []);

    hub.show(client, Some(ItemRef::Run(1)));
    let name = RunId {
        repo: repo_id(),
        id: 1,
    };
    assert_eq!(hub.next_ask(at(0)).runs, std::slice::from_ref(&name));
    hub.read_again(GitHubItem::Run(name.clone()));
    assert_eq!(hub.next_ask(at(0)).runs, [name], "once is enough");

    hub.show(client, Some(ItemRef::Run(2)));
    let asked = hub.next_ask(at(0)).runs;
    assert!(asked.iter().all(|run| run.id != 2), "nobody knows its repo");
}
