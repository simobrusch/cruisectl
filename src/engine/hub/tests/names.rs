//! What a list lacks is asked for by its name.

use super::*;
use crate::ports::RunId;

const MINUTE: i64 = 60;

/// A list of all that a big repo has would take too many requests.
#[test]
fn what_a_cut_list_lacks_is_asked_for_in_turns() {
    let repo = repo_id();
    let all = |numbers: std::ops::RangeInclusive<u32>| GitHubData {
        prs: numbers.map(pr).collect(),
        ..data(&[&repo], 1)
    };
    let cut = |data| GitHubFetched {
        cut: vec![GitHubPart::Prs(repo.clone())],
        ..fetched(data, Vec::new())
    };
    let ids = |numbers: std::ops::RangeInclusive<u32>| numbers.map(pr_id).collect::<Vec<_>>();
    let mut hub = Hub::of_saved(all(1..=50));

    // Only the ten newest are in the list.
    sync(&mut hub, cut(all(41..=50)), 5);
    assert_eq!(numbers(&hub).len(), 50);

    let ask = sync(&mut hub, cut(all(41..=50)), 6);
    assert_eq!(ask.changed, ids(1..=20));
    // This time GitHub tells about those that it was asked for.
    let asked = [all(41..=50).prs, all(21..=40).prs].concat();
    let answer = GitHubData {
        prs: asked,
        ..all(41..=50)
    };
    let ask = sync(&mut hub, cut(answer), 7);
    assert_eq!(ask.changed, ids(21..=40));
    let ask = sync(&mut hub, cut(all(41..=50)), 8);
    assert_eq!(ask.changed, ids(1..=20), "nobody told about them yet");
    let ask = sync(&mut hub, cut(all(41..=50)), 67);
    assert_eq!(ask.changed, ids(21..=40), "the others were asked for since");
    assert_eq!(numbers(&hub).len(), 50);
}

fn run_id(id: u64) -> RunId {
    RunId {
        repo: repo_id(),
        id,
    }
}

fn runs_of(runs: Vec<Run>) -> GitHubData {
    GitHubData {
        prs: Vec::new(),
        runs,
        ..data(&[&repo_id()], 1)
    }
}

/// The lists are cut, and have these runs and no pull request.
fn cut_runs(runs: Vec<Run>) -> GitHubFetched {
    GitHubFetched {
        cut: vec![GitHubPart::Runs(repo_id()), GitHubPart::Prs(repo_id())],
        ..fetched(runs_of(runs), Vec::new())
    }
}

fn state_of(hub: &Hub, id: u64) -> Option<RunState> {
    let mut runs = hub.data.runs.iter();
    runs.find(|run| run.id == id).map(|run| run.state)
}

/// When even a run that has failed is asked for again.
const LATER: i64 = 11 * MINUTE;

/// The run drops out of the list in this state, and GitHub has it in the other one
/// when it is asked for it.
fn below_the_cut(old: RunState, new: &Run) -> Hub {
    let newer = || run(100, RunState::Passed);
    let mut hub = Hub::default();
    sync(&mut hub, cut_runs(vec![newer(), run(new.id, old)]), 5);
    sync(&mut hub, cut_runs(vec![newer()]), 6);
    assert_eq!(state_of(&hub, new.id), Some(old), "nobody knows better");

    let ask = sync(&mut hub, cut_runs(vec![newer(), new.clone()]), LATER);
    assert_eq!(ask.runs, [run_id(new.id)]);
    sync(&mut hub, cut_runs(vec![newer()]), LATER + 1);
    assert_eq!(state_of(&hub, new.id), Some(new.state), "it stays known");
    hub
}

#[test]
fn an_approval_below_the_cut_is_seen() {
    let running = run(7, RunState::Running);
    let mut hub = below_the_cut(RunState::WaitingForApproval, &running);
    let ask = sync(&mut hub, cut_runs(Vec::new()), LATER + MINUTE);
    assert_eq!(ask.runs, [run_id(7)], "until it has ended");
}

/// It keeps its place in the list, but has a new time.
#[test]
fn a_rerun_below_the_cut_is_seen() {
    let again = Run {
        attempt: 2,
        at: at(65),
        ..run(7, RunState::Running)
    };
    let hub = below_the_cut(RunState::Failed, &again);
    let known = hub.data.runs.iter().find(|run| run.id == 7);
    assert_eq!(known.expect("the run").attempt, 2);
}

