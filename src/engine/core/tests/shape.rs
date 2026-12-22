//! What goes to Jira and comes back: statuses, neighbors, and refusals of
//! single stories.

use super::fake::{Reply, after, failing};
use super::*;
use crate::domain::{Choice, FieldAnswer, FieldAsk};
use crate::ports::{Moving, Place, PortError};

const TWO: [&str; 2] = ["PAY-160", "PAY-161"];

fn refusing(names: &'static [&'static str]) -> Reply {
    Reply {
        refuses: names,
        ..Reply::default()
    }
}

#[tokio::test(start_paused = true)]
async fn a_refused_story_goes_back_and_the_others_stay() {
    let t = synced_engine().await;
    t.fake.on_change(refusing(&["PAY-161"]));

    let outcome = t.act(set_sprint(&TWO, Some(43))).await;

    let text = "PAY-161: It is locked. Moved PAY-160 to Sprint 43.";
    assert_eq!(outcome, failed(text));
    assert_eq!(t.ranked(Some(43)), ["PAY-163", "PAY-164", "PAY-160"]);
    assert_eq!(t.ranked(None), ["PAY-161"]);
    assert!(t.pending().is_empty());
    assert_eq!(t.now().log[0].result, text);
    assert_eq!(t.fetches(), 2, "it may be somewhere else by now");

    t.fake.on_change(Reply::default());
    let undone = t.undo().await;
    assert_eq!(undone, done("Undone: moved PAY-160 to the backlog."));
    assert_eq!(t.ranked(None), TWO);
}

#[tokio::test(start_paused = true)]
async fn if_all_stories_are_refused_nothing_can_be_undone() {
    let t = synced_engine().await;
    t.fake.on_change(refusing(&TWO));

    let outcome = t.act(set_sprint(&TWO, Some(43))).await;

    assert_eq!(outcome, failed("PAY-160, PAY-161: It is locked."));
    assert_eq!(t.ranked(None), TWO);
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

/// The refused story marked the old place of the one before it.
#[tokio::test(start_paused = true)]
async fn an_undo_goes_on_without_the_refused_stories() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155", "PAY-157"], Some(43))).await;
    t.fake.on_change(refusing(&["PAY-157"]));

    let outcome = t.undo().await;

    let text = "PAY-157: It is locked. Undone: moved PAY-155 to Sprint 42.";
    assert_eq!(outcome, failed(text));
    assert_eq!(t.fake.changes()[2..], ["rank PAY-155: PAY-158"]);
    assert_eq!(t.ranked(Some(42))[..2], ["PAY-155", "PAY-158"]);
    t.assert_order_as_in_jira("after the undo").await;
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

/// The check finds the last step done, but one story was still refused.
#[tokio::test(start_paused = true)]
async fn a_lost_answer_does_not_hide_a_refusal() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155", "PAY-157"], Some(43))).await;
    t.fake.on_change(Reply {
        delay: Duration::from_secs(5),
        ..refusing(&["PAY-157"])
    });
    let undo = t.start(Action::Undo).await;
    wait_ms(1).await;
    t.fake.on_change(after(60));

    let outcome = undo.await.expect("act");

    let text = "PAY-157: It is locked. Undone: moved PAY-155 to Sprint 42.";
    assert_eq!(outcome, failed(text));
    assert_eq!(t.now().log[0].result, text);
}

/// Named together with what happened to the rest of the undo.
#[tokio::test(start_paused = true)]
async fn a_later_failure_does_not_hide_a_refusal() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155", "PAY-157"], Some(43))).await;
    t.fake.on_change(Reply {
        delay: Duration::from_secs(5),
        ..refusing(&["PAY-157"])
    });
    let undo = t.start(Action::Undo).await;
    wait_ms(1).await;
    t.fake
        .on_change(failing(PortError::Refused("Not allowed.".into())));

    let outcome = undo.await.expect("act");

    let text = "PAY-157: It is locked. Only partly undone. Not allowed. \
        Done: PAY-155 to Sprint 42. Not done: PAY-155 before PAY-158.";
    assert_eq!(outcome, failed(text));
}

#[tokio::test(start_paused = true)]
async fn an_undo_that_is_refused_as_a_whole_can_be_tried_again() {
    let t = synced_engine().await;
    t.act(set_sprint(&TWO, Some(43))).await;
    t.fake.on_change(refusing(&TWO));

    assert_eq!(t.undo().await, failed("PAY-160, PAY-161: It is locked."));

    t.fake.on_change(Reply::default());
    assert!(matches!(t.undo().await, Done(_)));
    assert_eq!(t.ranked(None), TWO);
}

/// Only what builds on a refused story is dropped.
#[tokio::test(start_paused = true)]
async fn what_waits_for_a_story_that_moved_goes_on() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        delay: Duration::from_secs(5),
        ..refusing(&["PAY-161"])
    });
    let both = t.start(set_sprint(&TWO, Some(43))).await;
    t.fake.on_change(Reply::default());
    let moved = t.start(move_to("PAY-160", "In Review")).await;
    let refused = t.start(move_to("PAY-161", "In Review")).await;

    both.await.expect("act");

    let moved = moved.await.expect("act");
    assert_eq!(moved, done("Moved PAY-160 to In Review."));
    let text = "PAY-161: the next change wasn't sent, because the one before it wasn't confirmed.";
    assert_eq!(refused.await.expect("act"), failed(text));
    assert_eq!(t.column("PAY-161"), "To Do");
}

