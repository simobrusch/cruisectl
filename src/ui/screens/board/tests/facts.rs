//! What a card says about its person, pull requests and agent.

use jiff::SignedDuration;

use super::support::*;
use crate::domain::{
    Cleanliness, Flaw, Gap, Pr, PrId, PrState, RemarkId, Review, Run, RunState, SessionState, Sha,
    Snapshot, Story, Verdict, Why,
};

#[test]
fn what_needs_attention_never_disappears() {
    let card = |name, commenter| alone(alarming_sprint(name, commenter), "PAY-148", 100);

    assert_eq!(
        card("Maximilian Weber", "Jonas"),
        "PAY-148 #90 2 pts / Fix date parsing / Maxi… · checks failed / Jonas commented / copilot works"
    );
    // Without room for all of it, the agent gives way.
    assert_eq!(
        card("Maximilian Weber", "Konstantin Baumgartner"),
        "PAY-148 #90 2 pts / Fix date parsing / Maxi… · checks failed / Konstantin / Baumgartner commented"
    );
}

/// The demo with one waiting deployment, changed as given.
fn with_deployment(change: impl Fn(Run) -> Run) -> Snapshot {
    let snapshot = demo_sprint();
    let runs = snapshot.runs.iter().cloned();
    let waiting = runs.filter(|run| run.state == RunState::WaitingForApproval);
    Snapshot {
        runs: waiting.map(change).collect(),
        ..snapshot
    }
}

#[test]
fn a_waiting_deployment_shows_on_the_card_of_its_pr() {
    let pr = demo_sprint().prs[1].clone();
    let by_pr = with_deployment(|run| Run {
        pr: Some(pr.id.clone()),
        ..run
    });
    let by_branch = with_deployment(|run| Run {
        branch: pr.branch.clone(),
        ..run
    });

    for snapshot in [by_pr, by_branch] {
        let card = alone(snapshot.clone(), "PAY-139", 160);
        assert!(card.contains("deployment waits"), "{card}");
        assert!(card.contains("Jonas commented"), "{card}");
        let other = alone(snapshot, "PAY-133", 160);
        assert!(!other.contains("deployment"), "{other}");
    }
}

#[test]
fn a_reviewer_of_two_prs_is_named_once() {
    let snapshot = demo_sprint();
    let first = snapshot.prs[0].clone();
    let second = Pr {
        id: PrId {
            number: 99,
            ..first.id.clone()
        },
        ..first
    };
    let prs = [snapshot.prs.clone(), vec![second]].concat();

    let card = alone(Snapshot { prs, ..snapshot }, "PAY-133", 160);
    assert!(
        card.ends_with(
            "Alex · waits too long: 5d / not proven: required checks missing / waiting for Lena"
        ),
        "{card}"
    );
}

#[test]
fn a_colleagues_card_names_the_reviewers() {
    let snapshot = demo_sprint();
    let reviewers = ["Priya", "Jonas"].map(|name| Review {
        person: person(name),
        is_team: false,
        verdict: Verdict::Waiting,
        asked: Some(now()),
        commit: None,
        ai: None,
    });
    let prs = snapshot.prs.iter().cloned().map(|pr| Pr {
        reviewers: reviewers.to_vec(),
        ..pr
    });
    let snapshot = Snapshot {
        prs: prs.collect(),
        ..snapshot
    };

    assert_eq!(
        alone(snapshot, "PAY-129", 160),
        "PAY-129 #91 3 pts / Token refresh / Lena · waiting for Priya, Jonas / not proven: required checks missing"
    );
}

/// The demo with other runs of PR #90, all of the workflow CI. Its checks would tell
/// about the run that it had.
fn with_runs(states: &[RunState]) -> Snapshot {
    let snapshot = demo_sprint();
    let failed = snapshot.runs[0].clone();
    let runs = (1..).zip(states).map(|(age, state)| Run {
        id: age,
        state: *state,
        // Those of the copied run have failed.
        jobs: None,
        at: now() + SignedDuration::from_mins(i64::try_from(age).expect("a small number")),
        ..failed.clone()
    });
    let prs = snapshot.prs.iter().cloned().map(|pr| Pr {
        checks: Vec::new(),
        clean: Cleanliness::Unknown(vec![Gap::NotReadYet]),
        ..pr
    });
    Snapshot {
        prs: prs.collect(),
        runs: runs.collect(),
        ..snapshot
    }
}

#[test]
fn failed_checks_count_until_the_workflow_passes() {
    use RunState::{Failed, Passed, Running};
    for (states, failing) in [
        (&[Failed][..], true),
        (&[Passed, Failed], true),
        (&[Failed, Running], true),
        (&[Failed, Passed], false),
        (&[Running], false),
    ] {
        let card = alone(with_runs(states), "PAY-148", 160);
        assert_eq!(
            card.contains("checks failed"),
            failing,
            "{states:?}: {card}"
        );
    }
}

#[test]
fn a_merged_pr_says_nothing() {
    let snapshot = demo_sprint();
    let prs = snapshot.prs.iter().cloned();
    let snapshot = Snapshot {
        prs: prs
            .map(|pr| Pr {
                state: PrState::Merged(now()),
                ..pr
            })
            .collect(),
        sessions: Vec::new(),
        ..snapshot
    };

    assert_eq!(
        alone(snapshot, "PAY-148", 160),
        "PAY-148 2 pts / Fix date parsing / Alex"
    );
}

