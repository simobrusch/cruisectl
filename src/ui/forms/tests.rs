use super::probe::pr;
use super::*;
use crate::domain::fixtures::{key, run, snapshot};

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
        Wanted::Start(start::Wish::New(None)),
        Wanted::Deploy(RUN, true),
    ] {
        let opened = open(&wanted, &snapshot()).map(|_| ());
        assert_eq!(opened, Err(NOT_YET.into()), "{wanted:?}");
    }
}