#[test]
fn an_end_below_the_cut_is_seen() {
    let mut hub = below_the_cut(RunState::Running, &run(7, RunState::Passed));
    let ask = hub.next_ask(at(2 * LATER));
    assert_eq!(ask.runs, [], "nothing can happen to it any more");
}

#[test]
fn only_runs_that_can_change_are_asked_for() {
    let asked = |state| {
        let mut hub = Hub::of_saved(runs_of(vec![run(7, state)]));
        sync(&mut hub, cut_runs(Vec::new()), 5);
        !hub.next_ask(at(6)).runs.is_empty()
    };
    for state in [
        RunState::Queued,
        RunState::Running,
        RunState::WaitingForApproval,
        RunState::ActionRequired,
        RunState::Failed,
        RunState::TimedOut,
        RunState::StartupFailure,
        RunState::Other,
    ] {
        assert!(asked(state), "{state:?}");
    }
    for state in [
        RunState::Passed,
        RunState::Cancelled,
        RunState::Skipped,
        RunState::Neutral,
        RunState::Stale,
    ] {
        assert!(!asked(state), "{state:?}");
    }
}

/// The list that could not be read says nothing about them.
#[test]
fn runs_of_a_list_that_is_missing_are_not_asked_for() {
    let mut hub = Hub::of_saved(runs_of(vec![run(7, RunState::Running)]));
    let part = GitHubPart::Runs(repo_id());
    sync(&mut hub, fetched(runs_of(Vec::new()), vec![part]), 5);
    assert_eq!(state_of(&hub, 7), Some(RunState::Running));
    assert_eq!(hub.next_ask(at(500)).runs, []);
}

#[test]
fn a_run_that_is_gone_goes_and_one_without_an_answer_stays() {
    let old = Run {
        at: at(2),
        ..run(7, RunState::Running)
    };
    let mut hub = Hub::of_saved(runs_of(vec![old.clone(), run(8, RunState::Running)]));
    sync(&mut hub, cut_runs(Vec::new()), 5);

    let gone = GitHubFetched {
        gone: vec![GitHubItem::Run(run_id(8))],
        ..cut_runs(Vec::new())
    };
    let ask = sync(&mut hub, gone, 6);

    assert_eq!(ask.runs, [run_id(7), run_id(8)]);
    assert_eq!(hub.data.runs, [old], "with its state and its age");
    assert_eq!(hub.next_ask(at(7)).runs, [run_id(7)], "asked again");
}

#[test]
fn what_is_gone_counts_without_data() {
    let old = GitHubData {
        prs: vec![pr(1), pr(2)],
        ..runs_of(vec![run(7, RunState::Running), run(8, RunState::Running)])
    };
    let mut hub = Hub::of_saved(old);
    sync(&mut hub, cut_runs(Vec::new()), 5);

    let gone = GitHubFetched {
        data: None,
        gone: vec![GitHubItem::Pr(pr_id(1)), GitHubItem::Run(run_id(7))],
        ..cut_runs(Vec::new())
    };
    sync(&mut hub, gone, 6);

    assert_eq!(numbers(&hub), [is_there(&repo_id(), 2)]);
    assert_eq!(state_of(&hub, 7), None);
    let ask = hub.next_ask(at(6 + MINUTE));
    assert_eq!((ask.changed, ask.runs), (vec![pr_id(2)], vec![run_id(8)]));
}

#[test]
fn below_a_cut_list_nothing_is_asked_for_twice_in_a_minute() {
    let all = || GitHubData {
        prs: vec![pr(1)],
        ..runs_of(vec![run(7, RunState::Running)])
    };
    let is_asked = |hub: &mut Hub, second| {
        let ask = hub.next_ask(at(second));
        assert_eq!(ask.changed.len(), ask.runs.len());
        !ask.runs.is_empty()
    };
    let mut hub = Hub::default();
    sync(&mut hub, fetched(all(), Vec::new()), 5);
    sync(&mut hub, cut_runs(Vec::new()), 6);
    assert!(!is_asked(&mut hub, 4 + MINUTE), "read a moment ago");
    assert!(is_asked(&mut hub, 5 + MINUTE));

    // "Nothing changed" is as good as reading them.
    let unchanged = || GitHubFetched {
        data: None,
        ..cut_runs(Vec::new())
    };
    sync(&mut hub, cut_runs(Vec::new()), 100);
    sync(&mut hub, unchanged(), 101);
    assert!(!is_asked(&mut hub, 100 + MINUTE));
    assert!(is_asked(&mut hub, 101 + MINUTE));
}

