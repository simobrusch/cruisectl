use super::fake::{Reply, after, failing};
use super::*;
use crate::domain::Spot;
use crate::ports::{Place, PortError};

const BACK: &str = "Undone: moved PAY-142 to In Progress.";

#[tokio::test(start_paused = true)]
async fn undo_of_a_move_restores_the_column_once() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;

    assert_eq!(t.undo().await, done(BACK));

    assert_eq!(t.column("PAY-142"), "In Progress");
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
    assert_eq!(t.fake.changes().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn undo_of_a_rank_restores_the_place() {
    let t = synced_engine().await;
    let before = t.ranked(Some(42));
    for action in [
        rank("PAY-151", Some("PAY-155")),
        rank("PAY-155", None),
        rank("PAY-130", Some("PAY-157")),
    ] {
        t.act(action).await;
    }
    assert_ne!(t.ranked(Some(42)), before);

    for _ in 0..3 {
        assert!(matches!(t.undo().await, Done(_)));
    }

    assert_eq!(t.ranked(Some(42)), before);
    assert_eq!(t.ranked_in_jira(Some(42)).await, before);
}

#[tokio::test(start_paused = true)]
async fn undo_of_a_sprint_change_restores_sprint_and_rank() {
    let t = synced_engine().await;
    let lists = [None, Some(42), Some(43)];
    let before = lists.map(|sprint| t.ranked(sprint));
    let names = ["PAY-155", "PAY-157", "PAY-163", "PAY-160", "PAY-130"];
    t.act(set_sprint(&names, Some(43))).await;

    let outcome = t.undo().await;

    let text = "Undone: moved 4 stories to where they were.";
    assert_eq!(outcome, done(text));
    assert_eq!(lists.map(|sprint| t.ranked(sprint)), before);
    for (sprint, before) in lists.into_iter().zip(before) {
        assert_eq!(t.ranked_in_jira(sprint).await, before);
    }
}

#[tokio::test(start_paused = true)]
async fn a_client_only_undoes_its_own_changes() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;

    let other = t.engine.act(Uuid::new_v4(), 0, t.latest_undo(), true).await;

    assert_eq!(other, failed(NOTHING_TO_UNDO));
    assert_eq!(t.column("PAY-142"), "Done");
}

#[tokio::test(start_paused = true)]
async fn a_forgotten_client_has_nothing_to_undo() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;

    t.engine.forget_client(t.me);

    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

#[tokio::test(start_paused = true)]
async fn undo_after_someone_else_moved_the_story_is_refused() {
    for synced in [false, true] {
        let t = synced_engine().await;
        t.act(move_to("PAY-142", "Done")).await;
        t.moved_elsewhere("PAY-142", "Done", "In Review").await;
        if synced {
            t.engine.sync().await;
        }

        let outcome = t.undo().await;

        let text = "PAY-142 was in Done and is now in In Review, so this can't be undone.";
        assert_eq!(outcome, failed(text));
        assert_eq!(t.column("PAY-142"), "In Review");
        assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
    }
}

#[tokio::test(start_paused = true)]
async fn undo_keeps_the_rank_or_sprint_that_someone_else_chose() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-160"], Some(43))).await;
    t.act(rank("PAY-151", Some("PAY-155"))).await;
    t.elsewhere(rank("PAY-151", None)).await;
    t.elsewhere(set_sprint(&["PAY-160"], Some(42))).await;
    t.engine.sync().await;
    let sent = t.fake.changes().len();

    let rank = t.undo().await;
    let sprint = t.undo().await;

    let text = "PAY-151 was in Sprint 42 (before PAY-155) and is now in Sprint 42 (before PAY-160). \
                Someone else moved it.";
    assert_eq!(rank, failed(text));
    let text = "PAY-160 was in Sprint 43 and is now in Sprint 42. Someone else moved it.";
    assert_eq!(sprint, failed(text));
    assert_eq!(t.fake.changes().len(), sent);
}

