//! Lists that a fetch could not read, and our own changes of them.

use super::fake::{Reply, after, failing, missing};
use super::*;
use crate::ports::{Ask, Fetched, Part};

/// The first story of the backlog.
fn from_backlog(t: &Setup) -> String {
    t.ranked(None).swap_remove(0)
}

fn unclear(name: &str) -> ActionOutcome {
    let why = "Jira didn't answer, so it's unclear whether this worked. Sync to check.";
    failed(&format!("{name}: {why}"))
}

/// Jira makes the change, but its answer never comes.
fn lost() -> Reply {
    after(60)
}

fn saved_stories(t: &Setup) -> usize {
    let stories = open_store(&t.dir).load::<Story>();
    stories.expect("load").items.len()
}

/// Jira has it in the sprint already, and only the backlog could be read.
#[tokio::test(start_paused = true)]
async fn our_story_stays_if_its_new_list_is_missing() {
    let t = synced_engine().await;
    let name = from_backlog(&t);
    t.fake.on_change(after(5));
    t.fake.on_fetch(missing(&[Some(43)]));
    let moving = t.start(set_sprint(&[&name], Some(43))).await;

    t.engine.sync().await;

    assert_eq!(t.now().stories.len(), 14);
    assert_eq!(t.story(&name).sprint, Some(43), "as the user wants it");
    assert_eq!(saved_stories(&t), 14);
    let text = format!("Moved {name} to Sprint 43.");
    assert_eq!(moving.await.expect("act"), done(&text));
    t.engine.sync().await;
    assert_eq!(t.story(&name).sprint, Some(43));
    t.fake.on_fetch(Reply::default());
    t.engine.sync().await;
    t.assert_order_as_in_jira("at the end").await;
}

#[tokio::test(start_paused = true)]
async fn our_story_stays_as_long_as_nobody_can_tell_where_it_is() {
    let t = synced_engine().await;
    let name = from_backlog(&t);
    t.fake.on_change(lost());
    t.fake.on_fetch(missing(&[Some(43)]));

    let outcome = t.act(set_sprint(&[&name], Some(43))).await;

    assert_eq!(outcome, unclear(&name));
    for _ in 0..10 {
        wait_ms(60_000).await;
        t.engine.sync().await;
        assert_eq!(t.story(&name).sprint, None, "where it was");
    }
    t.fake.on_fetch(Reply::default());
    t.engine.sync().await;
    assert_eq!(t.story(&name).sprint, Some(43));
}

/// The change is over when its new list is missing for the first time.
#[tokio::test(start_paused = true)]
async fn our_story_stays_after_an_unclear_change_too() {
    let t = synced_engine().await;
    let name = from_backlog(&t);
    t.fake.on_change(lost());
    t.fake.on_fetch(failing(PortError::Other("Odd.".into())));
    let outcome = t.act(set_sprint(&[&name], Some(43))).await;
    assert_eq!(outcome, unclear(&name));
    assert!(t.pending().is_empty());

    t.fake.on_fetch(missing(&[Some(43)]));
    t.engine.sync().await;

    assert_eq!(t.story(&name).sprint, None, "where it was");
}