/// It was asked for both stories, but only one of them has to go back.
#[tokio::test(start_paused = true)]
async fn an_undo_that_waits_takes_back_what_was_not_refused() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        delay: Duration::from_secs(5),
        ..refusing(&["PAY-161"])
    });
    let both = t.start(set_sprint(&TWO, Some(43))).await;
    t.fake.on_change(Reply::default());
    let undo = t.start(Action::Undo).await;

    both.await.expect("act");

    let undone = undo.await.expect("act");
    assert_eq!(undone, done("Undone: moved PAY-160 to the backlog."));
    assert_eq!(t.ranked(None), TWO);
    t.assert_order_as_in_jira("after the undo").await;
}

/// Someone else moved the story, which only the refusal told us.
#[tokio::test(start_paused = true)]
async fn a_refused_story_is_shown_where_jira_has_it() {
    let t = synced_engine().await;
    t.elsewhere(set_sprint(&["PAY-161"], Some(42))).await;

    let outcome = t.act(set_sprint(&TWO, Some(43))).await;

    let text = "PAY-161: It changed in the meantime. It is now in Sprint 42. \
        Moved PAY-160 to Sprint 43.";
    assert_eq!(outcome, failed(text));
    assert_eq!(t.story("PAY-161").sprint, Some(42));
    t.assert_order_as_in_jira("after the refusal").await;

    t.elsewhere(set_sprint(&["PAY-161"], None)).await;
    let alone = t.act(set_sprint(&["PAY-161"], Some(43))).await;

    let text = "PAY-161: It changed in the meantime. It is now in the backlog.";
    assert_eq!(alone, failed(text));
    assert_eq!(t.story("PAY-161").sprint, None);
}

#[tokio::test(start_paused = true)]
async fn a_change_of_sprints_names_the_old_one_of_each_story() {
    let t = synced_engine().await;

    t.act(set_sprint(&["PAY-155", "PAY-160"], Some(43))).await;

    let [Call::Sprint(change)] = &t.fake.sent()[..] else {
        panic!("{:?}", t.fake.sent())
    };
    let moving = |name: &str, expected| Moving {
        id: issue(name),
        key: key(name),
        expected,
    };
    let stories = [moving("PAY-155", Some(42)), moving("PAY-160", None)];
    assert_eq!(change.stories, stories);
    assert_eq!(change.to, Some(43));
}

#[tokio::test(start_paused = true)]
async fn the_last_place_is_after_the_last_story() {
    let t = synced_engine().await;

    let last = t.act(rank("PAY-163", None)).await;

    assert_eq!(last, done("Moved PAY-163 to the end."));
    let [Call::Rank(change)] = &t.fake.sent()[..] else {
        panic!("{:?}", t.fake.sent())
    };
    assert_eq!(change.place, Place::After(key("PAY-164")));
    assert_eq!(t.ranked_in_jira(Some(43)).await, ["PAY-164", "PAY-163"]);

    t.elsewhere(set_sprint(&["PAY-164"], None)).await;
    t.engine.sync().await;
    let alone = t.act(rank("PAY-163", None)).await;

    assert_eq!(alone, done("Moved PAY-163 to the end."));
    assert_eq!(t.fake.sent().len(), 1, "there is no story to put it after");
}

/// The board showed another status of that column while the move was waiting.
#[tokio::test(start_paused = true)]
async fn a_waiting_move_starts_from_the_status_that_jira_picked() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        lands_in: Some("Released"),
        ..after(5)
    });
    let first = t.start(move_to("PAY-142", "Done")).await;
    t.fake.on_change(Reply::default());
    let second = t.start(move_to("PAY-142", "In Review")).await;

    first.await.expect("act");

    let second = second.await.expect("act");
    assert_eq!(second, done("Moved PAY-142 to In Review."));
    let [_, Call::Move(change)] = &t.fake.sent()[..] else {
        panic!("{:?}", t.fake.sent())
    };
    assert_eq!(change.expected, status("Released").id);
}

/// Nobody heard which status Jira picked, but the check finds the story in the
/// right column.
#[tokio::test(start_paused = true)]
async fn a_lost_answer_is_recognized_in_any_status_of_the_column() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        lands_in: Some("Released"),
        ..after(60)
    });

    let moved = t.act(move_to("PAY-142", "Done")).await;

    assert_eq!(moved, done("Moved PAY-142 to Done."));
    t.fake.on_change(Reply::default());
    assert!(matches!(t.undo().await, Done(_)));
    assert_eq!(t.fake.changes()[1], "move PAY-142: Released > In Progress");
}

