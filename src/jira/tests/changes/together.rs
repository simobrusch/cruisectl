//! Changes with the engine around them, as the user sees them.

use std::sync::Arc;
use std::time::Duration;

use tempfile::TempDir;
use tokio::time::advance;
use uuid::Uuid;

use super::*;
use crate::domain::{Action, ranked};
use crate::engine::Engine;
use crate::ports::{Ports, not_connected};
use crate::protocol::ActionOutcome::{self, Done, Failed};
use crate::store::Store;

pub(super) struct Together {
    pub(super) engine: Engine,
    pub(super) fake: Fake,
    me: Uuid,
    _dir: TempDir,
}

impl Together {
    pub(super) async fn with(data: Data) -> Self {
        let Reader { fake, jira, .. } = Reader::new(data);
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::open(&dir.path().join("data.db")).expect("open");
        let ports = Ports {
            jira: Arc::new(jira),
            ..not_connected()
        };
        let together = Self {
            engine: Engine::new(ports, store, false),
            fake,
            me: Uuid::new_v4(),
            _dir: dir,
        };
        together.engine.sync().await;
        together
    }

    pub(super) async fn act(&self, action: Action) -> ActionOutcome {
        self.engine.act(self.me, 0, action, true).await
    }

    pub(super) fn latest_undo(&self) -> Action {
        let offer = self.engine.undo_offer(self.me);
        Action::undo(offer.map_or(0, |offer| offer.change))
    }

    /// The keys of a list as the board shows them.
    pub(super) fn shown(&self, sprint: Option<u64>) -> Vec<String> {
        let now = self.engine.subscribe().borrow().clone();
        let keys = ranked(&now.stories, sprint);
        keys.into_iter().map(|key| key.0).collect()
    }

    pub(super) fn status(&self, number: u64) -> String {
        let now = self.engine.subscribe().borrow().clone();
        let story = now.stories.iter().find(|x| x.key == key(number));
        story.expect("a story").status.name.clone()
    }

    pub(super) async fn later(&self) {
        self.after(20).await;
    }

    /// Reads again after so many seconds.
    pub(super) async fn after(&self, seconds: u64) {
        advance(Duration::from_secs(seconds)).await;
        self.engine.sync().await;
    }
}

pub(super) fn backlog() -> Data {
    let mut data = Data::scrum();
    for number in 5..=7 {
        data.add(number, None);
    }
    data
}

pub(super) fn to_done(number: u64) -> Action {
    Action::move_story(key(number), StatusId("4".into()))
}

pub(super) fn before(number: u64, other: u64) -> Action {
    Action::Rank {
        key: key(number),
        before: Some(key(other)),
    }
}

fn plan(number: u64, sprint: Option<u64>) -> Action {
    Action::SetSprint {
        keys: vec![key(number)],
        sprint,
    }
}

#[tokio::test(start_paused = true)]
async fn a_lagging_list_does_not_move_the_card_back() {
    let t = Together::with(backlog()).await;
    t.fake.edit(|data| data.writes.lags = true);

    let ranked = t.act(before(6, 4)).await;
    let moved = t.act(to_done(1)).await;

    assert_eq!(ranked, Done("Moved PAY-6 before PAY-4.".into()));
    assert_eq!(moved, Done("Moved PAY-1 to Done.".into()));
    // The board keeps our order for half a minute, and the status for longer.
    for order in [
        ["PAY-6", "PAY-4", "PAY-5", "PAY-7"],
        ["PAY-6", "PAY-4", "PAY-5", "PAY-7"],
        ["PAY-4", "PAY-5", "PAY-6", "PAY-7"],
        ["PAY-4", "PAY-5", "PAY-6", "PAY-7"],
    ] {
        assert_eq!(t.shown(None), order);
        assert_eq!(t.status(1), "Done");
        t.later().await;
    }
    // Then the lists agree, and later someone else moves it.
    t.fake
        .edit(|data| (data.writes.lags, data.lagging) = (false, None));
    t.later().await;
    assert_eq!(t.shown(None), ["PAY-6", "PAY-4", "PAY-5", "PAY-7"]);
    t.fake.edit(|data| {
        let issue = data.remove(6);
        data.issues.push(issue);
    });
    t.later().await;
    t.later().await;
    assert_eq!(t.shown(None), ["PAY-4", "PAY-5", "PAY-7", "PAY-6"]);
}

