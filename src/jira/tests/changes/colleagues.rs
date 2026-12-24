//! What a colleague does right after our own change.

use super::together::{Together, backlog, before};
use super::*;
use crate::domain::Action;
use crate::protocol::ActionOutcome::{Done, Failed};

impl Together {
    /// Puts a story before another one, or at the end, and into its list.
    pub(super) fn colleague_puts(&self, number: u64, next: Option<u64>, sprint: Option<u64>) {
        self.fake.edit(|data| {
            let at = |data: &Data, number| {
                let is_it = |x: &Issue| x.id == 10_000 + number;
                data.issues.iter().position(is_it).expect("a story")
            };
            let mut issue = data.issues.remove(at(data, number));
            issue.sprint = sprint;
            let end = data.issues.len();
            let at = next.map_or(end, |next| at(data, next));
            data.issues.insert(at, issue);
        });
    }

    /// The keys of a list as Jira has them.
    pub(super) fn in_jira(&self, sprint: Option<u64>) -> Vec<String> {
        self.fake.edit(|data| {
            let issues = data.issues.iter().filter(|x| x.sprint == sprint);
            issues.map(|x| x.key.clone()).collect()
        })
    }

    /// From here on, the lists show everything.
    pub(super) fn stop_the_lag(&self) {
        self.fake.edit(|data| {
            data.writes.lags = false;
            data.lagging = None;
        });
    }
}

fn plan(number: u64, sprint: Option<u64>) -> Action {
    Action::SetSprint {
        keys: vec![key(number)],
        sprint,
    }
}

/// As soon as Jira shows it, our own order is over. If no list has shown ours
/// before, that takes half a minute.
#[tokio::test(start_paused = true)]
async fn a_later_place_of_the_same_story_shows() {
    for knows_ours in [true, false] {
        for (number, next, order) in [
            (7, 5, ["PAY-4", "PAY-7", "PAY-5", "PAY-6"]),
            (5, 7, ["PAY-4", "PAY-6", "PAY-5", "PAY-7"]),
        ] {
            let t = Together::with(backlog()).await;
            t.fake.edit(|data| data.writes.lags = true);
            t.act(before(number, 4)).await;
            if knows_ours {
                t.stop_the_lag();
                t.later().await;
            }

            t.colleague_puts(number, Some(next), None);
            t.stop_the_lag();
            t.later().await;
            if !knows_ours {
                t.later().await;
            }

            assert_eq!(t.shown(None), order, "{knows_ours}");
        }
    }
}

/// A list has shown our place, so from then on the board shows what Jira says.
#[tokio::test(start_paused = true)]
async fn a_place_from_before_our_change_shows_once_a_list_knew_ours() {
    let t = Together::with(backlog()).await;
    t.act(before(6, 4)).await;
    t.after(3).await;

    t.colleague_puts(6, Some(7), None);
    let ranked = t.act(before(6, 5)).await;
    t.after(15).await;

    let text = "PAY-6 was in the backlog (before PAY-4) and is now in the backlog \
                (before PAY-7). Someone else moved it.";
    assert_eq!(ranked, Failed(text.into()));
    assert_eq!(t.shown(None), ["PAY-4", "PAY-5", "PAY-6", "PAY-7"]);
}

/// Our own changes of a story are over, whatever they were.
#[tokio::test(start_paused = true)]
async fn after_several_changes_a_colleagues_place_shows_and_stays() {
    let there = [plan(6, Some(2))];
    let ranked_before = [before(6, 4), plan(6, Some(2)), plan(6, None)];
    for (actions, is_undone) in [(&there[..], true), (&ranked_before[..], false)] {
        for has_read in [true, false] {
            let t = Together::with(backlog()).await;
            for action in actions {
                let made = t.act(action.clone()).await;
                assert!(matches!(made, Done(_)), "{made:?}");
            }
            if is_undone {
                let undone = t.act(t.latest_undo()).await;
                assert!(matches!(undone, Done(_)), "{undone:?}");
            }
            t.after(3).await;

            t.colleague_puts(6, Some(4), None);
            if has_read {
                t.after(3).await;
            } else {
                let ranked = t.act(before(6, 5)).await;
                assert!(matches!(ranked, Failed(_)), "{ranked:?}");
            }

            assert_eq!(t.shown(None), ["PAY-6", "PAY-4", "PAY-5", "PAY-7"]);
        }
    }
}

/// Ranks PAY-6 before PAY-4 and plans PAY-4 away. Then only PAY-5 is left to say
/// where PAY-6 is.
async fn ranked_beside_a_planned_one() -> Together {
    let t = Together::with(backlog()).await;
    t.fake.edit(|data| data.writes.lags = true);
    for action in [before(6, 4), plan(4, Some(2))] {
        let made = t.act(action).await;
        assert!(matches!(made, Done(_)), "{made:?}");
    }
    t.stop_the_lag();
    t
}

#[tokio::test(start_paused = true)]
async fn a_rank_is_over_although_its_neighbor_was_planned_away() {
    for syncs in [1, 4] {
        let t = ranked_beside_a_planned_one().await;
        for _ in 0..syncs {
            t.after(3).await;
        }
        t.colleague_puts(6, Some(7), None);

        let ranked = t.act(before(6, 5)).await;

        let text = "PAY-6 was in the backlog (before PAY-5) and is now in the backlog \
                    (before PAY-7). Someone else moved it.";
        assert_eq!(ranked, Failed(text.into()));
        assert_eq!(t.shown(None), ["PAY-5", "PAY-6", "PAY-7"]);
    }
}

