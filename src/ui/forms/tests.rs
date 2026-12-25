use super::probe::pr;
use super::*;
use crate::domain::fixtures::{self, key, run, snapshot};
use crate::domain::{Check, Need, Pr, Sha};

const RUN: u64 = 7;

fn at(tab: Tab) -> Place {
    Place {
        item: Some(ItemRef::Pr(pr())),
        tab: Some(tab),
        pr: Some(pr()),
        run: None,
        seen: None,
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
    let review = |wish| Some(Wanted::Review(pr(), wish, None));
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
        (Cmd::Merge, Tab::Checks, Some(Wanted::Merge(pr(), None))),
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
    let shown = fixtures::pr(pr().number);
    let mine = |id, state| Run {
        pr: Some(pr()),
        head: shown.head.clone(),
        ..run(id, state)
    };
    let waits = |id| mine(id, RunState::WaitingForApproval);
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
                pr: None,
                ..waits(RUN)
            };
            let found = is(&place, vec![on_branch.clone()]);
            assert_eq!(found, Some(Wanted::Deploy(RUN, approve)));
            // Of another commit, and the page may say nothing about it: an older one, or a
            // later one on the branch of a merged pull request.
            let elsewhere = |run| Run {
                head: Sha("ffff".into()),
                ..run
            };
            for other in [elsewhere(waits(RUN)), elsewhere(on_branch)] {
                let goes_on = mine(8, RunState::Running);
                let found = is(&place, vec![other, goes_on]);
                assert_eq!(found, Some(Wanted::Nothing(CHOOSE_RUN)));
            }
            let two = vec![waits(RUN), waits(8)];
            assert_eq!(is(&place, two), Some(Wanted::Nothing(CHOOSE_RUN)));
            // The one of somebody else says nothing about this pull request.
            let other = vec![run(RUN, RunState::WaitingForApproval)];
            let found = is(&place, other);
            if place.tab == Some(Tab::Checks) {
                assert_eq!(found, Some(Wanted::Nothing(NO_DEPLOYMENT)));
            } else {
                assert!(matches!(found, Some(Wanted::Review(..))), "{found:?}");
            }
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

/// Who has the cursor on a run or its checks doesn't mean the code, also if the run went on
/// a moment ago.
#[test]
fn a_key_on_a_run_never_leads_to_the_code() {
    let shown = fixtures::pr(pr().number);
    for state in [
        RunState::Queued,
        RunState::Running,
        RunState::Passed,
        RunState::Failed,
        RunState::Cancelled,
    ] {
        let its = Run {
            pr: Some(pr()),
            head: shown.head.clone(),
            ..run(RUN, state)
        };
        let data = Snapshot {
            prs: vec![shown.clone()],
            runs: vec![its],
            ..snapshot()
        };
        let on_run = Place {
            run: Some(RUN),
            ..at(Tab::Checks)
        };
        let nothing = Some(Wanted::Nothing(NO_DEPLOYMENT));
        assert_eq!(wanted(Cmd::Approve, &on_run, &data), nothing);
        let is = wanted(Cmd::Stop, &on_run, &data);
        assert!(matches!(is, Some(Wanted::Start(_))), "{is:?}");
        for cmd in [Cmd::Approve, Cmd::Stop] {
            assert_eq!(wanted(cmd, &at(Tab::Checks), &data), nothing);
        }
    }
}

/// The check of a deployment, in this attempt of the run.
fn check(attempt: u32, state: CheckState) -> Check {
    Check {
        name: "deploy".into(),
        workflow: Some("Deploy".into()),
        workflow_id: Some(3),
        event: Some("push".into()),
        pr: None,
        app: Some(1),
        run: Some(RUN),
        attempt: Some(attempt),
        state,
        need: Need::Optional,
        job: Some(u64::from(attempt)),
        url: None,
        at: None,
    }
}

fn with_checks(checks: Vec<Check>, runs: Vec<Run>) -> Snapshot {
    let shown = Pr {
        checks,
        ..fixtures::pr(pr().number)
    };
    Snapshot {
        prs: vec![shown],
        runs,
        ..snapshot()
    }
}

/// Runs and checks aren't read at the same moment.
#[test]
fn a_deployment_that_goes_on_already_is_not_unknown() {
    let waits = || vec![check(2, CheckState::AwaitingApproval)];
    let goes_on = |attempt| Run {
        attempt,
        ..run(RUN, RunState::Running)
    };
    for cmd in [Cmd::Approve, Cmd::Stop] {
        let is = |checks, runs| wanted(cmd, &at(Tab::Overview), &with_checks(checks, runs));
        let gone = Some(Wanted::Nothing(WAITS_NO_MORE));
        assert_eq!(is(waits(), vec![goes_on(2)]), gone);
        // Of the attempt that waits, nothing is known yet.
        let unknown = Some(Wanted::Nothing(RUN_UNKNOWN));
        assert_eq!(is(waits(), vec![goes_on(1)]), unknown);
        // A run that isn't known counts more than one that is.
        let other = Check {
            name: "other".into(),
            run: Some(99),
            ..check(1, CheckState::AwaitingApproval)
        };
        let both = [waits(), vec![other]].concat();
        assert_eq!(is(both, vec![goes_on(2)]), unknown);
    }
}

#[test]
fn a_deployment_of_an_older_attempt_says_nothing() {
    let old = check(1, CheckState::AwaitingApproval);
    let data = with_checks(vec![old, check(2, CheckState::Passed)], Vec::new());
    for cmd in [Cmd::Approve, Cmd::Stop] {
        let is = wanted(cmd, &at(Tab::Overview), &data);
        assert!(matches!(is, Some(Wanted::Review(..))), "{is:?}");
    }
}

#[test]
fn a_deployment_without_a_known_run_leads_to_github() {
    let nameless = Check {
        run: None,
        attempt: None,
        ..check(1, CheckState::AwaitingApproval)
    };
    let data = with_checks(vec![nameless], vec![run(RUN, RunState::Running)]);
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
    for wanted in [Wanted::Text(pr(), text::Wish::Reply)] {
        let opened = open(&wanted, &snapshot()).map(|_| ());
        assert_eq!(opened, Err(NOT_YET.into()), "{wanted:?}");
    }
}