/// Nobody can say what became of the change if its list was not read.
#[tokio::test(start_paused = true)]
async fn a_check_without_the_list_of_the_change_is_none() {
    for action in [
        move_to("PAY-142", "Done"),
        rank("PAY-142", None),
        set_sprint(&["PAY-142"], Some(43)),
    ] {
        let t = synced_engine().await;
        t.fake.on_change(lost());
        t.fake.on_fetch(missing(&[Some(42), Some(43)]));

        let outcome = t.act(action.clone()).await;

        assert_eq!(outcome, unclear("PAY-142"), "{action:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_check_without_another_list_still_counts() {
    let t = synced_engine().await;
    t.fake.on_change(lost());
    t.fake.on_fetch(missing(&[Some(43)]));

    let outcome = t.act(move_to("PAY-142", "Done")).await;

    assert_eq!(outcome, done("Moved PAY-142 to Done."));
}

/// Jira refused one story, so the engine looks where all of them are.
#[tokio::test(start_paused = true)]
async fn what_jira_took_is_shown_even_if_the_look_after_it_lacks_the_list() {
    let t = synced_engine().await;
    t.fake.on_change(Reply {
        refuses: &["PAY-151"],
        ..Reply::default()
    });
    t.fake.on_fetch(missing(&[Some(43)]));

    t.act(set_sprint(&["PAY-142", "PAY-151"], Some(43))).await;

    assert_eq!(t.story("PAY-142").sprint, Some(43));
    assert_eq!(t.story("PAY-151").sprint, Some(42));
}

/// The first fetch overlapped with our change of the order. The next ones lack
/// that list, so only a later one ends the doubt.
#[tokio::test(start_paused = true)]
async fn a_doubt_about_a_missing_list_stays_but_costs_no_extra_fetches() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let ranking = t.start(rank("PAY-155", None)).await;
    t.engine.sync().await;
    let is_in_doubt = || t.engine.lock().orders.in_doubt().contains(&Some(42));
    assert!(is_in_doubt());
    t.fake.on_fetch(missing(&[Some(42)]));
    ranking.await.expect("act");
    wait_ms(10).await;

    let before = t.fetches();
    for _ in 0..3 {
        t.engine.sync().await;
        assert!(is_in_doubt());
    }
    assert_eq!(t.fetches(), before + 3);

    t.fake.on_fetch(Reply::default());
    t.engine.sync().await;
    assert!(!is_in_doubt());
    t.assert_order_as_in_jira("at the end").await;
}

/// The sprints come from a part that is named after the stories.
#[tokio::test(start_paused = true)]
async fn the_stories_of_a_sprint_that_is_gone_go_with_it() {
    let t = synced_engine().await;
    let fetched = t.fake.world.jira.fetch(&Ask::everything()).await;
    let mut data = fetched.expect("answer").data.expect("data");
    data.stories.retain(|story| story.sprint != Some(43));
    data.sprints.retain(|sprint| sprint.id != 43);
    let answer = Fetched {
        data: Some(data),
        missing: vec![Part::Stories(Some(43))],
        cut: Vec::new(),
        problems: Vec::new(),
    };

    t.engine.change(|state| {
        state.begin_fetch();
        state.next_ask();
        state.take_jira(Ok(answer.clone()));
    });
    assert!(t.ranked(Some(43)).is_empty());
    assert!(t.now().stories.iter().all(|s| s.sprint != Some(43)));

    // But if the sprints are missing too, the old ones and their stories stay.
    let t = synced_engine().await;
    let count = t.ranked(Some(43)).len();
    let missing = vec![Part::Stories(Some(43)), Part::Sprints];
    let answer = Fetched { missing, ..answer };
    t.engine.change(|state| {
        state.begin_fetch();
        state.next_ask();
        state.take_jira(Ok(answer));
    });
    assert_eq!(t.ranked(Some(43)).len(), count);
}

/// Jira has it in the new sprint, which could not be read.
#[tokio::test(start_paused = true)]
async fn our_story_stays_even_if_its_old_sprint_is_gone() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    let moving = t.start(set_sprint(&["PAY-142"], Some(43))).await;
    let fetched = t.fake.world.jira.fetch(&Ask::everything()).await;
    let mut data = fetched.expect("answer").data.expect("data");
    data.stories.retain(|story| story.sprint.is_none());
    data.sprints.retain(|sprint| sprint.id != 42);
    let answer = Fetched {
        data: Some(data),
        missing: vec![Part::Stories(Some(43))],
        cut: Vec::new(),
        problems: Vec::new(),
    };

    t.engine.change(|state| {
        state.begin_fetch();
        state.next_ask();
        state.take_jira(Ok(answer));
    });

    let shown = || t.now().stories.iter().any(|s| s.key.0 == "PAY-142");
    assert!(shown(), "during the change");
    assert_eq!(t.story("PAY-142").sprint, Some(43));
    assert!(t.now().stories.iter().all(|s| s.sprint != Some(42)));
    moving.await.expect("act");
    assert_eq!(t.story("PAY-142").sprint, Some(43), "and after it");
}

/// The first change is not sent for a while, and the next one waits for it. A
/// colleague puts its story into the list that can't be read.
#[tokio::test(start_paused = true)]
async fn a_story_with_a_waiting_change_stays_too() {
    let t = synced_engine().await;
    t.fake.on_change(after(5));
    t.fake.on_fetch(missing(&[Some(43)]));
    t.start(set_sprint(&["PAY-142"], Some(43))).await;
    t.start(set_sprint(&["PAY-151"], Some(43))).await;
    t.elsewhere(set_sprint(&["PAY-151"], Some(43))).await;

    t.engine.sync().await;

    assert_eq!(t.pending(), ["PAY-142", "PAY-151"]);
    assert_eq!(t.story("PAY-151").sprint, Some(43));
}

