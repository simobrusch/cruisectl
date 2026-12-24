//! Changes that Jira took only in part, or perhaps.

use super::fake::{Reply, after, failing, panicking};
use super::*;
use crate::ports::PortError;

const TWO: [&str; 2] = ["PAY-160", "PAY-161"];

fn taking(takes: usize, error: PortError) -> Reply {
    Reply {
        takes,
        ..failing(error)
    }
}

#[tokio::test(start_paused = true)]
async fn a_half_taken_sprint_change_shows_what_jira_has() {
    let cases = [
        (
            PortError::Other("Jira is confused.".into()),
            "Jira is confused.",
        ),
        (
            PortError::NoAnswer("The connection broke.".into()),
            "The connection broke.",
        ),
    ];
    for (error, why) in cases {
        let t = synced_engine().await;
        t.fake.on_change(taking(1, error));

        let outcome = t.act(set_sprint(&TWO, Some(43))).await;

        let text = format!(
            "PAY-160, PAY-161: {why} Some stories may have moved. \
             The board shows what Jira says now."
        );
        assert_eq!(outcome, failed(&text));
        assert_eq!(t.ranked(Some(43)), ["PAY-163", "PAY-164", "PAY-160"]);
        assert_eq!(t.ranked(None), ["PAY-161"]);
        assert!(t.pending().is_empty());

        // Jira answered the sync, so the engine is not offline. Only the
        // story that moved goes back.
        t.fake.on_change(Reply::default());
        let undone = t.undo().await;
        assert_eq!(undone, done("Undone: moved PAY-160 to the backlog."));
        assert_eq!(t.ranked(None), TWO);
    }
}

/// The port promises that, also for several stories.
#[tokio::test(start_paused = true)]
async fn after_any_other_error_nothing_was_changed() {
    let busy = PortError::Busy {
        until: "2026-01-02T03:04:00Z".parse().expect("a time"),
    };
    let cases = [
        (
            PortError::Refused("They are locked.".into()),
            "They are locked.",
        ),
        (
            PortError::NotSent("Jira is too slow.".into()),
            "Jira is too slow. Nothing was changed.",
        ),
        (
            busy,
            "The service is busy. Try again after 03:04 UTC. Nothing was changed.",
        ),
        (PortError::Offline, OFFLINE),
    ];
    for (error, text) in cases {
        let t = synced_engine().await;
        t.fake.on_change(failing(error));

        let outcome = t.act(set_sprint(&TWO, Some(43))).await;

        assert_eq!(outcome, failed(text));
        assert_eq!(t.ranked(None), TWO);
        assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
    }
}

#[tokio::test(start_paused = true)]
async fn a_half_taken_change_without_a_check_asks_to_sync() {
    let t = synced_engine().await;
    t.fake
        .on_change(taking(1, PortError::Other("Jira is confused.".into())));
    t.fake.on_fetch(failing(PortError::Offline));

    let outcome = t.act(set_sprint(&TWO, Some(43))).await;

    let text = "PAY-160, PAY-161: Jira is confused. Some stories may have moved. Sync to check.";
    assert_eq!(outcome, failed(text));
    assert_eq!(t.now().problems, ["You're offline."]);
    assert_eq!(t.act(move_to("PAY-142", "Done")).await, failed(OFFLINE));
}

#[tokio::test(start_paused = true)]
async fn many_stories_without_an_answer_are_counted() {
    let t = synced_engine().await;
    let names = t.ranked(Some(42));
    let names: Vec<&str> = names[..8].iter().map(String::as_str).collect();
    t.fake.on_change(after(30));
    t.fake.on_fetch(failing(PortError::Offline));

    let outcome = t.act(set_sprint(&names, Some(43))).await;

    let text = "8 stories: Jira didn't answer. Some stories may have moved. Sync to check.";
    assert_eq!(outcome, failed(text));
    let target = t.now().log[0].target.clone();
    assert_eq!(target, Some(names.join(", ")));
}

