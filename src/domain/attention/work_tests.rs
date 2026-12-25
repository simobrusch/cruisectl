//! Works that agents do by themselves, on the start page.

use super::*;
use crate::domain::fixtures::*;
use crate::domain::work::{Hold, Need, Phase, Step, Waiting, Why, WorkView};
use crate::domain::*;

const LOOK: &str = "Ready to push. Look at the commits, then go on.";

fn with(work: WorkView) -> Snapshot {
    Snapshot {
        stories: vec![started("PAY-1")],
        works: Some(vec![work]),
        ..snapshot()
    }
}

fn row(name: &str, reason: &str, since: i64) -> WorkItem {
    work_item(ItemRef::Story(key(name)), reason, at(since))
}

fn waits_for(why: Why) -> Option<Waiting> {
    Some(Waiting {
        why,
        since: at(5),
        until: None,
    })
}

#[test]
fn each_hold_of_a_work_needs_you_with_its_question() {
    for hold in [
        Hold::AskPush,
        Hold::Paused,
        Hold::TakenOver,
        Hold::Needs(Need::TestsRed),
    ] {
        let reason = hold.to_string();
        let list = work_list(&with(WorkView {
            hold: Some(hold),
            ..work("PAY-1", Phase::Doing(Step::Push), 5)
        }));
        assert_eq!(list.needs_you, [row("PAY-1", &reason, 5)]);
        assert!(list.agents_working.is_empty() && list.waiting.is_empty());
        assert!(list.todo.is_empty());
    }
}

#[test]
fn a_clean_work_and_one_that_can_not_go_on_need_you() {
    let clean = work("PAY-1", Phase::Clean, 5);
    let list = work_list(&with(clean));
    assert_eq!(list.needs_you, [row("PAY-1", "ready for the team", 5)]);

    let stuck = WorkView {
        trouble: Some("The disk is full.".into()),
        ..work("PAY-1", Phase::Doing(Step::Build), 5)
    };
    let list = work_list(&with(stuck));
    assert_eq!(list.needs_you, [row("PAY-1", "The disk is full.", 5)]);
    assert!(list.agents_working.is_empty());
}

#[test]
fn a_work_under_way_is_listed_with_the_agents() {
    let list = work_list(&with(work("PAY-1", Phase::Doing(Step::Build), 5)));
    assert_eq!(list.agents_working, [row("PAY-1", "building the story", 5)]);
    assert!(list.needs_you.is_empty() && list.todo.is_empty());
}

#[test]
fn a_work_that_waits_needs_nobody() {
    let queued = WorkView {
        place: Some(0),
        ..work("PAY-1", Phase::Queued, 5)
    };
    let slot = WorkView {
        wait: waits_for(Why::Slot),
        ..work("PAY-1", Phase::Doing(Step::Build), 5)
    };
    let checks = WorkView {
        wait: waits_for(Why::ChecksRunning),
        ..work("PAY-1", Phase::Checking, 5)
    };
    for (work, reason) in [
        (queued, "waits to begin"),
        (slot, "Waits for a free agent"),
        (checks, "The checks are running"),
        (work("PAY-1", Phase::Checking, 5), "waiting for GitHub"),
        (work("PAY-1", Phase::WithTeam, 5), "with the team"),
    ] {
        let list = work_list(&with(work));
        assert_eq!(list.waiting, [row("PAY-1", reason, 5)]);
        assert!(list.needs_you.is_empty() && list.agents_working.is_empty());
        assert!(list.todo.is_empty());
    }
}

#[test]
fn a_work_that_is_over_says_nothing() {
    for phase in [Phase::Merged, Phase::Dropped] {
        let list = work_list(&with(work("PAY-1", phase, 5)));
        assert_eq!(list.todo.len(), 1);
        assert!(list.needs_you.is_empty() && list.waiting.is_empty());
    }
}

/// The same key means another story there.
#[test]
fn a_work_of_another_site_is_not_shown_as_a_story_of_this_one() {
    let account = |site: &str| {
        Some(JiraAccount {
            site: site.into(),
            email: "alex@example.com".into(),
            board: 1,
        })
    };
    let held = WorkView {
        account: account("other.atlassian.net"),
        hold: Some(Hold::AskPush),
        ..work("PAY-1", Phase::Doing(Step::Push), 5)
    };
    let list = work_list(&Snapshot {
        account: account("example.atlassian.net"),
        ..with(held.clone())
    });
    assert!(list.needs_you.is_empty());

    let list = work_list(&Snapshot {
        account: account("Other.atlassian.net"),
        ..with(held)
    });
    assert_eq!(list.needs_you, [row("PAY-1", LOOK, 5)]);
}

/// Somebody can move the card while an agent still works on it.
#[test]
fn a_question_of_a_work_is_shown_also_if_its_story_is_done() {
    let held = WorkView {
        hold: Some(Hold::AskPush),
        ..work("PAY-1", Phase::Doing(Step::Push), 5)
    };
    let done = Story {
        status: samples::status("Done"),
        ..story("PAY-1")
    };
    let list = work_list(&Snapshot {
        stories: vec![done],
        ..with(held)
    });
    assert_eq!(list.needs_you, [row("PAY-1", LOOK, 5)]);
}

/// It stands still until then, and nothing else says so.
#[test]
fn the_question_of_a_work_comes_before_what_colleagues_say() {
    let pr = Pr {
        story: Some(key("PAY-1")),
        author: alex(),
        reviewers: vec![Review {
            verdict: Verdict::ChangesRequested,
            ..review(lena(), 1)
        }],
        ..pr(1)
    };
    let held = WorkView {
        pr: Some(pr.id.clone()),
        hold: Some(Hold::AskPush),
        ..work("PAY-1", Phase::Doing(Step::Push), 1_000)
    };
    let list = work_list(&Snapshot {
        prs: vec![pr],
        ..with(held)
    });
    assert_eq!(list.needs_you, [row("PAY-1", LOOK, 1_000)]);
}

/// The agent answers them itself. Once it has handed over, they are for the user.
#[test]
fn wishes_of_colleagues_wait_for_an_agent_that_is_at_it() {
    let with_pr = |phase| {
        let pr = Pr {
            story: Some(key("PAY-1")),
            reviewers: vec![Review {
                verdict: Verdict::ChangesRequested,
                ..review(lena(), 1)
            }],
            ..pr(1)
        };
        let work = WorkView {
            pr: Some(pr.id.clone()),
            ..work("PAY-1", phase, 5)
        };
        Snapshot {
            prs: vec![pr],
            ..with(work)
        }
    };
    let list = work_list(&with_pr(Phase::Doing(Step::Fix)));
    assert_eq!(list.needs_you, []);
    assert_eq!(list.agents_working.len(), 1);

    let list = work_list(&with_pr(Phase::WithTeam));
    assert_eq!(list.needs_you[0].reason, "Lena wants changes");
}