/// Only somebody who starts them again can change them, and there can be many.
#[test]
fn runs_that_have_failed_are_seldom_asked_for() {
    let mut hub = Hub::default();
    let runs = vec![run(7, RunState::Failed), run(8, RunState::Running)];
    sync(&mut hub, cut_runs(runs), 0);
    sync(&mut hub, cut_runs(Vec::new()), 1);

    let mut asked = |second| hub.next_ask(at(second)).runs;
    assert_eq!(asked(MINUTE), [run_id(8)]);
    assert_eq!(asked(9 * MINUTE), [run_id(8)]);
    assert_eq!(asked(10 * MINUTE), [run_id(7), run_id(8)]);

    hub.show(Uuid::from_u128(1), Some(ItemRef::Run(7)));
    sync(&mut hub, cut_runs(vec![run(7, RunState::Failed)]), 700);
    let ask = sync(&mut hub, cut_runs(Vec::new()), 701);
    assert!(ask.runs.contains(&run_id(7)), "the user looks at it");
}

/// GitHub may still show the old attempt right after we started it again.
#[test]
fn a_run_that_we_started_again_is_followed_closely_for_a_while() {
    let failed = || cut_runs(vec![run(7, RunState::Failed)]);
    let mut hub = Hub::default();
    sync(&mut hub, failed(), 0);
    sync(&mut hub, cut_runs(Vec::new()), 1);
    hub.read_again(GitHubItem::Run(run_id(7)));

    let mut asked = Vec::new();
    for second in (20..=2_400).step_by(20) {
        let ask = hub.next_ask(at(second));
        let is_asked = ask.runs == [run_id(7)];
        // The list itself never reaches down to it.
        let answer = if is_asked {
            failed()
        } else {
            cut_runs(Vec::new())
        };
        hub.take(&ask, answer, at(second)).expect("data");
        if is_asked {
            asked.push(second);
        }
    }

    let closely: Vec<i64> = (0..10).map(|times| 20 + times * MINUTE).collect();
    assert_eq!(asked[..10], closely);
    assert_eq!(asked[10..], [1_160, 1_760, 2_360], "like any other then");
}

#[test]
fn a_fetch_asks_for_twenty_things_at_most() {
    let failed = (1..=30).map(|id| run(id, RunState::Failed));
    let open = (31..=35).map(|id| run(id, RunState::Running));
    let prs = (1..=30).map(pr).collect();
    let old = GitHubData {
        prs,
        ..runs_of(failed.chain(open).collect())
    };
    let mut hub = Hub::of_saved(old);
    sync(&mut hub, cut_runs(Vec::new()), 5);

    // Nobody answers, so all of them wait for their turn.
    let asks: Vec<_> = (6..12)
        .map(|second| sync(&mut hub, cut_runs(Vec::new()), second))
        .collect();

    for ask in &asks {
        assert_eq!(ask.changed.len() + ask.runs.len(), 20);
    }
    let open: Vec<_> = (31..=35).map(run_id).collect();
    assert_eq!(asks[0].runs[..5], open, "before those that failed");
    let prs: HashSet<_> = asks.iter().flat_map(|ask| &ask.changed).collect();
    let runs: HashSet<_> = asks.iter().flat_map(|ask| &ask.runs).collect();
    assert_eq!((prs.len(), runs.len()), (30, 35), "each has its turn");
}

#[test]
fn runs_that_are_not_over_go_before_failed_ones() {
    let failed = (1..=40).map(|id| run(id, RunState::Failed));
    let open = run(50, RunState::Running);
    let mut hub = Hub::of_saved(runs_of(failed.chain([open]).collect()));
    sync(&mut hub, cut_runs(Vec::new()), 5);
    let ask = hub.next_ask(at(6));
    assert_eq!((ask.runs.len(), &ask.runs[0]), (20, &run_id(50)));
}