#[tokio::test(start_paused = true)]
async fn an_unknown_error_is_checked_with_jira() {
    let t = synced_engine().await;
    let lost = || failing(PortError::Other("The connection broke.".into()));
    t.fake.on_change(lost());

    let not_made = t.act(move_to("PAY-142", "Done")).await;

    let text = "PAY-142: The connection broke. It's unclear whether this worked. \
                The board shows what Jira says now.";
    assert_eq!(not_made, failed(text));
    assert_eq!(t.column("PAY-142"), "In Progress");

    t.fake.on_change(Reply { takes: 1, ..lost() });
    let made = t.act(set_sprint(&["PAY-160"], Some(43))).await;

    assert_eq!(made, done("Moved PAY-160 to Sprint 43."));
    t.fake.on_change(Reply::default());
    assert!(matches!(t.undo().await, Done(_)));
    assert_eq!(t.ranked(None), TWO);
}

#[tokio::test(start_paused = true)]
async fn an_undo_that_changed_halfway_says_so() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155"], Some(43))).await;
    t.fake.on_change(after(5));
    let task = t.start(t.latest_undo()).await;
    let now = "Done".into();
    t.fake.on_change(failing(PortError::Changed { now }));

    let outcome = task.await.expect("act");

    let text = "Only partly undone. PAY-155 was in Sprint 42 (at the end) and is now in Done. \
                Someone else moved it. Done: PAY-155 to Sprint 42. Not done: PAY-155 before PAY-157.";
    assert_eq!(outcome, failed(text));
}

#[tokio::test(start_paused = true)]
async fn a_refused_undo_says_what_was_done() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155", "PAY-157"], Some(43))).await;
    t.fake.on_change(after(5));
    let task = t.start(t.latest_undo()).await;
    let locked = PortError::Refused("PAY-157 is locked.".into());
    t.fake.on_change(failing(locked));

    let outcome = task.await.expect("act");

    let text = "Only partly undone. PAY-157 is locked. Done: PAY-155, PAY-157 to Sprint 42. \
                Not done: PAY-157 before PAY-158; PAY-155 before PAY-157.";
    assert_eq!(outcome, failed(text));
}

#[tokio::test(start_paused = true)]
async fn an_undo_refused_at_once_says_only_why() {
    let t = synced_engine().await;
    t.act(set_sprint(&["PAY-155"], Some(43))).await;
    let locked = PortError::Refused("PAY-155 is locked.".into());
    t.fake.on_change(failing(locked));

    assert_eq!(t.undo().await, failed("PAY-155 is locked."));
}

#[tokio::test(start_paused = true)]
async fn a_half_taken_undo_is_not_tried_again() {
    let t = synced_engine().await;
    t.act(set_sprint(&TWO, Some(43))).await;
    t.fake.on_change(taking(1, PortError::Other("No.".into())));

    let outcome = t.undo().await;

    let text = "PAY-160, PAY-161: No. Some stories may have moved. \
                The board shows what Jira says now.";
    assert_eq!(outcome, failed(text));
    assert_eq!(t.ranked(None), ["PAY-160"]);
    assert_eq!(t.undo().await, failed(NOTHING_TO_UNDO));
}

#[tokio::test(start_paused = true)]
async fn a_panic_after_the_caller_left_frees_the_story() {
    let t = synced_engine().await;
    let late = Reply {
        delay: Duration::from_secs(5),
        ..panicking()
    };
    t.fake.on_change(late);
    let task = t.start(move_to("PAY-142", "Done")).await;

    task.abort();
    assert_eq!(t.pending(), ["PAY-142"]);
    wait_ms(6_000).await;

    assert!(t.pending().is_empty());
    assert_eq!(t.now().log.len(), 1);
    t.fake.on_change(Reply::default());
    let again = t.act(move_to("PAY-142", "Done")).await;
    assert_eq!(again, done("Moved PAY-142 to Done."));
}

#[tokio::test(start_paused = true)]
async fn a_panicking_source_does_not_stop_the_others() {
    let bug = |name: &str| {
        format!("{name} couldn't be read because of a bug in cruisectl. Please report this.")
    };
    let t = new_engine();
    t.fake.on_fetch(panicking());
    t.fake.on_github(after(5));
    t.fake.on_agents(panicking());

    t.engine.sync().await;

    assert_eq!(t.now().prs.len(), 5);
    assert_eq!(t.now().problems, [bug("Jira"), bug("The agents")]);

    t.fake.on_fetch(Reply::default());
    t.fake.on_agents(Reply::default());
    t.engine.sync().await;
    assert!(t.now().problems.is_empty());
    assert_eq!(t.now().sessions.len(), 3);
}