#[tokio::test(start_paused = true)]
async fn a_new_neighbor_does_not_block_the_undo_of_a_rank() {
    let t = synced_engine().await;
    t.act(rank("PAY-160", None)).await;
    t.elsewhere(set_sprint(&["PAY-163"], None)).await;
    t.engine.sync().await;

    assert!(matches!(t.undo().await, Done(_)));

    assert_eq!(t.ranked(None), ["PAY-160", "PAY-161", "PAY-163"]);
}

#[tokio::test(start_paused = true)]
async fn a_change_that_moved_nothing_is_not_undoable() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "In Progress")).await;
    t.act(rank("PAY-142", Some("PAY-151"))).await;
    t.act(rank("PAY-130", None)).await;
    t.act(set_sprint(&["PAY-142", "PAY-142"], Some(42))).await;

    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

#[tokio::test(start_paused = true)]
async fn undo_asks_the_same_question() {
    let t = synced_engine().await;
    let cases = [
        (
            move_to("PAY-129", "Done"),
            "PAY-129 is Lena's story. Move it anyway?",
        ),
        (
            set_sprint(&["PAY-142"], None),
            "Undo: move PAY-142 back to Sprint 42? The whole team sees this.",
        ),
    ];

    for (action, question) in cases {
        t.act(action).await;
        let sent = t.fake.changes().len();

        let asked = t.engine.act(t.me, 0, t.latest_undo(), false).await;

        assert_eq!(asked, asks(question));
        assert_eq!(t.fake.changes().len(), sent);
        assert!(matches!(t.undo().await, Done(_)));
    }
}

#[tokio::test(start_paused = true)]
async fn one_question_names_the_stories_from_both_places() {
    let t = synced_engine().await;
    let lists = LISTS.map(|sprint| t.ranked(sprint));
    t.act(set_sprint(&["PAY-160", "PAY-163"], Some(42))).await;
    let sent = t.fake.changes().len();

    let undo = t.latest_undo();
    let asked = t.engine.act(t.me, 7, undo.clone(), false).await;

    let text = "Undo: move PAY-160 back to the backlog and PAY-163 back to Sprint 43? The whole team sees this.";
    assert_eq!(asked, asks(text));
    assert_eq!(t.fake.changes().len(), sent);
    // Its yes is for this change, whatever came after it.
    t.act(move_to("PAY-142", "Done")).await;
    let undone = t.engine.act(t.me, 7, undo, true).await;
    assert!(matches!(undone, Done(_)), "{undone:?}");
    assert_eq!(LISTS.map(|sprint| t.ranked(sprint)), lists);
    assert_eq!(t.column("PAY-142"), "Done");
}

#[tokio::test(start_paused = true)]
async fn undo_waits_for_the_change_before_it() {
    let t = synced_engine().await;
    t.act(move_to("PAY-151", "Done")).await;
    t.fake.on_change(after(5));
    let task = t.start(move_to("PAY-142", "Done")).await;

    let early = t.start(t.latest_undo()).await;

    assert_eq!(t.column("PAY-142"), "In Progress");
    assert_eq!(t.fake.changes().len(), 2);
    task.await.expect("act");
    assert_eq!(early.await.expect("act"), done(BACK));
    assert_eq!(t.column("PAY-151"), "Done");
}

#[tokio::test(start_paused = true)]
async fn undo_follows_the_order_of_the_actions_not_of_the_answers() {
    let t = synced_engine().await;
    t.fake.on_change(after(9));
    let slow = t.start(move_to("PAY-151", "Done")).await;
    t.fake.on_change(Reply::default());
    t.act(rank("PAY-142", None)).await;
    slow.await.expect("act");

    let first = t.undo().await;

    let Done(text) = first else {
        panic!("{first:?}")
    };
    assert!(text.starts_with("Undone: moved PAY-142 "), "{text}");
}

#[tokio::test(start_paused = true)]
async fn a_refused_undo_can_be_tried_again() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;
    t.fake
        .on_change(failing(PortError::Refused("Not now.".into())));

    assert_eq!(t.undo().await, failed("Not now."));

    assert_eq!(t.column("PAY-142"), "Done");
    t.fake.on_change(Reply::default());
    assert_eq!(t.undo().await, done(BACK));
}