/// Jira may have a new last story, and nobody could look. Behind the old one,
/// the next story would not be at the end.
#[tokio::test(start_paused = true)]
async fn nothing_goes_to_a_place_that_nobody_could_look_at() {
    let silent = "The change of PAY-157 wasn't sent, because Jira didn't answer.";
    let other = "PAY-157: the next change wasn't sent, because the one before it wasn't confirmed.";
    let odd = Reply {
        wait: Duration::from_secs(5),
        takes: 1,
        ..failing(PortError::Other("Odd.".into()))
    };
    for (reply, text) in [(lost(), silent), (odd, other)] {
        let t = synced_engine().await;
        t.fake.on_change(reply);
        t.fake.on_fetch(missing(&[Some(42)]));
        let first = t.start(rank("PAY-155", None)).await;
        let next = t.start(rank("PAY-157", None)).await;

        first.await.expect("act");

        assert_eq!(next.await.expect("act"), failed(text));
        assert_eq!(t.fake.changes().len(), 1);
    }
}

/// The client puts its old copies of a list in the place of what it could not
/// read.
fn with_copies(lists: &'static [Option<u64>]) -> Reply {
    Reply {
        has_copies: true,
        ..missing(lists)
    }
}

#[tokio::test(start_paused = true)]
async fn old_copies_of_a_list_do_not_take_back_our_changes() {
    let t = synced_engine().await;
    t.act(move_to("PAY-142", "Done")).await;
    t.act(set_sprint(&["PAY-151"], Some(43))).await;
    t.act(rank("PAY-155", None)).await;
    let order = t.ranked(Some(42));
    // Then nobody counts them as recent any more.
    wait_ms(60 * 60_000).await;
    t.fake.on_fetch(with_copies(&[Some(42), Some(43)]));

    for _ in 0..2 {
        t.engine.sync().await;

        assert_eq!(t.column("PAY-142"), "Done");
        assert_eq!(t.story("PAY-151").sprint, Some(43));
        assert_eq!(t.ranked(Some(42)), order);
        assert_eq!(t.now().stories.len(), 14);
    }

    // After a restart, the engine has them from the disk.
    t.engine.saved().await;
    let engine = Engine::new(t.fake.ports(), open_store(&t.dir), true);
    let t = Setup { engine, ..t };
    t.engine.sync().await;
    assert_eq!(t.column("PAY-142"), "Done");
    assert_eq!(t.story("PAY-151").sprint, Some(43));
    assert_eq!(t.ranked(Some(42)), order);
    t.fake.on_fetch(Reply::default());
    t.engine.sync().await;
    t.assert_order_as_in_jira("at the end").await;
}

/// Then they are all there is.
#[tokio::test(start_paused = true)]
async fn old_copies_count_if_the_engine_has_none() {
    let first = synced_engine().await;
    let dir = tempfile::tempdir().expect("temp dir");
    let engine = Engine::new(first.fake.ports(), open_store(&dir), true);
    let t = Setup {
        engine,
        dir,
        ..first
    };
    t.fake.on_fetch(with_copies(&[Some(42)]));

    t.engine.sync().await;

    assert_eq!(t.now().stories.len(), 14);
}

/// The new list could be read, so it says where the story is.
#[tokio::test(start_paused = true)]
async fn a_story_that_left_a_missing_list_is_where_jira_has_it() {
    let t = synced_engine().await;
    t.elsewhere(set_sprint(&["PAY-142"], None)).await;
    t.fake.on_fetch(with_copies(&[Some(42)]));

    t.engine.sync().await;

    assert_eq!(t.story("PAY-142").sprint, None);
    assert_eq!(t.now().stories.len(), 14);
}

#[tokio::test(start_paused = true)]
async fn the_first_columns_and_sprints_count_even_if_they_are_old() {
    let t = new_engine();
    let fetched = t.fake.world.jira.fetch(&Ask::everything()).await;
    let answer = Fetched {
        missing: vec![Part::Columns, Part::Sprints],
        ..fetched.expect("answer")
    };

    t.engine.change(|state| {
        state.begin_fetch();
        state.next_ask();
        state.take_jira(Ok(answer));
    });

    assert_eq!((t.now().columns.len(), t.now().sprints.len()), (4, 2));
}
