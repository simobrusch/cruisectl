use super::fake::{Reply, after, failing};
use super::*;
use crate::ports::PortError;

#[tokio::test(start_paused = true)]
async fn move_shows_at_once() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));

    let task = t.start(move_to("PAY-142", "Done")).await;

    assert!(!task.is_finished());
    assert_eq!(t.column("PAY-142"), "Done");
    assert_eq!(t.pending(), ["PAY-142"]);

    let outcome = task.await.expect("act");
    assert_eq!(outcome, done("Moved PAY-142 to Done."));
    assert_eq!(t.column("PAY-142"), "Done");
    assert!(t.pending().is_empty());
    assert_eq!(t.fake.changes(), ["move PAY-142: In Progress > Done"]);
}

#[tokio::test(start_paused = true)]
async fn refused_move_goes_back() {
    let t = synced_engine().await;

    let outcome = t.act(move_to("PAY-133", "Done")).await;

    assert_eq!(outcome, failed("PAY-133 needs one more approval first."));
    assert_eq!(t.column("PAY-133"), "In Review");
    assert!(t.pending().is_empty());
}

#[tokio::test(start_paused = true)]
async fn changed_story_keeps_theirs() {
    let t = synced_engine().await;
    t.moved_elsewhere("PAY-142", "In Progress", "Done").await;

    let outcome = t.act(move_to("PAY-142", "In Review")).await;

    let text = "PAY-142 is now in Done. Someone else moved it.";
    assert_eq!(outcome, failed(text));
    assert_eq!(t.column("PAY-142"), "Done");
}

#[tokio::test(start_paused = true)]
async fn a_changed_rank_loads_the_new_place() {
    let t = synced_engine().await;
    let jira = &t.fake.world.jira;
    jira.rank(&key("PAY-161"), Some(&key("PAY-160")))
        .await
        .expect("rank");
    let now = "To Do".into();
    t.fake.on_change(failing(PortError::Changed { now }));

    let outcome = t.act(rank("PAY-160", None)).await;

    let text = "PAY-160 is now in To Do. Someone else moved it.";
    assert_eq!(outcome, failed(text));
    assert_eq!(t.ranked(None), ["PAY-161", "PAY-160"]);
}

#[tokio::test(start_paused = true)]
async fn unconfirmed_team_change_is_not_sent() {
    let t = synced_engine().await;
    let before = t.now();
    let cases = [
        (
            move_to("PAY-129", "Done"),
            "PAY-129 is Lena's story. Move it anyway?",
        ),
        (
            set_sprint(&["PAY-160"], Some(42)),
            "Move PAY-160 to Sprint 42? The whole team sees this.",
        ),
    ];

    for (action, question) in cases {
        let outcome = t.engine.act(t.me, 0, action, false).await;
        assert_eq!(outcome, asks(question));
    }

    assert!(t.fake.changes().is_empty());
    assert_eq!(t.column("PAY-129"), "In Review");
    assert!(t.now().log.is_empty());
    assert_eq!(t.now().revision, before.revision);
}

#[tokio::test(start_paused = true)]
async fn rank_and_sprint_show_at_once_and_match_jira() {
    let t = synced_engine().await;
    let cases = [
        (
            rank("PAY-151", Some("PAY-155")),
            "Moved PAY-151 before PAY-155.",
        ),
        (rank("PAY-155", None), "Moved PAY-155 to the end."),
        (
            set_sprint(&["PAY-161", "PAY-142"], Some(43)),
            "Moved 2 stories to Sprint 43.",
        ),
        (
            set_sprint(&["PAY-163"], None),
            "Moved PAY-163 to the backlog.",
        ),
    ];

    for (action, text) in cases {
        t.fake.on_change(after(5));
        let task = t.start(action).await;
        let shown = [None, Some(42), Some(43)].map(|sprint| t.ranked(sprint));

        assert_eq!(task.await.expect("act"), done(text));

        for (sprint, shown) in [None, Some(42), Some(43)].into_iter().zip(shown) {
            assert_eq!(shown, t.ranked_in_jira(sprint).await, "{text}");
            assert_eq!(shown, t.ranked(sprint), "{text}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn only_what_touches_a_changing_story_is_held_up() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let first = t.start(move_to("PAY-142", "Done")).await;
    t.fake.on_change(Reply::default());

    let neighbour = t.act(rank("PAY-151", Some("PAY-142"))).await;
    let other_story = t.act(move_to("PAY-151", "Done")).await;

    let busy = failed("PAY-142 is still being changed. Try again in a moment.");
    assert_eq!(neighbour, busy);
    assert_eq!(other_story, done("Moved PAY-151 to Done."));
    assert!(!first.is_finished());
    assert_eq!(first.await.expect("act"), done("Moved PAY-142 to Done."));
    assert_eq!(t.fake.changes().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn an_impossible_change_is_not_sent() {
    let t = synced_engine().await;

    let unknown = t.act(move_to("PAY-999", "Done")).await;
    let empty = t.act(set_sprint(&[], None)).await;
    let neighbour = t.act(rank("PAY-142", Some("PAY-998"))).await;
    let itself = t.act(rank("PAY-142", Some("PAY-142"))).await;
    let elsewhere = t.act(rank("PAY-142", Some("PAY-163"))).await;

    assert_eq!(unknown, failed("Can't find PAY-999."));
    assert_eq!(empty, failed("No story was chosen."));
    assert_eq!(neighbour, failed("Can't find PAY-998."));
    assert_eq!(elsewhere, failed("PAY-163 is in another list."));
    assert_eq!(itself, failed("Can't rank PAY-142 before itself."));
    assert!(t.fake.changes().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_action_finishes_although_its_client_left() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let task = t.start(move_to("PAY-142", "Done")).await;

    task.abort();
    t.engine.forget_client(t.me);
    wait_ms(6_000).await;

    assert_eq!(t.column("PAY-142"), "Done");
    assert!(t.pending().is_empty());
    assert_eq!(t.now().log.len(), 1);
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}
