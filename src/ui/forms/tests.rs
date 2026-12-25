use super::probe::pr;
use super::*;
use crate::domain::fixtures::{self, key, run, snapshot};
use crate::domain::{Check, Need, Pr};

const RUN: u64 = 7;

fn at(tab: Tab) -> Place {
    Place {
        item: Some(ItemRef::Pr(pr())),
        tab: Some(tab),
        pr: Some(pr()),
        run: None,
    }
}

fn on_run(tab: Option<Tab>, state: RunState) -> (Place, Snapshot) {
    let place = Place {
        tab,
        run: Some(RUN),
        ..at(Tab::Checks)
    };
    let data = Snapshot {
        runs: vec![run(RUN, state)],
        ..snapshot()
    };
    (place, data)
}

#[test]
fn a_key_belongs_to_the_tab_where_it_is_pressed() {
    let text = |wish| Some(Wanted::Text(pr(), wish));
    let review = |wish| Some(Wanted::Review(pr(), wish));
    for (cmd, tab, expected) in [
        (Cmd::Comment, Tab::Review, text(text::Wish::Reply)),
        (Cmd::Approve, Tab::Review, text(text::Wish::Agree)),
        (Cmd::Stop, Tab::Review, text(text::Wish::Reject)),
        (Cmd::Comment, Tab::Changes, review(review::Wish::Note)),
        (Cmd::Approve, Tab::Changes, review(review::Wish::Approve)),
        (
            Cmd::Stop,
            Tab::Overview,
            review(review::Wish::RequestChanges),
        ),
        (
            Cmd::SendToTeam,
            Tab::Overview,
            review(review::Wish::SendToTeam),
        ),
        (Cmd::Merge, Tab::Checks, Some(Wanted::Merge(pr()))),
        (Cmd::Link, Tab::Overview, Some(Wanted::Link(pr()))),
        (Cmd::Comment, Tab::Overview, None),
        (Cmd::Open, Tab::Changes, None),
        (Cmd::MoveDown, Tab::Review, None),
    ] {
        assert_eq!(
            wanted(cmd, &at(tab), &snapshot()),
            expected,
            "{cmd:?} {tab:?}"
        );
    }
}

#[test]
fn a_run_that_waits_is_approved_and_any_other_is_cancelled() {
    let checks = Some(Tab::Checks);
    let start = |wish| Some(Wanted::Start(wish));
    for (cmd, tab, state, expected) in [
        (
            Cmd::Approve,
            checks,
            RunState::WaitingForApproval,
            Some(Wanted::Deploy(RUN, true)),
        ),
        (
            Cmd::Stop,
            None,
            RunState::WaitingForApproval,
            Some(Wanted::Deploy(RUN, false)),
        ),
        (
            Cmd::Stop,
            None,
            RunState::Running,
            start(start::Wish::Cancel(RUN)),
        ),
        (
            Cmd::Rerun,
            checks,
            RunState::Failed,
            start(start::Wish::Again(RUN)),
        ),
        (
            Cmd::Open,
            checks,
            RunState::Failed,
            Some(Wanted::Failure(RUN)),
        ),
        (
            Cmd::Open,
            checks,
            RunState::Running,
            Some(Wanted::Failure(RUN)),
        ),
        (Cmd::Open, checks, RunState::Passed, None),
        // There it opens the run itself.
        (Cmd::Open, None, RunState::Failed, None),
    ] {
        let (place, data) = on_run(tab, state);
        assert_eq!(wanted(cmd, &place, &data), expected, "{cmd:?} {state:?}");
    }
}