/// Our picture has the story there already, but Jira doesn't.
#[tokio::test(start_paused = true)]
async fn a_rank_is_sent_if_only_our_picture_has_it() {
    let t = ranked_beside_a_planned_one().await;
    t.colleague_puts(6, Some(7), None);

    let ranked = t.act(before(6, 5)).await;

    assert_eq!(ranked, Done("Moved PAY-6 before PAY-5.".into()));
    assert_eq!(t.in_jira(None), ["PAY-6", "PAY-5", "PAY-7"]);
}

/// The rank of PAY-7 reads the list, which knows our PAY-4 by then. The board
/// doesn't show yet that PAY-5 went to the end before that.
#[tokio::test(start_paused = true)]
async fn a_neighbor_of_ours_hides_no_change_until_the_next_sync() {
    let mut data = backlog();
    data.add(8, None);
    let t = Together::with(data).await;
    t.colleague_puts(5, None, None);
    t.act(before(4, 5)).await;
    t.act(before(7, 6)).await;
    assert_eq!(
        t.in_jira(None),
        ["PAY-7", "PAY-6", "PAY-8", "PAY-4", "PAY-5"]
    );

    let ranked = t.act(before(5, 8)).await;

    assert!(matches!(ranked, Failed(_)), "{ranked:?}");
    assert_eq!(
        t.in_jira(None),
        ["PAY-7", "PAY-6", "PAY-8", "PAY-4", "PAY-5"]
    );
    t.after(3).await;
    let ranked = t.act(before(5, 8)).await;
    assert_eq!(ranked, Done("Moved PAY-5 before PAY-8.".into()));
}

/// A plan that Jira refused moved nothing, so it explains no place.
#[tokio::test(start_paused = true)]
async fn after_a_refused_plan_a_colleagues_place_stays() {
    let mut data = backlog();
    data.add(9, None);
    let t = Together::with(data).await;
    t.fake.edit(|data| data.writes.lags = true);
    t.act(before(6, 4)).await;
    t.colleague_puts(6, Some(9), None);
    t.stop_the_lag();
    t.after(3).await;
    t.fake.edit(|data| data.writes.locked = vec![6]);
    let planned = t.act(plan(6, Some(2))).await;
    assert!(matches!(planned, Failed(_)), "{planned:?}");
    t.fake.edit(|data| data.writes.locked.clear());

    let ranked = t.act(before(6, 5)).await;

    assert!(matches!(ranked, Failed(_)), "{ranked:?}");
    let really = t.fake.edit(|data| {
        let issues = data.issues.iter().filter(|x| x.sprint.is_none());
        issues.map(|x| x.key.clone()).collect::<Vec<_>>()
    });
    assert_eq!(really, ["PAY-4", "PAY-5", "PAY-7", "PAY-6", "PAY-9"]);
}

/// What we knew about the story in a list ends when we take it out.
#[tokio::test(start_paused = true)]
async fn a_story_that_comes_back_is_where_the_colleague_put_it() {
    let t = Together::with(backlog()).await;
    t.fake.edit(|data| data.writes.lags = true);
    t.act(before(6, 4)).await;
    t.act(plan(6, Some(2))).await;

    t.colleague_puts(6, Some(7), None);
    t.stop_the_lag();
    t.later().await;

    assert_eq!(t.shown(None), ["PAY-4", "PAY-5", "PAY-6", "PAY-7"]);
}

/// A lagging list shows the story at some place between the others first.
#[tokio::test(start_paused = true)]
async fn a_new_place_in_the_sprint_shows() {
    let mut data = backlog();
    data.add(9, Some(2));
    let t = Together::with(data).await;
    t.fake.edit(|data| data.writes.lags = true);
    t.act(plan(6, Some(2))).await;
    t.later().await;
    assert_eq!(t.shown(Some(2)), ["PAY-3", "PAY-9", "PAY-6"]);

    t.colleague_puts(6, Some(3), Some(2));
    t.stop_the_lag();
    t.later().await;

    assert_eq!(t.shown(Some(2)), ["PAY-6", "PAY-3", "PAY-9"]);
}

/// A colleague ranks another story while the lists lag behind our change.
#[tokio::test(start_paused = true)]
async fn both_our_place_and_a_colleagues_one_show() {
    let t = Together::with(backlog()).await;
    t.fake.edit(|data| data.writes.lags = true);
    t.act(before(6, 4)).await;

    t.fake.edit(|data| {
        for issues in data.lagging.iter_mut().chain([&mut data.issues]) {
            let at = issues.iter().position(|x| x.id == 10_005).expect("a story");
            let issue = issues.remove(at);
            issues.push(issue);
        }
    });
    t.later().await;

    assert_eq!(t.shown(None), ["PAY-6", "PAY-4", "PAY-7", "PAY-5"]);
}

/// The answer is lost, but it's known already whose story isn't ours.
#[tokio::test(start_paused = true)]
async fn an_undo_leaves_the_story_that_a_colleague_moved() {
    let t = Together::with(backlog()).await;
    t.fake.edit(|data| {
        data.issue(5).sprint = Some(2);
        data.writes.loss = Some(Loss::AfterIt);
    });

    let planned = t
        .act(Action::SetSprint {
            keys: vec![key(4), key(5)],
            sprint: Some(2),
        })
        .await;
    let Failed(why) = &planned else {
        panic!("{planned:?}");
    };
    let refused = "PAY-5: Someone else moved it from the backlog to Sprint 2.";
    assert!(why.starts_with(refused), "{why}");
    let undone = t.act(t.latest_undo()).await;

    assert!(matches!(undone, Done(_)), "{undone:?}");
    assert_eq!(t.shown(None), ["PAY-4", "PAY-6", "PAY-7"]);
    assert_eq!(t.shown(Some(2)), ["PAY-3", "PAY-5"]);
}
