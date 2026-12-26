//! How often each service is asked, and what clients hear of it.

use jiff::SignedDuration;

use super::*;
use crate::domain::{IssueId, Pause};
use crate::jira::refused;
use crate::ports::LoginProblem;

/// Jira refuses the login.
pub fn rejected() -> PortError {
    refused(LoginProblem::Rejected)
}

/// A server that syncs, with one client and an answer of Jira to every fetch.
pub struct Syncing {
    pub setup: Setup,
    pub client: DuplexStream,
    task: JoinHandle<()>,
}

impl Drop for Syncing {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Syncing {
    pub async fn with(error: Option<PortError>) -> Self {
        Self::of(Setup::new(0), error).await
    }

    /// Only the waiting has a made-up clock. So a time that Jira names has to be
    /// made after the setup, which can take seconds on a busy disk.
    pub async fn of(setup: Setup, error: Option<PortError>) -> Self {
        setup.answer(error);
        let (client, _served) = {
            let (mut client, served) = setup.open(1 << 20);
            send(&mut client, ToEngine::Hello { protocol: PROTOCOL }).await;
            read(&mut client).await;
            (client, served)
        };
        let server = setup.server.clone();
        let task = tokio::spawn(async move { server.keep_synced().await });
        let syncing = Self {
            setup,
            client,
            task,
        };
        seconds(1).await;
        assert_eq!(syncing.setup.fetches(), 1, "at the start");
        syncing
    }

    pub async fn sync(&mut self) {
        send(&mut self.client, ToEngine::Sync).await;
    }

    pub fn github_fetches(&self) -> usize {
        self.setup.jira.github_fetches.load(Ordering::SeqCst)
    }