/// The second change compares with the place that we gave it, not with the one
/// that the list still shows.
#[tokio::test(start_paused = true)]
async fn a_second_rank_builds_on_the_first_one() {
    let t = Together::with(backlog()).await;
    t.fake.edit(|data| data.writes.lags = true);
    t.act(before(6, 4)).await;

    let again = t.act(before(6, 5)).await;

    assert_eq!(again, Done("Moved PAY-6 before PAY-5.".into()));
    let order = ["PAY-4", "PAY-6", "PAY-5", "PAY-7"];
    assert_eq!(t.shown(None), order);
    t.later().await;
    assert_eq!(t.shown(None), order);
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_is_settled_by_reading() {
    for action in [to_done(1), before(6, 4), plan(4, Some(2))] {
        let t = Together::with(backlog()).await;
        t.fake.edit(|data| data.writes.loss = Some(Loss::AfterIt));
        let made = t.act(action.clone()).await;
        assert!(matches!(made, Done(_)), "{made:?}");

        let t = Together::with(backlog()).await;
        t.fake.edit(|data| data.writes.loss = Some(Loss::BeforeIt));
        let not_made = t.act(action.clone()).await;
        let Failed(why) = &not_made else {
            panic!("{not_made:?}");
        };
        let shows = match action {
            Action::Rank { .. } => "If it did, the board shows it soon.",
            _ => "The board shows what Jira says now.",
        };
        assert!(why.ends_with(shows), "{why}");
        assert_eq!(t.status(1), "To Do");
        assert_eq!(t.shown(Some(2)), ["PAY-3"]);
        assert_eq!(t.shown(None), ["PAY-4", "PAY-5", "PAY-6", "PAY-7"]);
        let writes = t.fake.seen().into_iter();
        let is_write = |x: &Seen| x.method != "GET" && !x.url.path().ends_with("bulkfetch");
        assert_eq!(writes.filter(is_write).count(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn a_conflict_shows_both_places() {
    let t = Together::with(backlog()).await;
    let status = json!({"id": "2", "name": "In Progress"});
    t.fake.edit(|data| data.set(1, "status", status));

    let moved = t.act(to_done(1)).await;

    let text = "PAY-1 was in To Do and is now in In Progress. Someone else moved it.";
    assert_eq!(moved, Failed(text.into()));
    assert_eq!(t.status(1), "In Progress");

    let t = Together::with(backlog()).await;
    t.fake.edit(|data| {
        data.issue(5).sprint = Some(2);
        let issue = data.remove(6);
        data.issues.push(issue);
    });
    let ranked = t.act(before(6, 4)).await;
    let planned = Together::with(backlog()).await;
    planned.fake.edit(|data| data.issue(5).sprint = Some(2));
    let planned = planned.act(plan(5, Some(1))).await;

    let text = "PAY-6 was in the backlog (before PAY-7) and is now in the backlog \
                (at the end). Someone else moved it.";
    assert_eq!(ranked, Failed(text.into()));
    assert_eq!(t.shown(None), ["PAY-4", "PAY-7", "PAY-6"]);
    let text = "PAY-5: Someone else moved it from the backlog to Sprint 2.";
    assert_eq!(planned, Failed(text.into()));
}

/// Only the place changed, so what follows says nothing about it.
#[tokio::test(start_paused = true)]
async fn a_refused_move_or_a_lost_rank_keeps_our_place() {
    let ours = ["PAY-6", "PAY-4", "PAY-5", "PAY-7"];
    let due = json!({"duedate": {
        "required": true, "hasDefaultValue": true, "name": "Due", "schema": {"type": "date"},
    }});
    for (action, loss) in [(to_done(6), None), (before(6, 5), Some(Loss::BeforeIt))] {
        let t = Together::with(backlog()).await;
        t.fake.edit(|data| {
            data.writes.lags = true;
            data.writes.ways[3].fields = due.clone();
        });
        t.act(before(6, 4)).await;
        t.fake.edit(|data| data.writes.loss = loss);

        let failed = t.act(action).await;

        assert!(matches!(failed, Failed(_)), "{failed:?}");
        assert_eq!(t.shown(None), ours);
        t.later().await;
        assert_eq!(t.shown(None), ours);
    }
}

#[tokio::test(start_paused = true)]
async fn our_place_stays_when_the_old_neighbors_leave() {
    let t = Together::with(backlog()).await;
    t.fake.edit(|data| data.writes.lags = true);
    t.act(before(6, 4)).await;

    // The lists know this, but still not our change.
    t.fake.edit(|data| {
        for number in [5, 7] {
            data.issue(number).sprint = Some(2);
        }
        for issue in data.lagging.iter_mut().flatten() {
            if [10_005, 10_007].contains(&issue.id) {
                issue.sprint = Some(2);
            }
        }
    });
    t.later().await;

    assert_eq!(t.shown(None), ["PAY-6", "PAY-4"]);
}

/// A list can lack the story for a moment, and then show it in the old place.
#[tokio::test(start_paused = true)]
async fn our_place_stays_when_a_list_lacks_the_story_for_a_moment() {
    let t = Together::with(backlog()).await;
    t.fake.edit(|data| data.writes.lags = true);
    t.act(before(6, 4)).await;

    let old = t.fake.edit(|data| {
        let old = data.lagging.clone();
        data.lagging
            .iter_mut()
            .for_each(|x| x.retain(|issue| issue.id != 10_006));
        old
    });
    t.after(10).await;
    t.fake.edit(|data| data.lagging = old);
    t.after(10).await;

    assert_eq!(t.shown(None), ["PAY-6", "PAY-4", "PAY-5", "PAY-7"]);
}

#[tokio::test(start_paused = true)]
async fn trouble_before_the_first_change_is_certain() {
    let t = Together::with(backlog()).await;
    let list = "/rest/software/1.0/board/7/backlog";
    t.fake.edit(|data| data.once(list, Reply::text(500, "")));

    let planned = t
        .act(Action::SetSprint {
            keys: vec![key(4), key(5)],
            sprint: Some(2),
        })
        .await;

    let text = "Jira has a problem (error 500). Try again later. Nothing was changed.";
    assert_eq!(planned, Failed(text.into()));
}

#[tokio::test(start_paused = true)]
async fn a_story_that_jira_moved_on_says_where_it_is() {
    let t = Together::with(backlog()).await;
    t.fake.edit(|data| {
        data.writes.meanwhile = Some(|data| {
            data.set(1, "status", json!({"id": "3", "name": "In Review"}));
        });
    });

    let moved = t.act(to_done(1)).await;

    let text = "Moved PAY-1 to Done, but it is now in In Review.";
    assert_eq!(moved, Done(text.into()));
    assert_eq!(t.status(1), "In Review");
    let offer = t.engine.undo_offer(t.me).expect("a change");
    assert_eq!(offer.what, "PAY-1 to In Review");
}

/// In the end it moved nothing.
#[tokio::test(start_paused = true)]
async fn a_story_that_jira_put_back_offers_no_undo() {
    let t = Together::with(backlog()).await;
    t.act(to_done(2)).await;
    let before = t.engine.undo_offer(t.me);
    assert!(before.is_some());
    t.fake.edit(|data| {
        data.writes.meanwhile = Some(|data| {
            data.set(1, "status", json!({"id": "1", "name": "To Do"}));
        });
    });

    let moved = t.act(to_done(1)).await;

    let text = "Moved PAY-1 to Done, but it is now in To Do.";
    assert_eq!(moved, Done(text.into()));
    assert_eq!(t.engine.undo_offer(t.me), before);
}

/// Jira's servers don't all know the same: the next answer can be older. The
/// board shows it, since someone else can have moved the story back.
#[tokio::test(start_paused = true)]
async fn a_list_can_fall_back_for_a_moment() {
    let t = Together::with(backlog()).await;
    let old = t.fake.edit(|data| {
        data.writes.lags = true;
        data.issues.clone()
    });
    t.act(before(6, 4)).await;
    t.fake.edit(|data| data.lagging = None);
    t.after(5).await;
    let ours = ["PAY-6", "PAY-4", "PAY-5", "PAY-7"];
    assert_eq!(t.shown(None), ours);

    t.fake.edit(|data| data.lagging = Some(old));
    t.after(5).await;
    assert_eq!(t.shown(None), ["PAY-4", "PAY-5", "PAY-6", "PAY-7"]);
    t.fake.edit(|data| data.lagging = None);
    t.after(5).await;
    assert_eq!(t.shown(None), ours);
}

/// Jira made the change, although its answer got lost.
#[tokio::test(start_paused = true)]
async fn a_plan_without_an_answer_keeps_its_place_as_well() {
    let mut data = backlog();
    data.add(9, Some(2));
    let t = Together::with(data).await;
    let old = t.fake.edit(|data| {
        data.writes.loss = Some(Loss::AfterIt);
        data.writes.lags = true;
        data.issues.clone()
    });

    let planned = t.act(plan(6, Some(2))).await;

    assert!(matches!(planned, Done(_)), "{planned:?}");
    let ours = ["PAY-3", "PAY-9", "PAY-6"];
    assert_eq!(t.shown(Some(2)), ours);
    // The list knows it, falls back once more, and knows it again.
    let old_place = ["PAY-3", "PAY-6", "PAY-9"];
    for (lagging, order) in [(None, ours), (Some(old), old_place), (None, ours)] {
        t.fake.edit(|data| data.lagging = lagging);
        t.after(5).await;
        assert_eq!(t.shown(Some(2)), order);
    }
}

/// Our order hides the old one for a while, so the board can't promise it.
#[tokio::test(start_paused = true)]
async fn an_unclear_undo_of_a_rank_promises_only_what_is_true() {
    let t = Together::with(backlog()).await;
    t.fake.edit(|data| data.writes.lags = true);
    t.act(before(6, 4)).await;
    t.fake.edit(|data| data.writes.loss = Some(Loss::AfterIt));

    let undone = t.act(t.latest_undo()).await;

    let Failed(why) = &undone else {
        panic!("{undone:?}");
    };
    let text = "It's unclear whether this worked. If it did, the board shows it soon.";
    assert!(why.ends_with(text), "{why}");
}