/// Otherwise a key for a deployment would approve the code.
#[test]
fn a_deployment_that_waits_is_never_taken_for_the_code() {
    let mine = |id, state| Run {
        pr: Some(pr()),
        ..run(id, state)
    };
    let waits = |id| mine(id, RunState::WaitingForApproval);
    let shown = fixtures::pr(pr().number);
    let data = |runs: Vec<Run>| Snapshot {
        prs: vec![shown.clone()],
        runs,
        ..snapshot()
    };
    let in_list = || Place {
        tab: None,
        ..at(Tab::Overview)
    };
    for (cmd, approve) in [(Cmd::Approve, true), (Cmd::Stop, false)] {
        let is = |place: &Place, runs| wanted(cmd, place, &data(runs));
        for place in [in_list(), at(Tab::Overview), at(Tab::Checks)] {
            let one = vec![mine(8, RunState::Passed), waits(RUN)];
            assert_eq!(is(&place, one), Some(Wanted::Deploy(RUN, approve)));
            // GitHub doesn't always name the pull request, such as after a push.
            let on_branch = Run {
                branch: shown.branch.clone(),
                ..run(RUN, RunState::WaitingForApproval)
            };
            let found = is(&place, vec![on_branch]);
            assert_eq!(found, Some(Wanted::Deploy(RUN, approve)));
            let two = vec![waits(RUN), waits(8)];
            assert_eq!(is(&place, two), Some(Wanted::Nothing(CHOOSE_RUN)));
            // The one of somebody else says nothing about this pull request.
            let other = vec![run(RUN, RunState::WaitingForApproval)];
            assert!(matches!(is(&place, other), Some(Wanted::Review(..))));
        }
        // These are about the code, whatever waits.
        let changes = is(&at(Tab::Changes), vec![waits(RUN)]);
        assert!(matches!(changes, Some(Wanted::Review(..))), "{changes:?}");
        let review = is(&at(Tab::Review), vec![waits(RUN)]);
        assert!(matches!(review, Some(Wanted::Text(..))), "{review:?}");
    }
    // The cursor is on another run, so nobody knows what the user means.
    let on_other = Place {
        run: Some(8),
        ..at(Tab::Checks)
    };
    let both = data(vec![mine(8, RunState::Passed), waits(RUN)]);
    let is = wanted(Cmd::Approve, &on_other, &both);
    assert_eq!(is, Some(Wanted::Nothing(CHOOSE_RUN)));
}

#[test]
fn a_deployment_without_a_known_run_leads_to_github() {
    let mut data = snapshot();
    data.prs = vec![Pr {
        checks: vec![Check {
            name: "deploy".into(),
            workflow: None,
            workflow_id: None,
            event: None,
            pr: None,
            app: None,
            run: Some(RUN),
            attempt: None,
            state: CheckState::AwaitingApproval,
            need: Need::Optional,
            job: None,
            url: None,
            at: None,
        }],
        ..fixtures::pr(pr().number)
    }];
    for cmd in [Cmd::Approve, Cmd::Stop] {
        for tab in [None, Some(Tab::Overview), Some(Tab::Checks)] {
            let place = Place {
                tab,
                ..at(Tab::Overview)
            };
            let is = wanted(cmd, &place, &data);
            assert_eq!(is, Some(Wanted::Nothing(RUN_UNKNOWN)), "{cmd:?} {tab:?}");
        }
    }
    let said = open(&Wanted::Nothing(RUN_UNKNOWN), &data).map(|_| ());
    let expected = "A deployment waits, but its run isn't known here. Look at it on GitHub.";
    assert_eq!(said, Err(expected.into()));
}

#[test]
fn some_commands_need_no_pull_request() {
    let story = Place {
        item: Some(ItemRef::Story(key("PAY-1"))),
        ..Place::default()
    };
    let nowhere = Place::default();
    let is = |cmd, place: &Place| wanted(cmd, place, &snapshot());

    assert_eq!(
        is(Cmd::OpenPr, &story),
        Some(Wanted::Open(Some(key("PAY-1"))))
    );
    assert_eq!(is(Cmd::OpenPr, &nowhere), Some(Wanted::Open(None)));
    assert_eq!(
        is(Cmd::StartRun, &nowhere),
        Some(Wanted::Start(start::Wish::New(None)))
    );
    assert_eq!(is(Cmd::Merge, &story), None);
    assert_eq!(is(Cmd::Link, &nowhere), None);
}

/// Take a line out of here once its form is there.
#[test]
fn what_is_not_built_yet_says_so() {
    for wanted in [
        Wanted::Link(pr()),
        Wanted::Open(None),
        Wanted::Text(pr(), text::Wish::Reply),
        Wanted::Review(pr(), review::Wish::Approve),
        Wanted::Merge(pr()),
    ] {
        let opened = open(&wanted, &snapshot()).map(|_| ());
        assert_eq!(opened, Err(NOT_YET.into()), "{wanted:?}");
    }
}