/// Six fetches are the least that 120 things need.
#[test]
fn each_kind_has_its_turn_however_many_runs_wait() {
    const FETCHES: usize = 6;
    let open = (1..=60).map(|id| run(id, RunState::WaitingForApproval));
    let failed = (61..=90).map(|id| run(id, RunState::Failed));
    let mut hub = Hub::of_saved(GitHubData {
        prs: (1..=30).map(pr).collect(),
        ..runs_of(open.chain(failed).collect())
    });
    sync(&mut hub, cut_runs(Vec::new()), 5);

    let asks: Vec<_> = (1..=60)
        .map(|minute| sync(&mut hub, cut_runs(Vec::new()), 5 + minute * MINUTE))
        .collect();

    let failed = asks[0].runs.iter().filter(|run| run.id > 60).count();
    let kinds = (asks[0].changed.len(), failed, asks[0].runs.len());
    assert_eq!(
        kinds,
        (5, 5, 15),
        "none has to wait for all of another kind"
    );
    for (first, asks) in asks.windows(FETCHES).enumerate() {
        let prs: HashSet<_> = asks.iter().flat_map(|ask| &ask.changed).collect();
        let runs: HashSet<_> = asks.iter().flat_map(|ask| &ask.runs).collect();
        assert_eq!((prs.len(), runs.len()), (30, 90), "from fetch {first}");
    }
}

/// GitHub lets an approval wait for 30 days.
#[test]
fn only_runs_that_are_over_go_by_their_age() {
    let states = [
        RunState::WaitingForApproval,
        RunState::ActionRequired,
        RunState::Queued,
        RunState::Running,
        RunState::Failed,
        RunState::Passed,
    ];
    let runs = (1..).zip(states).map(|(id, state)| run(id, state));
    let mut hub = Hub::of_saved(runs_of(runs.collect()));

    sync(&mut hub, cut_runs(Vec::new()), 40 * DAY);
    let left: Vec<_> = hub.data.runs.iter().map(|run| run.state).collect();
    assert_eq!(left, states[..4]);

    let gone = GitHubFetched {
        gone: vec![GitHubItem::Run(run_id(1))],
        ..cut_runs(Vec::new())
    };
    sync(&mut hub, gone, 41 * DAY);
    assert_eq!(state_of(&hub, 1), None);
}

/// Something has happened to it, so nobody waits a minute.
#[test]
fn a_pull_request_that_left_a_whole_list_is_asked_for_at_once() {
    let mut hub = Hub::default();
    let all = data(&[&repo_id()], 1);
    sync(&mut hub, fetched(all, Vec::new()), 5);
    sync(&mut hub, fetched(without_prs(&repo_id()), Vec::new()), 6);
    assert_eq!(hub.next_ask(at(7)).changed, [pr_id(1)]);
}

/// The next login may not even be allowed to see it.
#[test]
fn after_a_logout_nothing_is_asked_for_by_name() {
    let mut hub = Hub::of_saved(GitHubData {
        prs: vec![pr(1)],
        ..runs_of(vec![run(7, RunState::Running)])
    });
    sync(&mut hub, cut_runs(Vec::new()), 5);
    hub.empty();
    let ask = hub.next_ask(at(500));
    assert_eq!((ask.changed, ask.runs), (Vec::new(), Vec::new()));
}

/// GitHub may have no word about it, such as for a repo that nobody may see any
/// more. Then the places are for others again.
#[test]
fn what_nobody_tells_about_is_not_asked_for_forever() {
    let mut hub = Hub::default();
    let empty = || fetched(data(&[&repo_id()], 1), Vec::new());
    sync(&mut hub, empty(), 1);
    hub.read_again(GitHubItem::Pr(pr_id(9)));
    let is_asked = |ask: &GitHubAsk| ask.changed.contains(&pr_id(9));

    for second in 2..7 {
        assert!(is_asked(&sync(&mut hub, empty(), second)), "{second}");
    }
    assert!(!is_asked(&sync(&mut hub, empty(), 7)));

    hub.read_again(GitHubItem::Pr(pr_id(9)));
    assert!(is_asked(&sync(&mut hub, empty(), 8)), "changed once more");
}

/// The answer to a question from before the change can have the old state.
#[test]
fn what_changed_during_a_fetch_is_asked_for_by_the_next_one() {
    let repo = repo_id();
    let mut hub = Hub::default();
    let old = || fetched(data(&[&repo], 1), Vec::new());
    let ask = hub.next_ask(at(1));
    hub.read_again(GitHubItem::Pr(pr_id(1)));
    hub.take(&ask, old(), at(2)).expect("data");

    let ask = sync(&mut hub, old(), 3);

    assert_eq!(ask.changed, [pr_id(1)]);
    assert_eq!(sync(&mut hub, old(), 4).changed, []);
}