#[test]
fn only_the_newest_session_counts() {
    let snapshot = demo_sprint();
    let newer = crate::domain::Session {
        state: SessionState::Waiting(Why::asks("Which one?")),
        since: now(),
        ..snapshot.sessions[0].clone()
    };
    let sessions = [vec![newer], snapshot.sessions.clone()].concat();

    let card = alone(
        Snapshot {
            sessions,
            ..snapshot
        },
        "PAY-151",
        160,
    );
    assert_eq!(card, "PAY-151 3 pts / Add rate limit / Alex · agent asks");
}

#[test]
fn nothing_else_is_on_the_lines_of_a_wrapped_reason() {
    let snapshot = alarming_sprint("Maximilian Weber", "Jo Baumgartner-Meyering");
    let deployment = Run {
        id: 99,
        workflow: "Deploy".into(),
        state: RunState::WaitingForApproval,
        // Newer than the comment, so it comes after it.
        at: now() + SignedDuration::from_mins(1),
        ..snapshot.runs[0].clone()
    };
    let runs = [snapshot.runs.clone(), vec![deployment]].concat();

    assert_eq!(
        alone(Snapshot { runs, ..snapshot }, "PAY-148", 100),
        "PAY-148 #90 2 pts / Fix date parsing / Maxi… · checks failed / Jo / Baumgartner-Meyering / commented / deployment waits"
    );
}

#[test]
fn a_shortened_name_stays_a_name() {
    let card = |snapshot| alone(snapshot, "PAY-148", 100);
    let nobody = with(alarming_sprint("Alex", "Jonas"), "PAY-148", |story| Story {
        assignee: None,
        ..story
    });

    assert_eq!(
        card(nobody),
        "PAY-148 #90 2 pts / Fix date parsing / Unassigned / Jonas commented / checks failed"
    );
    assert_eq!(
        card(alarming_sprint("Weber, Maximilian", "Jonas")),
        "PAY-148 #90 2 pts / Fix date parsing / Weber · checks failed / Jonas commented / copilot works"
    );
}

#[test]
fn a_newer_run_on_another_branch_does_not_clear_a_failure() {
    let snapshot = with_runs(&[RunState::Failed, RunState::Passed]);
    let elsewhere = |run: Run| Run {
        branch: "another-branch".into(),
        ..run
    };
    let runs = vec![
        snapshot.runs[0].clone(),
        elsewhere(snapshot.runs[1].clone()),
    ];

    let card = alone(Snapshot { runs, ..snapshot }, "PAY-148", 160);
    assert!(card.contains("checks failed"), "{card}");
}

/// The card of PAY-133 with one open pull request for each answer.
fn with_answers(answers: &[Cleanliness]) -> String {
    let snapshot = demo_sprint();
    let one = snapshot.prs.iter().find(|pr| pr.id.number == 83);
    let one = one.expect("#83");
    let prs = (1..).zip(answers).map(|(number, clean)| Pr {
        id: PrId {
            number,
            ..one.id.clone()
        },
        clean: clean.clone(),
        reviewers: Vec::new(),
        ..one.clone()
    });
    let snapshot = Snapshot {
        prs: prs.collect(),
        ..snapshot
    };
    alone(snapshot, "PAY-133", 160)
}

#[test]
fn a_card_gives_the_worst_answer_of_its_prs() {
    let clean = || Cleanliness::Clean(Sha("c01".into()));
    let unknown = |gap| Cleanliness::Unknown(vec![gap]);
    let not_clean = |flaw| Cleanliness::NotClean {
        flaws: vec![flaw],
        gaps: Vec::new(),
    };
    let remark = || Flaw::OpenAiRemark(RemarkId("r1".into()));
    for (answers, text) in [
        (vec![clean(), clean()], "clean"),
        (
            vec![clean(), unknown(Gap::NoCheckRan)],
            "not proven: no check ran",
        ),
        (
            vec![unknown(Gap::NoCheckRan), unknown(Gap::NotReadYet)],
            "not proven: not read yet",
        ),
        (
            vec![unknown(Gap::NotReadYet), not_clean(remark()), clean()],
            "not clean: AI comments open",
        ),
        (
            vec![not_clean(remark()), not_clean(Flaw::Conflict)],
            "not clean: conflicts",
        ),
    ] {
        let card = with_answers(&answers);
        assert!(card.ends_with(&format!("Alex · {text}")), "{text}: {card}");
    }
}

/// A run can tell about a failure before the pull request does.
#[test]
fn failed_checks_are_named_beside_another_answer() {
    let failed = with_runs(&[RunState::Failed]);
    let card = alone(failed, "PAY-148", 160);
    assert!(
        card.contains("not proven: not read yet / checks failed"),
        "{card}"
    );
}

/// My work says it with the same word.
#[test]
fn conflicts_are_named_once() {
    let snapshot = demo_sprint();
    let prs = snapshot.prs.iter().cloned().map(|pr| Pr {
        clean: Cleanliness::NotClean {
            flaws: vec![Flaw::Conflict],
            gaps: Vec::new(),
        },
        reviewers: Vec::new(),
        ..pr
    });
    let snapshot = Snapshot {
        prs: prs.collect(),
        sessions: Vec::new(),
        ..snapshot
    };
    assert_eq!(
        alone(snapshot, "PAY-133", 160),
        "PAY-133 #83 5 pts / Audit log endpoint / Alex · not clean: conflicts"
    );
}
