//! The start and the end of the engine, and what is read again meanwhile.

use std::sync::atomic::AtomicBool;

use super::*;
use crate::domain::work::Step;
use crate::engine::log::Hidden;
use crate::paths::{Folders, Paths, Profile};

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

#[tokio::test(start_paused = true)]
async fn each_start_cleans_up_once() {
    let mut office = left_behind().await;
    assert_eq!(office.world.truth().cleaned, 1);
    office.run();
    office.until_phase(Phase::Clean).await;
    assert_eq!(office.world.truth().cleaned, 2);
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
    let told = "No agent goes on before this is fixed: line 3: Oops.";
    assert_eq!(office.problems(), [told]);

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

/// Most users have none, and shouldn't have to wonder about it.
#[tokio::test(start_paused = true)]
async fn without_works_nothing_is_said_about_agents_that_wait() {
    let mut office = Office::closed(Plan::default()).await;
    office.set(Err("line 3: Oops."));
    office.run();
    let told = |now: &Snapshot| now.problems == ["line 3: Oops."];
    office.until("told", told).await;
}

/// A user whose folders are all below the one of the office.
fn paths(office: &Office) -> Paths {
    let home = office.home.path();
    let folders = Folders {
        config: home.join("config"),
        data: home.join("data"),
        runtime: None,
        temp: home.to_path_buf(),
    };
    Paths::in_folders(&folders, 1000, &Profile::default())
}

/// The usual limits could be looser than those that the user has set.
#[tokio::test(start_paused = true)]
async fn no_work_goes_on_if_the_settings_of_the_user_are_gone() {
    let mut office = left_behind().await;
    let paths = paths(&office);

    office.run_with(Host::of_computer(
        &office.t.engine,
        &paths,
        Hidden::default(),
    ));

    let is_told = |now: &Snapshot| now.problems.iter().any(|line| line.contains("is gone"));
    let now = office.until("told", is_told).await;
    assert_eq!(now.works, None);
}

/// Brings a disk back, also after a failure. Else the test would wait for it.
struct Disk(Arc<AtomicBool>);

impl Drop for Disk {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// A folder of a repo can be on a disk that is gone. Each read would hold a thread until
/// there are none left, and then nothing could be saved.
#[tokio::test]
async fn settings_that_hang_are_read_only_once() {
    let mut office = Office::closed(Plan::default()).await;
    let asked = Arc::new(AtomicUsize::new(0));
    let is_back = Arc::new(AtomicBool::new(false));
    let disk = Disk(is_back.clone());
    let read = {
        let (asked, home) = (asked.clone(), office.home.path().to_path_buf());
        move |_| {
            asked.fetch_add(1, Ordering::Relaxed);
            while !is_back.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Config::parse(&of_repo(""), Some(&home)).map_err(|problems| problems[0].to_string())
        }
    };
    let book = Arc::new(office.t.engine.book());
    let outside = outside(&office.world, book);
    office.run_with(Host::new(outside, office.logins.clone(), Arc::new(read)));
    while asked.load(Ordering::Relaxed) == 0 {
        sleep(Duration::from_millis(5)).await;
    }

    tokio::time::pause();
    for _ in 0..10 * 60 {
        tokio::time::advance(Duration::from_secs(1)).await;
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
    }
    assert_eq!(office.problems(), ["The disk took too long."]);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(asked.load(Ordering::Relaxed), 1);

    drop(disk);
    tokio::time::resume();
    std::thread::sleep(Duration::from_millis(100));
    tokio::time::pause();
    office.until("loaded", |now| now.works.is_some()).await;
    assert_eq!(office.problems(), Vec::<String>::new());
}

/// Another program can hold it for seconds, and meanwhile the user wants to see something.
#[tokio::test]
async fn a_locked_database_does_not_hold_up_the_engine_at_the_start() {
    let mut office = left_behind().await;
    let other = rusqlite::Connection::open(database(&office.t.dir)).expect("open");
    other.execute_batch("BEGIN IMMEDIATE").expect("lock");
    // Whoever saves waits for the lock, and has the store until then.
    let store = office.t.engine.lock().store.shared();
    let (has_it, it_has) = std::sync::mpsc::channel();
    let saving = std::thread::spawn(move || {
        let _store = store.lock().expect("no panic");
        has_it.send(()).expect("send");
        std::thread::sleep(Duration::from_secs(2));
    });
    it_has.recv().expect("it has the store");
    let begun = Instant::now();

    let host = Host::of_computer(&office.t.engine, &paths(&office), Hidden::default());
    office.run_with(host);
    let mut longest = Duration::ZERO;
    while begun.elapsed() < Duration::from_secs(1) {
        let before = Instant::now();
        sleep(Duration::from_millis(5)).await;
        longest = longest.max(before.elapsed());
    }

    assert!(longest < Duration::from_millis(800), "{longest:?}");
    assert!(begun.elapsed() < Duration::from_millis(1_800));
    saving.join().expect("no panic");
}
