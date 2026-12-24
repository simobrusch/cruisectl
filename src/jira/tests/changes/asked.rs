//! What the user reads and is asked, with the engine around the changes.

use std::time::Duration;

use tokio::time::advance;

use super::together::{Together, backlog, before, to_done};
use super::*;
use crate::domain::{Action, FieldAnswer};
use crate::protocol::ActionOutcome::{self, Done, Failed};

/// Between two sprints, the stories are still in a backlog.
#[tokio::test(start_paused = true)]
async fn without_a_sprint_at_the_moment_the_backlog_keeps_its_name() {
    let mut data = backlog();
    data.sprints.clear();
    let t = Together::with(data).await;
    t.fake.edit(|data| {
        let issue = data.remove(6);
        data.issues.push(issue);
    });

    let ranked = t.act(before(6, 4)).await;

    let text = "PAY-6 was in the backlog (before PAY-7) and is now in the backlog \
                (at the end). Someone else moved it.";
    assert_eq!(ranked, Failed(text.into()));
}

/// The old order that is left of a list that couldn't be read is no news.
#[tokio::test(start_paused = true)]
async fn a_list_that_was_not_read_tells_nothing_about_our_changes() {
    let list = "/rest/software/1.0/board/7/backlog";
    let t = Together::with(backlog()).await;
    t.fake.edit(|data| data.writes.lags = true);
    let old = ["PAY-4", "PAY-5", "PAY-6", "PAY-7"];
    t.act(before(6, 4)).await;
    let first = t.fake.edit(|data| data.issues.clone());
    let back = Action::Rank {
        key: key(6),
        before: Some(key(7)),
    };
    assert!(matches!(t.act(back).await, Done(_)));
    assert_eq!(t.shown(None), old);

    t.fake.edit(|data| {
        data.broken.insert(list.into(), Reply::text(500, ""));
    });
    t.after(5).await;
    // This one has our first change, but not yet the second.
    t.fake.edit(|data| {
        data.broken.clear();
        data.lagging = Some(first);
    });
    t.after(10).await;

    assert_eq!(t.shown(None), old);
}

/// Jira can have several ways back and want to know more, as on the way there.
#[tokio::test(start_paused = true)]
async fn an_undo_can_ask_for_the_way_and_for_a_reason() {
    let mut data = backlog();
    let reason = json!({"customfield_2": {
        "required": true, "name": "Reason", "schema": {"type": "string"},
    }});
    data.writes.ways.extend([
        way("51", "Reopen", Some("4"), ("1", "To Do")),
        Way {
            fields: reason,
            ..way("61", "Send back", Some("4"), ("1", "To Do"))
        },
    ]);
    let t = Together::with(data).await;
    t.act(to_done(1)).await;

    let undo = |via: &str, value: Option<&str>| Action::Undo {
        change: 0,
        via: Some(via.into()),
        fields: value
            .map(|value| FieldAnswer {
                id: "customfield_2".into(),
                value: value.into(),
            })
            .into_iter()
            .collect(),
    };
    let asked = t.act(t.latest_undo()).await;
    let ActionOutcome::Choose { options, .. } = asked else {
        panic!("{asked:?}");
    };
    let ways: Vec<&str> = options.iter().map(|x| x.via.as_str()).collect();
    assert_eq!(ways, ["51@4", "61@4"]);
    let asked = t.act(undo("61@4", None)).await;
    assert!(matches!(asked, ActionOutcome::NeedsFields(_)), "{asked:?}");
    // It pauses all requests, so this one isn't sent.
    t.fake.edit(|data| {
        let ways = "/rest/api/3/issue/10001/transitions";
        data.once(ways, Reply::error(429, "").header("Retry-After", "60"));
    });
    let busy = t.act(undo("61@4", Some("Not yet"))).await;
    assert!(matches!(busy, ActionOutcome::Busy(_)), "{busy:?}");
    advance(Duration::from_secs(61)).await;
    let undone = t.act(undo("61@4", Some("Not yet"))).await;

    assert_eq!(undone, Done("Undone: moved PAY-1 to To Do.".into()));
    assert_eq!(t.status(1), "To Do");
}