/// The check shows the status, so what waits can start from it.
#[tokio::test(start_paused = true)]
async fn a_waiting_move_starts_from_the_status_that_a_check_found() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        lands_in: Some("Released"),
        ..after(60)
    });
    let first = t.start(move_to("PAY-142", "Done")).await;
    t.fake.on_change(Reply::default());
    let second = t.start(move_to("PAY-142", "In Review")).await;

    assert_eq!(first.await.expect("act"), done("Moved PAY-142 to Done."));

    let second = second.await.expect("act");
    assert_eq!(second, done("Moved PAY-142 to In Review."));
    assert_eq!(t.fake.changes()[1], "move PAY-142: Released > In Review");
}

/// Of two clients, so that no move replaces the other one.
#[tokio::test(start_paused = true)]
async fn only_the_next_waiting_move_starts_from_the_picked_status() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        lands_in: Some("Released"),
        ..after(5)
    });
    let first = t.start(move_to("PAY-142", "Done")).await;
    t.fake.on_change(Reply::default());
    let mut waiting = Vec::new();
    for (number, to) in ["In Review", "Done", "To Do"].into_iter().enumerate() {
        let (engine, client) = (t.engine.clone(), Uuid::from_u128(number as u128));
        let action = move_to("PAY-142", to);
        let act = async move { engine.act(client, 0, action, true).await };
        waiting.push(tokio::spawn(act));
        wait_ms(1).await;
    }

    first.await.expect("act");

    for (task, to) in waiting.into_iter().zip(["In Review", "Done", "To Do"]) {
        let moved = done(&format!("Moved PAY-142 to {to}."));
        assert_eq!(task.await.expect("act"), moved);
    }
}

/// The demo asks for a resolution on the way to Done.
#[tokio::test(start_paused = true)]
async fn an_undo_that_needs_an_answer_is_dropped_and_says_what_to_do() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-160"], Some(43))).await;
    let answer = FieldAnswer {
        id: "resolution".into(),
        value: "1".into(),
    };
    for (to, fields) in [("Done", vec![answer]), ("To Do", Vec::new())] {
        let action = Action::MoveStory {
            key: key("PAY-148"),
            to: status(to).id,
            via: None,
            fields,
        };
        assert!(matches!(t.act(action).await, Done(_)));
    }

    let text = "Jira needs more for this: Resolution. An undo can't ask you for that, \
        so move PAY-148 to Done in Jira. Nothing was changed.";
    assert_eq!(t.undo().await, failed(text));
    assert_eq!(t.now().log[0].result, text);
    assert_eq!(t.status("PAY-148"), "To Do");

    // The older ones have their turn. The next one would need that move first.
    let text = "PAY-148 is now in To Do. Someone else moved it.";
    assert_eq!(t.undo().await, failed(text));
    assert!(matches!(t.undo().await, Done(_)));
    assert_eq!(t.ranked(None), TWO);
}

#[tokio::test(start_paused = true)]
async fn several_ways_or_missing_fields_put_the_card_back() {
    let way = |via: &str, label: &str| Choice {
        via: via.into(),
        label: label.into(),
    };
    let options = vec![way("31", "Approve"), way("41", "Skip the\nreview")];
    let field = FieldAsk {
        id: "resolution".into(),
        name: "Resolution".into(),
        options: Vec::new(),
    };
    let cases = [
        (
            PortError::Choose(options.clone()),
            ActionOutcome::Choose {
                question: "Which way should PAY-142 go to Done?".into(),
                options,
            },
            "Jira knows several ways: Approve, Skip the review. Nothing was changed.",
        ),
        (
            PortError::NeedsFields(vec![field.clone()]),
            ActionOutcome::NeedsFields(vec![field]),
            "Jira needs more for this: Resolution. Nothing was changed.",
        ),
    ];
    for (error, outcome, logged) in cases {
        let t = synced_engine().await;
        t.fake.on_change(Reply {
            delay: Duration::from_secs(5),
            ..failing(error)
        });
        let task = t.start(move_to("PAY-142", "Done")).await;
        let next = t.start(set_sprint(&["PAY-142"], None)).await;

        assert_eq!(task.await.expect("act"), outcome);

        assert_eq!(t.column("PAY-142"), "In Progress");
        assert!(matches!(next.await.expect("act"), Failed(_)));
        assert!(t.pending().is_empty());
        assert_eq!(t.now().log[0].result, logged);
        assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
    }
}

#[tokio::test(start_paused = true)]
async fn the_chosen_way_and_the_answers_reach_jira() {
    let t = synced_engine().await;
    let answer = FieldAnswer {
        id: "resolution".into(),
        value: "1".into(),
    };
    let action = Action::MoveStory {
        key: key("PAY-148"),
        to: status("Released").id,
        via: Some("31".into()),
        fields: vec![answer.clone()],
    };

    assert_eq!(t.act(action).await, done("Moved PAY-148 to Done."));

    let [Call::Move(change)] = &t.fake.sent()[..] else {
        panic!("{:?}", t.fake.sent())
    };
    assert_eq!(change.via.as_deref(), Some("31"));
    assert_eq!(change.fields, [answer]);
    assert_eq!(change.to, ["Done", "Released"].map(|name| status(name).id));
}