    pub fn now(&self) -> Arc<Snapshot> {
        self.setup.server.engine.subscribe().borrow().clone()
    }
}

impl Setup {
    pub fn answer(&self, error: Option<PortError>) {
        *self.jira.error.lock().expect("lock") = error;
    }
}

pub async fn seconds(number: u64) {
    sleep(Duration::from_secs(number)).await;
}

pub fn in_seconds(number: i64) -> Timestamp {
    Timestamp::now() + SignedDuration::from_secs(number)
}

pub fn jira_pauses(until: Option<Timestamp>) -> Vec<Pause> {
    let service = "Jira".into();
    vec![Pause {
        service,
        until,
        is_shortened: false,
    }]
}

#[tokio::test(start_paused = true)]
async fn busy_jira_is_not_asked_before_the_time_it_named() {
    let setup = Setup::new(0);
    let until = in_seconds(50);
    let syncing = Syncing::of(setup, Some(PortError::Busy { until })).await;
    syncing.setup.answer(None);

    seconds(48).await;
    assert_eq!(syncing.setup.fetches(), 1, "too early");
    assert_eq!(syncing.now().pauses, jira_pauses(Some(until)));
    assert!(syncing.now().problems.is_empty(), "the pause says it");

    seconds(2).await;
    assert_eq!(syncing.setup.fetches(), 2, "then at once");
    assert!(syncing.now().pauses.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_short_pause_is_over_before_the_next_sync() {
    let setup = Setup::new(0);
    let until = in_seconds(5);
    let syncing = Syncing::of(setup, Some(PortError::Busy { until })).await;

    seconds(3).await;
    assert_eq!(syncing.now().pauses, jira_pauses(Some(until)));
    seconds(3).await;
    assert!(syncing.now().pauses.is_empty());
    seconds(12).await;
    assert_eq!(syncing.setup.fetches(), 1, "no extra sync");
    seconds(2).await;
    assert_eq!(syncing.setup.fetches(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_sync_by_hand_waits_too_and_says_until_when() {
    let setup = Setup::new(0);
    let until = in_seconds(10);
    let mut syncing = Syncing::of(setup, Some(PortError::Busy { until })).await;
    syncing.setup.answer(None);

    for _ in 0..3 {
        syncing.sync().await;
        seconds(1).await;
    }
    seconds(5).await;
    assert_eq!(syncing.setup.fetches(), 1, "too early");
    let pauses = loop {
        match read(&mut syncing.client).await {
            Some(ToUi::Snapshot(shown)) if !shown.pauses.is_empty() => break shown.pauses,
            Some(_) => {}
            None => panic!("the client was sent away"),
        }
    };
    assert_eq!(pauses, jira_pauses(Some(until)));

    seconds(8).await;
    assert_eq!(syncing.setup.fetches(), 2, "one for all three");
}

#[tokio::test(start_paused = true)]
async fn a_rejected_login_is_not_tried_again_by_itself() {
    let syncing = Syncing::with(Some(rejected())).await;

    seconds(10 * 60).await;

    assert_eq!(syncing.setup.fetches(), 1);
    assert!(syncing.github_fetches() > 25, "GitHub goes on");
    let now = syncing.now();
    assert_eq!(now.pauses, jira_pauses(None));
    assert_eq!(now.problems, [format!("Jira: {}", rejected())]);
}

#[tokio::test(start_paused = true)]
async fn a_sync_by_hand_tries_a_rejected_login_once() {
    let mut syncing = Syncing::with(Some(rejected())).await;
    seconds(60).await;

    syncing.sync().await;
    seconds(5 * 60).await;
    assert_eq!(syncing.setup.fetches(), 2);

    syncing.setup.answer(None);
    syncing.sync().await;
    seconds(1).await;
    assert_eq!(syncing.setup.fetches(), 3);
    assert!(syncing.now().pauses.is_empty());
    assert!(syncing.now().problems.is_empty());
    seconds(20).await;
    assert_eq!(syncing.setup.fetches(), 4, "it goes on by itself");
}

#[tokio::test(start_paused = true)]
async fn github_goes_on_while_jira_waits() {
    let syncing = Syncing::with(None).await;
    assert_eq!(syncing.github_fetches(), 1);
    syncing
        .setup
        .jira
        .fetches_hang
        .store(true, Ordering::SeqCst);

    seconds(100).await;

    assert_eq!(
        syncing.setup.fetches(),
        2,
        "the second one has no answer yet"
    );
    assert_eq!(syncing.github_fetches(), 6);
}

#[tokio::test(start_paused = true)]
async fn many_syncs_by_hand_leave_two_seconds_between_fetches() {
    let mut syncing = Syncing::with(None).await;

    for _ in 0..100 {
        syncing.sync().await;
        sleep(Duration::from_millis(100)).await;
    }

    let fetches = syncing.setup.fetches();
    assert!((5..=6).contains(&fetches), "{fetches} in 11 seconds");
}

#[tokio::test(start_paused = true)]
async fn without_news_a_client_only_hears_of_the_age() {
    let mut syncing = Syncing::with(None).await;
    let shown = loop {
        match read(&mut syncing.client).await {
            Some(ToUi::Snapshot(shown)) if shown.sessions.len() == 3 => break shown,
            Some(_) => {}
            None => panic!("the client was sent away"),
        }
    };

    for _ in 0..3 {
        let message = read(&mut syncing.client).await;
        let Some(ToUi::Synced(ages)) = message else {
            panic!("unexpected: {message:?}");
        };
        let at = ages.jira.expect("an age");
        assert!(Some(at) > shown.synced_at);
        assert_eq!(syncing.now().synced_at, Some(at), "for the next client");
    }
    assert_eq!(syncing.now().revision, shown.revision);
}

/// It gets the age and the news at once, and the news is newer.
#[tokio::test(start_paused = true)]
async fn a_slow_client_never_gets_an_older_age() {
    let setup = Setup::synced().await;
    let (mut slow, _served) = setup.connect(64).await;
    seconds(5).await;
    setup.server.engine.sync().await;
    seconds(5).await;
    let change = StatusMove {
        id: IssueId("10155".into()),
        key: StoryKey(STORY.into()),
        expected: status("To Do").id,
        to: vec![status("Done").id],
        via: None,
        fields: Vec::new(),
    };
    let moved = setup.jira.demo.jira.move_story(&change).await;
    moved.expect("someone else moves it");
    setup.server.engine.sync().await;
    let newest = setup.server.engine.subscribe().borrow().clone();

    let mut last = None;
    while last.as_ref() != Some(&newest.revision) {
        match read(&mut slow).await {
            Some(ToUi::Snapshot(shown)) => last = Some(shown.revision),
            Some(ToUi::Synced(_)) => {}
            other => panic!("unexpected: {other:?}"),
        }
    }
    let more = timeout(Duration::from_secs(60), read_frame::<ToUi>(&mut slow));
    assert!(more.await.is_err(), "nothing comes after the newest");
}

#[tokio::test(start_paused = true)]
async fn a_pause_says_when_the_engine_asks_again() {
    let start = Timestamp::now();
    let hour = SignedDuration::from_hours(1);
    for until in [start + hour * 30, Timestamp::MAX] {
        let syncing = Syncing::with(Some(PortError::Busy { until })).await;

        let pause = syncing.now().pauses[0].clone();
        assert!(pause.is_shortened);
        let shown = pause.until.expect("a time");

        let now = Timestamp::now();
        assert!((start + hour..=now + hour).contains(&shown), "{shown}");
        seconds(3590).await;
        assert_eq!(syncing.setup.fetches(), 1);
        seconds(10).await;
        assert_eq!(syncing.setup.fetches(), 2);
    }
}
