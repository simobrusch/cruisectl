//! What a fetch asks for, and answers that nothing changed.

use super::fake::{Reply, after, failing, panicking, reading_after};
use super::*;
use crate::ports::Fetched;

/// The engine did not take the order from the first answer, because it may be
/// from before our rank. The second one says that nothing changed since then.
#[tokio::test(start_paused = true)]
async fn an_order_that_was_not_taken_is_not_lost() {
    let t = synced_engine().await;
    let first = t.ranked(Some(42)).swap_remove(0);
    t.fake.on_change(after(5));
    let ours = t.start(rank("PAY-151", Some("PAY-129"))).await;
    t.elsewhere(rank(&first, None)).await;
    t.engine.sync().await;
    assert_eq!(t.ranked(Some(42))[0], first, "kept until the rank is done");

    ours.await.expect("act");
    wait_ms(1).await;

    assert!(!t.engine.lock().has_doubts());
    t.assert_order_as_in_jira("after our rank").await;
}

#[tokio::test(start_paused = true)]
async fn the_first_fetch_and_one_after_a_lost_answer_ask_for_everything() {
    let t = new_engine();
    let late = after(400);
    let error = failing(PortError::Other("Lost.".into()));
    for reply in [Reply::default(), late, panicking(), error, Reply::default()] {
        t.fake.on_fetch(reply);
        t.engine.sync().await;
    }
    t.engine.sync().await;

    let whole: Vec<bool> = t.fake.asked().iter().map(|ask| ask.whole).collect();
    assert_eq!(whole, [true, false, true, true, true, false]);
}

/// Jira's lists lag, so it is told which stories to look at closely.
#[tokio::test(start_paused = true)]
async fn a_fetch_names_the_stories_changed_in_the_last_two_minutes() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;
    wait_ms(60_000).await;
    t.fake.on_change(reading_after(5));
    let running = t.start(set_sprint(&["PAY-160", "PAY-161"], Some(43))).await;

    t.engine.sync().await;
    let all = ["PAY-142", "PAY-160", "PAY-161"].map(issue);
    assert_eq!(t.fake.asked_for(), all, "also those on their way");

    running.await.expect("act");
    wait_ms(61_000).await;
    t.engine.sync().await;
    assert_eq!(t.fake.asked_for(), ["PAY-160", "PAY-161"].map(issue));
    wait_ms(60_000).await;
    t.engine.sync().await;
    assert!(t.fake.asked_for().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_fetch_without_news_keeps_the_board_and_tells_what_is_missing() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;
    t.engine.sync().await;
    let before = t.now();
    let no_news = Fetched {
        data: None,
        missing: Vec::new(),
        cut: Vec::new(),
        problems: vec!["Sprint 43 couldn't be read.".into()],
    };

    t.engine.change(|state| {
        state.begin_fetch();
        state.take_jira(Ok(no_news));
    });

    assert_eq!(t.now().stories, before.stories);
    assert_eq!(t.now().problems, ["Sprint 43 couldn't be read."]);
    assert!(t.now().synced_at > before.synced_at);
    t.engine.sync().await;
    assert!(t.now().problems.is_empty());
}

/// It has nothing that this could be about.
#[tokio::test(start_paused = true)]
async fn no_news_after_a_lost_answer_is_a_problem() {
    let t = synced_engine().await;
    let before = t.now();
    t.fake.on_fetch(failing(PortError::Offline));
    t.engine.sync().await;

    t.engine.change(|state| {
        assert!(state.next_ask().whole);
        state.take_jira(Ok(Fetched {
            data: None,
            missing: Vec::new(),
            cut: Vec::new(),
            problems: Vec::new(),
        }));
    });

    assert_eq!(t.now().stories, before.stories);
    let problems = &t.now().problems;
    assert!(
        problems.contains(&"Jira sent no data. Sync again.".into()),
        "{problems:?}"
    );
    assert!(t.engine.lock().next_ask().whole);
}
