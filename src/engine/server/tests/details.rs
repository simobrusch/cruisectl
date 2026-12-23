//! Questions about whole stories, and how their answers travel.

use super::pace::{Syncing, in_seconds, jira_pauses, rejected, seconds};
use super::*;
use crate::domain::samples::details;
use crate::domain::{StoryDetails, Unread};
use crate::engine::sync::Feed;
use crate::jira::refused;
use crate::ports::LoginProblem;

fn ask(number: u64, name: &str) -> ToEngine {
    ToEngine::Details {
        ask: number,
        key: StoryKey(name.into()),
        known_comments: None,
    }
}

type Told = (u64, String, Result<Box<StoryDetails>, Unread>);

/// Reads on until the next answer about a story.
async fn told(client: &mut DuplexStream) -> Told {
    loop {
        match read(client).await.expect("should stay connected") {
            ToUi::Details { ask, key, answer } => return (ask, key.0, answer),
            ToUi::Bye => panic!("the engine stopped"),
            _ => {}
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_client_gets_the_whole_story_it_asked_for() {
    let setup = Setup::synced().await;
    setup.jira.stories.add_permits(2);
    let (mut client, _served) = setup.connect(1 << 20).await;

    send(&mut client, ask(1, STORY)).await;
    let (number, key, answer) = told(&mut client).await;
    assert_eq!((number, key.as_str()), (1, STORY));
    assert_eq!(answer.expect("details").key.0, STORY);

    send(&mut client, ask(2, "PAY-999")).await;
    let missing = Err(Unread::for_now("PAY-999 doesn't exist."));
    assert_eq!(told(&mut client).await, (2, "PAY-999".into(), missing));
}

#[tokio::test(start_paused = true)]
async fn a_new_question_takes_the_place_of_the_last_one() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    for number in 1..=OPEN_ACTIONS as u64 * 2 {
        send(&mut client, ask(number, STORY)).await;
    }
    sleep(Duration::from_secs(1)).await;
    setup.jira.stories.add_permits(10_000);

    let (number, ..) = told(&mut client).await;

    assert_eq!(number, OPEN_ACTIONS as u64 * 2);
}

#[tokio::test(start_paused = true)]
async fn a_question_holds_up_neither_changes_nor_a_stop() {
    let setup = Setup::synced().await;
    let (mut client, served) = setup.connect(1 << 20).await;
    send(&mut client, ask(1, STORY)).await;

    send(&mut client, act(1, rank_last())).await;
    let (result, _) = outcome(&mut client, 1).await;
    assert!(matches!(result, ActionOutcome::Done(_)), "{result:?}");
    let start = Instant::now();
    setup.server.close().await;

    assert!(start.elapsed() < Duration::from_secs(1));
    while read(&mut client).await != Some(ToUi::Bye) {}
    served.await.expect("no panic").expect("a normal end");
}

#[tokio::test(start_paused = true)]
async fn a_story_that_is_too_large_leaves_the_connection_open() {
    let setup = Setup::synced().await;
    setup.jira.stories.add_permits(2);
    let mut large = details();
    large.criteria = vec!["x".repeat(17 << 20)];
    *setup.jira.large.lock().expect("lock") = Some(large);
    let (mut client, _served) = setup.connect(1 << 20).await;

    send(&mut client, ask(1, STORY)).await;

    let text = "This story is too large to show here. Open it in Jira.";
    assert_eq!(told(&mut client).await.2, Err(Unread::for_now(text)));
    *setup.jira.large.lock().expect("lock") = None;
    send(&mut client, ask(2, STORY)).await;
    assert!(told(&mut client).await.2.is_ok());
}

impl Syncing {
    /// Asks for the story as often as an open one does, and returns what the
    /// last answer said.
    async fn read_on(&mut self, times: u64) -> Result<(), Unread> {
        let mut last = Ok(());
        for number in 1..=times {
            send(&mut self.client, ask(number, STORY)).await;
            last = told(&mut self.client).await.2.map(|_| ());
            seconds(20).await;
        }
        last
    }

    fn story_asks(&self) -> usize {
        self.setup.jira.story_asks.load(Ordering::SeqCst)
    }

    fn story_answer(&self, error: Option<PortError>) {
        *self.setup.jira.story_error.lock().expect("lock") = error;
    }
}

/// Every try could be the one that locks the account.
#[tokio::test(start_paused = true)]
async fn an_open_story_does_not_try_a_rejected_login() {
    let mut syncing = Syncing::with(Some(rejected())).await;
    syncing.setup.jira.stories.add_permits(100);

    assert_eq!(
        syncing.read_on(10).await,
        Err(Unread::for_now(rejected().to_string()))
    );
    assert_eq!(syncing.story_asks(), 0);

    syncing.setup.answer(None);
    syncing.sync().await;
    seconds(1).await;
    assert_eq!(syncing.read_on(1).await, Ok(()));
    assert_eq!(syncing.story_asks(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_story_with_a_rejected_login_stops_the_sync_too() {
    let mut syncing = Syncing::with(None).await;
    syncing.setup.jira.stories.add_permits(100);
    syncing.story_answer(Some(rejected()));

    assert_eq!(
        syncing.read_on(10).await,
        Err(Unread::for_now(rejected().to_string()))
    );

    assert_eq!(syncing.story_asks(), 1);
    assert_eq!(syncing.setup.fetches(), 1);
    let now = syncing.now();
    assert_eq!(now.pauses, jira_pauses(None));
    assert_eq!(now.problems, [format!("Jira: {}", rejected())]);

    syncing.story_answer(None);
    syncing.setup.server.logged_in(Feed::Jira);
    seconds(1).await;
    assert_eq!(syncing.setup.fetches(), 2, "with the new login");
    assert!(syncing.now().pauses.is_empty());
    assert_eq!(syncing.read_on(1).await, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn a_story_that_jira_puts_off_stops_the_sync_too() {
    let mut syncing = Syncing::with(None).await;
    syncing.setup.jira.stories.add_permits(100);
    let until = in_seconds(600);
    let busy = PortError::Busy { until };
    syncing.story_answer(Some(busy.clone()));

    let unread = syncing.read_on(10).await.expect_err("busy");

    assert_eq!(unread, Unread::for_now(busy.to_string()));
    assert_eq!(syncing.story_asks(), 1);
    assert_eq!(syncing.setup.fetches(), 1);
    assert_eq!(syncing.now().pauses, jira_pauses(Some(until)));

    syncing.story_answer(None);
    seconds(410).await;
    assert_eq!(syncing.now().pauses, []);
    assert!(syncing.setup.fetches() > 1);
    assert_eq!(syncing.read_on(1).await, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn a_story_asked_with_the_old_login_does_not_reject_the_new_one() {
    let mut syncing = Syncing::with(None).await;
    syncing.story_answer(Some(rejected()));
    send(&mut syncing.client, ask(1, STORY)).await;
    seconds(1).await;
    assert_eq!(syncing.story_asks(), 1, "with the old login");

    send(&mut syncing.client, ToEngine::LoginChanged(Service::Jira)).await;
    seconds(1).await;
    syncing.setup.jira.stories.add_permits(100);

    let changed = Err(Unread::for_now("The login changed meanwhile."));
    assert_eq!(told(&mut syncing.client).await.2, changed);
    let now = syncing.now();
    assert!(now.pauses.is_empty(), "{:?}", now.pauses);
    assert!(now.problems.is_empty(), "{:?}", now.problems);
    syncing.story_answer(None);
    let fetches = syncing.setup.fetches();
    assert_eq!(syncing.read_on(2).await, Ok(()));
    assert!(syncing.setup.fetches() > fetches, "the sync goes on");
}

/// The login is right, and the board needs less than a story.
#[tokio::test(start_paused = true)]
async fn a_token_that_may_not_read_stories_leaves_the_board_alone() {
    for flags in ["", " --profile work"] {
        let mut syncing = Syncing::with(None).await;
        syncing.setup.jira.stories.add_permits(100);
        let error = refused(LoginProblem::MissingScope).in_profile(flags);
        syncing.story_answer(Some(error));

        let unread = syncing.read_on(1).await.expect_err("not allowed");

        assert!(unread.is_final, "asking again is of no use");
        let start = "Reading whole stories needs the scope read:jira-work. Your Jira token";
        assert!(unread.why.starts_with(start), "{}", unread.why);
        assert!(unread.why.ends_with(&format!("login jira{flags}")));
        seconds(60).await;
        assert!(syncing.setup.fetches() > 3, "the board goes on");
        let now = syncing.now();
        assert!(now.pauses.is_empty() && now.problems.is_empty());
        assert!(syncing.read_on(1).await.is_err());
        assert_eq!(syncing.story_asks(), 2, "the user wanted another try");
    }
}

#[tokio::test(start_paused = true)]
async fn a_rejected_login_of_a_profile_stops_everything_too() {
    let mut syncing = Syncing::with(None).await;
    syncing.setup.jira.stories.add_permits(100);
    syncing.story_answer(Some(rejected().in_profile(" --profile work")));

    let unread = syncing.read_on(10).await.expect_err("rejected");

    assert!(!unread.is_final, "it goes on after a new login");
    assert_eq!((syncing.story_asks(), syncing.setup.fetches()), (1, 1));
}
