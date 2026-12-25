//! The start and the end of the engine, and what is read again meanwhile.

use super::*;
use crate::domain::work::Step;

const LOG_IN: &str = "Log in for agents again.";

/// Works that an engine has left while an agent built the story.
async fn left_behind() -> Office {
    let mut office = Office::open(Plan::default()).await;
    office.begin().await;
    office
        .until_work("building", |work| work.step.is_some())
        .await;
    office.stop().await;
    office.next_engine().await;
    office
}

#[tokio::test(start_paused = true)]
async fn works_under_way_go_on_after_the_next_start() {
    let mut office = left_behind().await;
    assert_eq!(office.t.now().works, None, "nobody has read them yet");

    office.run();

    let work = office.until_phase(Phase::Clean).await;
    assert_eq!(work.story, key(STORY));
}

/// The step ends in order, and the next start finds that nothing has failed.
#[tokio::test(start_paused = true)]
async fn a_stop_ends_the_steps_and_saves_them() {
    let office = Office::open(Plan::default()).await;
    office.begin().await;
    let is_building = |work: &WorkView| work.step == Some(Step::Build);
    office.until_work("building", is_building).await;
    assert_eq!(office.agents(), 1);

    office.stop().await;

    assert_eq!(office.agents(), 0);
    let store = open_store(&office.t.dir);
    let saved = store.works().expect("load").items.remove(0).work;
    assert!(saved.step.expect("it is open").is_stopped);
    assert_eq!((saved.hold, saved.counts.failed), (None, 0));
}

/// Nothing may begin after it, also if the works were not even loaded.
#[tokio::test(start_paused = true)]
async fn works_that_are_still_loading_do_not_begin_after_a_stop() {
    let mut office = left_behind().await;
    let runs = office.world.truth().runs.len();
    office.logins.take(MINUTE);
    office.run();
    wait_ms(1_000).await;

    let begun = Instant::now();
    office.stop().await;
    assert!(begun.elapsed() < Duration::from_secs(5));

    sleep(MINUTE * 60).await;
    assert_eq!(office.world.truth().runs.len(), runs);
}

/// A step could begin with a login that an earlier one has renewed already.
#[tokio::test(start_paused = true)]
async fn no_step_begins_before_the_logins_of_agents_are_settled() {
    let mut office = left_behind().await;
    let runs = office.world.truth().runs.len();
    office.logins.take(Duration::from_secs(20));
    office.run();

    sleep(Duration::from_secs(19)).await;
    assert_eq!(office.world.truth().runs.len(), runs);
    assert_eq!(office.t.now().works, None);

    office.until_phase(Phase::Clean).await;
}

#[tokio::test(start_paused = true)]
async fn what_is_known_about_the_login_is_shown_until_it_is_over() {
    let mut office = Office::closed(Plan::default()).await;
    office.logins.say(Some(LOG_IN), false);
    office.run();
    office.until("told", |now| now.problems == [LOG_IN]).await;

    office.logins.say(None, false);
    office.until("over", |now| now.problems.is_empty()).await;
}

/// Without a network at the start it can take long, but the service isn't asked all
/// the time.
#[tokio::test(start_paused = true)]
async fn logins_that_could_not_be_checked_are_tried_again() {
    let mut office = Office::closed(Plan::default()).await;
    office.logins.say(Some("It could not be checked."), true);
    office.run();
    // Works go on meanwhile.
    office.until("loaded", |now| now.works.is_some()).await;

    sleep(MINUTE * 60).await;
    let asked = office.logins.asked();
    assert!((10..=20).contains(&asked), "{asked}");

    office.logins.say(Some(LOG_IN), false);
    sleep(MINUTE * 6).await;
    assert_eq!(office.problems(), [LOG_IN]);
}

/// They could say that nothing is pushed without a question.
#[tokio::test(start_paused = true)]
async fn no_work_goes_on_before_the_settings_can_be_read() {
    let mut office = left_behind().await;
    let runs = office.world.truth().runs.len();
    office.set(Err("line 3: Oops."));
    office.run();

    sleep(MINUTE * 10).await;
    assert_eq!(office.t.now().works, None);
    assert_eq!(office.world.truth().runs.len(), runs);
    assert_eq!(office.problems(), ["line 3: Oops."]);

    office.set(Ok("ask_before_push = true"));
    let held = office.until_work("held", |work| work.hold.is_some()).await;
    assert_eq!(held.hold, Some(Hold::AskPush));
    assert_eq!(office.problems(), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn changed_settings_count_soon_and_broken_ones_never() {
    let office = Office::open(Plan::default()).await;
    office.set(Ok("ask_before_push = true"));
    sleep(MINUTE + Duration::from_secs(1)).await;
    office.set(Err("line 3: Oops."));
    let told = |now: &Snapshot| now.problems == ["line 3: Oops."];
    office.until("told", told).await;

    // The user can't hand over a story now, so this one comes from before.
    office.set(Ok("ask_before_push = true"));
    office.begin().await;
    office.set(Err("line 3: Oops."));

    let held = office.until_work("held", |work| work.hold.is_some()).await;
    assert_eq!(held.hold, Some(Hold::AskPush));
}

#[tokio::test(start_paused = true)]
async fn works_that_can_not_be_read_are_told() {
    let mut office = left_behind().await;
    let other = rusqlite::Connection::open(database(&office.t.dir)).expect("open");
    other
        .execute_batch("UPDATE works SET id = 'x'")
        .expect("damage");

    office.run();

    let now = office.until("loaded", |now| now.works.is_some()).await;
    assert_eq!(now.works, Some(Vec::new()));
    assert_eq!(now.problems, ["Could not read 1 work, so it was skipped."]);
}