#[tokio::test(start_paused = true)]
async fn a_half_finished_undo_shows_what_jira_took() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155"], Some(43))).await;
    t.fake.on_change(after(5));
    let task = t.start(t.latest_undo()).await;
    // The first call has started; the second one will be refused.
    t.fake.on_change(failing(PortError::Offline));

    let outcome = task.await.expect("act");

    assert_eq!(
        outcome,
        failed(
            "Only partly undone. You're offline. Done: PAY-155 to Sprint 42. Not done: PAY-155 before PAY-157."
        )
    );
    let shown = t.ranked(Some(42));
    assert_eq!(shown, t.ranked_in_jira(Some(42)).await);
    assert_eq!(shown.last().map(String::as_str), Some("PAY-155"));
    assert!(t.pending().is_empty());

    t.engine.sync().await;
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

#[tokio::test(start_paused = true)]
async fn only_the_last_20_changes_can_be_undone() {
    let t = synced_engine().await;
    for _ in 0..11 {
        t.act(move_to("PAY-142", "Done")).await;
        t.act(move_to("PAY-142", "In Progress")).await;
    }

    for number in 1..=20 {
        assert!(matches!(t.undo().await, Done(_)), "{number}");
    }

    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

/// Jira picks a status of the target column. Going back means the exact old one.
#[tokio::test(start_paused = true)]
async fn an_undo_expects_the_status_that_the_move_set() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        lands_in: Some("Released"),
        ..after(5)
    });
    let task = t.start(move_to("PAY-142", "Done")).await;
    assert_eq!(t.status("PAY-142"), "Done", "the first one of the column");

    assert_eq!(task.await.expect("act"), done("Moved PAY-142 to Done."));
    assert_eq!(t.status("PAY-142"), "Released");
    t.fake.on_change(Reply::default());
    assert_eq!(t.undo().await, done(BACK));

    let [Call::Move(there), Call::Move(back)] = &t.fake.sent()[..] else {
        panic!("{:?}", t.fake.sent())
    };
    assert_eq!(there.id, issue("PAY-142"));
    assert_eq!(there.expected, status("In Progress").id);
    assert_eq!(there.to, ["Done", "Released"].map(|name| status(name).id));
    assert_eq!(back.expected, status("Released").id);
    assert_eq!(back.to, [status("In Progress").id]);
    assert_eq!(t.status("PAY-142"), "In Progress");
}

#[tokio::test(start_paused = true)]
async fn an_undo_of_a_rank_expects_the_place_that_the_rank_made() {
    let t = synced_engine().await;
    t.act(rank("PAY-151", Some("PAY-157"))).await;

    assert!(matches!(t.undo().await, Done(_)));

    let [Call::Rank(there), Call::Rank(back)] = &t.fake.sent()[..] else {
        panic!("{:?}", t.fake.sent())
    };
    let spot = |previous, next| Spot {
        sprint: Some(42),
        previous: Some(key(previous)),
        next: Some(key(next)),
    };
    assert_eq!(there.id, issue("PAY-151"));
    assert_eq!(there.expected, spot("PAY-142", "PAY-148"));
    assert_eq!(there.place, Place::Before(key("PAY-157")));
    assert_eq!(back.expected, spot("PAY-155", "PAY-157"));
    assert_eq!(back.place, Place::Before(key("PAY-148")));
}

/// The change of PAY-161 waits for the same one as that of PAY-160, and an undo
/// would not know where it goes.
#[tokio::test(start_paused = true)]
async fn an_undo_drops_all_that_waits_for_the_change_it_undoes() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let first = t.start(set_sprint(&["PAY-160", "PAY-161"], Some(42))).await;
    t.fake.on_change(Reply::default());
    t.start(set_sprint(&["PAY-161"], Some(43))).await;
    t.start(move_to("PAY-160", "Done")).await;

    let undone = t.undo().await;

    assert!(matches!(undone, Done(_)), "{undone:?}");
    assert!(matches!(first.await.expect("act"), Done(_)));
    assert_eq!(t.fake.changes().len(), 2, "there and back");
    assert_eq!(t.ranked(None), ["PAY-160", "PAY-161"]);
}
