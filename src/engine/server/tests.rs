//! Talks over pipes in memory, with a clock that only moves when all wait.

mod agents;
mod approving;
mod deeds;
mod details;
mod login;
mod look;
mod new_stories;
mod pace;
mod replaced;
mod slow_disk;
mod sprints;
mod starting;
mod stopping;
mod terminals;
mod too_large;
mod wishes;
mod works;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use async_trait::async_trait;
use jiff::Timestamp;
use tempfile::TempDir;
use tokio::io::{AsyncWriteExt, DuplexStream, duplex};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};
use uuid::Uuid;

use super::connection::{ConnectionError, OPEN_ACTIONS};
use super::*;
use crate::cli::Service;
use crate::demo;
use crate::domain::samples::status;
use crate::domain::{
    Action, Content, Pr, PrId, SessionState, Snapshot, SprintContents, Status, StoryDetails,
    StoryForm, StoryKey, Subject,
};
use crate::ports::{
    Ask, Fetched, GitHub, GitHubAsk, GitHubFetched, Jira, PortError, Ports, PrTexts, RankMove,
    Refusal, SprintMove, StatusMove, Unplanned,
};
use crate::protocol::{
    ActionOutcome, PROTOCOL, ToEngine, ToUi, UndoOffer, read_frame, write_frame,
};
use crate::store::{Program, SavedSession, Store};

const STORY: &str = "PAY-155";
const LIMIT: Duration = Duration::from_secs(5 * 60);

/// The demo's services, which count fetches and can hold back moves.
struct Watched {
    demo: Ports,
    fetches: AtomicUsize,
    /// This fetch panics.
    panics_at: usize,
    /// No fetch is answered any more.
    fetches_hang: AtomicBool,
    /// What Jira says to every fetch instead of an answer.
    error: Mutex<Option<PortError>>,
    /// How long every fetch takes.
    takes: Mutex<Duration>,
    github_fetches: AtomicUsize,
    /// The last question for all that GitHub has.
    github_ask: Mutex<GitHubAsk>,
    /// What GitHub says instead of an answer.
    github_error: Mutex<Option<PortError>>,
    /// No fetch of GitHub is answered any more.
    github_hangs: AtomicBool,
    github_logins: AtomicUsize,
    moves: Semaphore,
    logins: AtomicUsize,
    tries: AtomicUsize,
    story_asks: AtomicUsize,
    /// How many whole stories it may still tell.
    stories: Semaphore,
    /// What Jira says instead of a whole story.
    story_error: Mutex<Option<PortError>>,
    forms: AtomicUsize,
    /// What Jira says instead of the form of a new story.
    form_error: Mutex<Option<PortError>>,
    /// Told instead of the real story.
    large: Mutex<Option<StoryDetails>>,
    /// Each question about GitHub takes one.
    looks: Semaphore,
    /// Told instead of what GitHub has.
    large_look: Mutex<Option<Content>>,
}

#[async_trait]
impl Jira for Watched {
    async fn fetch(&self, ask: &Ask) -> Result<Fetched, PortError> {
        let number = self.fetches.fetch_add(1, Ordering::SeqCst) + 1;
        assert_ne!(number, self.panics_at, "the port panics on purpose");
        if self.fetches_hang.load(Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
        let takes = *self.takes.lock().expect("lock");
        sleep(takes).await;
        if let Some(error) = self.error.lock().expect("lock").clone() {
            return Err(error);
        }
        self.demo.jira.fetch(ask).await
    }

    async fn details(&self, key: &StoryKey, known: Option<u64>) -> Result<StoryDetails, PortError> {
        self.story_asks.fetch_add(1, Ordering::SeqCst);
        self.stories.acquire().await.expect("open").forget();
        if let Some(error) = self.story_error.lock().expect("lock").clone() {
            return Err(error);
        }
        let large = self.large.lock().expect("lock").clone();
        match large {
            Some(large) => Ok(large),
            None => self.demo.jira.details(key, known).await,
        }
    }

    async fn move_story(&self, change: &StatusMove) -> Result<Status, PortError> {
        let permit = self.moves.acquire().await.expect("open");
        permit.forget();
        self.demo.jira.move_story(change).await
    }

    async fn rank(&self, change: &RankMove) -> Result<(), PortError> {
        self.demo.jira.rank(change).await
    }

    async fn form(
        &self,
        project: Option<&str>,
        kind: Option<&str>,
    ) -> Result<StoryForm, PortError> {
        self.forms.fetch_add(1, Ordering::SeqCst);
        if let Some(error) = self.form_error.lock().expect("lock").clone() {
            return Err(error);
        }
        self.demo.jira.form(project, kind).await
    }

    async fn set_sprint(&self, change: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        self.demo.jira.set_sprint(change).await
    }

    async fn sprint_contents(&self, sprint: u64) -> Result<SprintContents, PortError> {
        self.demo.jira.sprint_contents(sprint).await
    }

    fn login_changed(&self) {
        self.logins.fetch_add(1, Ordering::SeqCst);
    }

    fn try_login_again(&self) {
        self.tries.fetch_add(1, Ordering::SeqCst);
    }
}

#[async_trait]
impl GitHub for Watched {
    async fn fetch(&self, ask: &GitHubAsk) -> Result<GitHubFetched, PortError> {
        self.github_fetches.fetch_add(1, Ordering::SeqCst);
        self.github_ask.lock().expect("lock").clone_from(ask);
        if self.github_hangs.load(Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
        if let Some(error) = self.github_error.lock().expect("lock").clone() {
            return Err(error);
        }
        self.demo.github.fetch(ask).await
    }

    async fn pr(&self, id: &PrId) -> Result<Option<Pr>, PortError> {
        self.demo.github.pr(id).await
    }

    async fn look(&self, at: &Subject) -> Result<Content, PortError> {
        self.looks.acquire().await.expect("open").forget();
        if let Some(error) = self.github_error.lock().expect("lock").clone() {
            return Err(error);
        }
        let large = self.large_look.lock().expect("lock").clone();
        match large {
            Some(large) => Ok(large),
            None => self.demo.github.look(at).await,
        }
    }

    async fn pr_texts(&self, pr: &PrId) -> Result<PrTexts, PortError> {
        self.demo.github.pr_texts(pr).await
    }

    fn login_changed(&self) {
        self.github_logins.fetch_add(1, Ordering::SeqCst);
    }
}

impl Watched {
    fn github_asked(&self) -> GitHubAsk {
        self.github_ask.lock().expect("lock").clone()
    }
}

struct Setup {
    folder: TempDir,
    jira: Arc<Watched>,
    server: Server,
}

type Served = JoinHandle<Result<(), ConnectionError>>;

impl Setup {
    fn new(panics_at: usize) -> Self {
        let folder = TempDir::new().expect("temp dir");
        let store = Store::open(&folder.path().join("test.db")).expect("store");
        let demo = demo::ports(Timestamp::UNIX_EPOCH);
        let jira = Arc::new(Watched {
            demo: demo.clone(),
            fetches: AtomicUsize::new(0),
            panics_at,
            fetches_hang: AtomicBool::new(false),
            error: Mutex::default(),
            takes: Mutex::default(),
            github_fetches: AtomicUsize::new(0),
            github_ask: Mutex::default(),
            github_error: Mutex::default(),
            github_hangs: AtomicBool::new(false),
            github_logins: AtomicUsize::new(0),
            moves: Semaphore::new(0),
            logins: AtomicUsize::new(0),
            tries: AtomicUsize::new(0),
            story_asks: AtomicUsize::new(0),
            stories: Semaphore::new(0),
            story_error: Mutex::default(),
            forms: AtomicUsize::new(0),
            form_error: Mutex::default(),
            large: Mutex::default(),
            looks: Semaphore::new(0),
            large_look: Mutex::default(),
        });
        let ports = Ports {
            jira: jira.clone(),
            github: jira.clone(),
            ..demo
        };
        let server = Server::new(Engine::new(ports, store, true));
        Self {
            folder,
            jira,
            server,
        }
    }

    async fn synced() -> Self {
        let setup = Self::new(0);
        setup.server.engine.sync().await;
        setup
    }

    /// A connection that holds `size` bytes in each direction.
    fn open(&self, size: usize) -> (DuplexStream, Served) {
        let (ours, theirs) = duplex(size);
        let server = self.server.clone();
        let served = self.server.connections.spawn(async move {
            let (reader, writer) = tokio::io::split(theirs);
            server.serve(reader, writer).await
        });
        (ours, served)
    }

    /// Says hello and reads the welcome.
    async fn connect(&self, size: usize) -> (DuplexStream, Served) {
        let (mut client, served) = self.open(size);
        send(&mut client, ToEngine::Hello { protocol: PROTOCOL }).await;
        let welcome = read(&mut client).await;
        assert!(matches!(welcome, Some(ToUi::Welcome { busy: 0, .. })));
        (client, served)
    }

    fn now(&self) -> Arc<Snapshot> {
        self.server.engine.subscribe().borrow().clone()
    }

    fn fetches(&self) -> usize {
        self.jira.fetches.load(Ordering::SeqCst)
    }
}

async fn send(client: &mut DuplexStream, message: ToEngine) {
    write_frame(client, &message).await.expect("should write");
}

/// The clock jumps when all wait, so the limit costs no time.
async fn read(client: &mut DuplexStream) -> Option<ToUi> {
    let message = timeout(LIMIT, read_frame(client)).await;
    message.expect("should answer").expect("should read")
}

/// Waits until the engine shows the story as pending or no longer pending.
async fn until_pending(setup: &Setup, pending: bool) -> Arc<Snapshot> {
    let mut updates = setup.server.engine.subscribe();
    let fits = |s: &Arc<Snapshot>| s.pending.is_empty() != pending;
    let found = timeout(LIMIT, updates.wait_for(fits)).await;
    Arc::clone(&found.expect("should happen").expect("open"))
}

/// Reads on until the outcome with this number, and counts the snapshots.
async fn outcome(client: &mut DuplexStream, number: u64) -> (ActionOutcome, usize) {
    let mut snapshots = 0;
    loop {
        match read(client).await.expect("should stay connected") {
            ToUi::Outcome { id, outcome } if id == number => return (outcome, snapshots),
            ToUi::Snapshot(_) => snapshots += 1,
            _ => {}
        }
    }
}

fn act(id: u64, action: Action) -> ToEngine {
    ToEngine::Act {
        id,
        account: None,
        action,
        confirmed: true,
    }
}

fn move_to(column: &str) -> Action {
    Action::move_story(StoryKey(STORY.into()), status(column).id)
}

fn rank_last() -> Action {
    Action::Rank {
        key: StoryKey(STORY.into()),
        before: None,
    }
}

fn column(snapshot: &Snapshot) -> &str {
    let story = snapshot.stories.iter().find(|story| story.key.0 == STORY);
    &story.expect("story").status.name
}

#[tokio::test(start_paused = true)]
async fn a_client_that_says_nothing_is_closed_after_five_seconds() {
    let setup = Setup::synced().await;
    let start = Instant::now();
    let (_client, served) = setup.open(1024);

    let result = served.await.expect("no panic");

    assert!(matches!(result, Err(ConnectionError::NoHello)));
    assert_eq!(start.elapsed().as_secs(), 5);
}

#[tokio::test(start_paused = true)]
async fn a_slow_client_holds_up_nobody_and_skips_to_the_newest_snapshot() {
    let setup = Setup::synced().await;
    let (mut slow, _served) = setup.connect(256).await;
    let (mut fast, _served) = setup.connect(1 << 20).await;

    for id in 0..20 {
        send(&mut fast, act(id, rank_last())).await;
        let (result, _) = outcome(&mut fast, id).await;
        assert!(matches!(result, ActionOutcome::Done(_)), "{result:?}");
    }
    let newest = setup.server.engine.subscribe().borrow().revision;

    let mut revisions = Vec::new();
    while revisions.last() != Some(&newest) {
        match read(&mut slow).await {
            Some(ToUi::Snapshot(snapshot)) => revisions.push(snapshot.revision),
            other => panic!("unexpected: {other:?}"),
        }
    }
    assert!(revisions.len() <= 2, "{revisions:?}");
}

#[tokio::test(start_paused = true)]
async fn a_client_that_ignores_its_outcomes_is_disconnected() {
    let setup = Setup::synced().await;
    // Not even one snapshot fits, so the engine is stuck writing the first one.
    let (mut client, served) = setup.connect(64).await;

    let flood = async {
        for id in 0.. {
            let message = act(id, Action::undo(0));
            if write_frame(&mut client, &message).await.is_err() {
                return id;
            }
        }
        unreachable!()
    };
    let (sent, result) = tokio::join!(flood, served);

    let result = result.expect("no panic");
    assert!(
        matches!(result, Err(ConnectionError::TooSlow)),
        "{result:?}"
    );
    assert!(sent >= OPEN_ACTIONS as u64, "{sent}");
    assert_eq!(*setup.server.clients.borrow(), 0);
}

#[tokio::test(start_paused = true)]
async fn an_action_goes_on_after_its_client_left() {
    let setup = Setup::synced().await;
    let (mut client, served) = setup.connect(1 << 20).await;
    send(&mut client, act(1, move_to("In Progress"))).await;
    until_pending(&setup, true).await;

    drop(client);
    let _ = served.await.expect("no panic");
    assert_eq!(*setup.server.clients.borrow(), 0);
    setup.jira.moves.add_permits(1);

    let done = until_pending(&setup, false).await;
    assert_eq!(column(&done), "In Progress");
}

#[tokio::test(start_paused = true)]
async fn a_client_sees_the_change_before_its_outcome() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    setup.jira.moves.add_permits(1);
    send(&mut client, act(1, move_to("In Progress"))).await;

    let mut last = None;
    loop {
        match read(&mut client).await.expect("should stay connected") {
            ToUi::Snapshot(snapshot) => last = Some(snapshot),
            ToUi::CanUndo(_) => {}
            ToUi::Outcome { .. } => break,
            other => panic!("unexpected: {other:?}"),
        }
    }

    let last = last.expect("a snapshot");
    assert_eq!(column(&last), "In Progress");
    assert!(last.pending.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_second_hello_or_an_action_from_an_old_client_is_refused() {
    let setup = Setup::synced().await;
    let hello = ToEngine::Hello { protocol: PROTOCOL };
    let (mut twice, served) = setup.connect(1 << 20).await;
    send(&mut twice, hello).await;
    let result = served.await.expect("no panic");
    assert!(matches!(result, Err(ConnectionError::Unexpected)));

    let (mut old, served) = setup.open(1 << 20);
    send(&mut old, ToEngine::Hello { protocol: 0 }).await;
    send(&mut old, act(1, rank_last())).await;
    let result = served.await.expect("no panic");
    assert!(matches!(result, Err(ConnectionError::Unexpected)));
}

#[tokio::test(start_paused = true)]
async fn it_syncs_often_with_a_client_and_seldom_without() {
    let setup = Setup::new(0);
    let server = setup.server.clone();
    let syncing = tokio::spawn(async move { server.keep_synced().await });
    let seconds = |n| sleep(Duration::from_secs(n));

    seconds(119).await;
    assert_eq!(setup.fetches(), 1, "at the start");
    seconds(2).await;
    assert_eq!(setup.fetches(), 2, "after two minutes");
    seconds(60).await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    seconds(1).await;
    assert_eq!(setup.fetches(), 3, "at once, since the data is old");
    seconds(20).await;
    assert_eq!(setup.fetches(), 4, "every 20 seconds");
    send(&mut client, ToEngine::Sync).await;
    seconds(2).await;
    assert_eq!(setup.fetches(), 5, "when asked");
    syncing.abort();
}

#[tokio::test(start_paused = true)]
async fn a_new_login_is_used_at_once() {
    let setup = Setup::new(0);
    let server = setup.server.clone();
    let syncing = tokio::spawn(async move { server.keep_synced().await });
    sleep(Duration::from_secs(3)).await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    sleep(Duration::from_secs(3)).await;
    let before = setup.fetches();
    let counts = || {
        let count = |number: &AtomicUsize| number.load(Ordering::SeqCst);
        (count(&setup.jira.logins), count(&setup.jira.tries))
    };

    send(&mut client, ToEngine::LoginChanged(Service::Jira)).await;
    sleep(Duration::from_secs(3)).await;
    assert_eq!((setup.fetches(), counts()), (before + 1, (1, 0)));

    send(&mut client, ToEngine::Sync).await;
    sleep(Duration::from_secs(3)).await;
    assert_eq!((setup.fetches(), counts()), (before + 2, (1, 1)));
    syncing.abort();
}

#[tokio::test(start_paused = true)]
async fn a_sync_that_panics_does_not_end_the_syncing() {
    let setup = Setup::new(1);
    let server = setup.server.clone();
    let syncing = tokio::spawn(async move { server.keep_synced().await });

    sleep(Duration::from_secs(121)).await;

    assert_eq!(setup.fetches(), 2);
    assert!(!syncing.is_finished());
    syncing.abort();
}

#[tokio::test(start_paused = true)]
async fn a_demo_is_abandoned_ten_minutes_after_the_last_client() {
    let setup = Setup::synced().await;
    let start = Instant::now();
    let server = setup.server.clone();
    let abandoned = tokio::spawn(async move { server.abandoned().await });

    sleep(Duration::from_secs(9 * 60)).await;
    let (client, _served) = setup.connect(1 << 20).await;
    sleep(Duration::from_secs(60 * 60)).await;
    assert!(!abandoned.is_finished());
    drop(client);
    abandoned.await.expect("no panic");

    assert_eq!(start.elapsed().as_secs(), (9 + 60 + 10) * 60);
}

/// Only the agents of a demo are made up.
#[tokio::test(start_paused = true)]
async fn a_demo_is_not_abandoned_while_a_shell_runs() {
    let setup = Setup::synced().await;
    let start = Instant::now();
    let shell = setup.server.engine.pretend(SavedSession {
        id: Uuid::from_u128(1),
        account: None,
        program: Program::Shell,
        folder: "/home/alex/pay".into(),
        conversation: None,
        state: SessionState::Running { quiet_since: None },
        since: Timestamp::UNIX_EPOCH,
        notes: Vec::new(),
    });
    let server = setup.server.clone();
    let abandoned = tokio::spawn(async move { server.abandoned().await });

    sleep(Duration::from_secs(60 * 60)).await;
    assert!(!abandoned.is_finished());
    shell.send_modify(|told| told.state = SessionState::Finished);
    abandoned.await.expect("no panic");

    assert_eq!(start.elapsed().as_secs(), (60 + 10) * 60);
}

#[tokio::test(start_paused = true)]
async fn garbage_after_the_hello_ends_the_connection() {
    let setup = Setup::synced().await;
    let (mut client, served) = setup.connect(1 << 20).await;

    client.write_all(&[0, 0, 0, 1, b'?']).await.expect("write");

    let result = served.await.expect("no panic");
    assert!(matches!(result, Err(ConnectionError::Frame(_))));
}

#[tokio::test(start_paused = true)]
async fn what_a_client_could_undo_is_forgotten_when_it_leaves() {
    let setup = Setup::synced().await;
    let can_undo = || setup.server.engine.lock().undo.len();
    let (mut client, served) = setup.connect(1 << 20).await;
    send(&mut client, act(1, rank_last())).await;
    outcome(&mut client, 1).await;
    assert_eq!(can_undo(), 1);

    drop(client);
    served.await.expect("no panic").expect("a normal end");

    assert_eq!(can_undo(), 0);
}

/// Reads on until the outcome with this number. Returns what the client could undo
/// by then, if it heard of that.
async fn offer_before(client: &mut DuplexStream, number: u64) -> Option<Option<UndoOffer>> {
    let mut last = None;
    loop {
        match read(client).await.expect("a message") {
            ToUi::CanUndo(offer) => last = Some(offer),
            ToUi::Outcome { id, .. } if id == number => return last,
            _ => {}
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_client_hears_what_it_can_undo_before_the_outcome() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    setup.jira.moves.add_permits(2);

    send(&mut client, act(4, move_to("In Progress"))).await;

    let offer = offer_before(&mut client, 4).await;
    let offer = offer.expect("it was told").expect("a change");
    assert_eq!(offer.request, 4);
    assert_eq!(offer.what, "PAY-155 to In Progress");

    send(&mut client, act(5, Action::undo(offer.change))).await;
    assert_eq!(offer_before(&mut client, 5).await, Some(None));
}

#[tokio::test(start_paused = true)]
async fn a_client_does_not_hear_what_others_can_undo() {
    let setup = Setup::synced().await;
    let (mut other, _served) = setup.connect(1 << 20).await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    setup.jira.moves.add_permits(1);
    send(&mut client, act(1, move_to("In Progress"))).await;
    assert!(offer_before(&mut client, 1).await.is_some());

    send(&mut other, act(1, Action::undo(0))).await;

    assert_eq!(offer_before(&mut other, 1).await, None);
}

/// A skip only asks about the change before it, and nothing else is new then.
#[tokio::test(start_paused = true)]
async fn a_client_hears_that_a_skipped_change_is_no_longer_offered() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    let plan = |name: &str| Action::SetSprint {
        keys: vec![StoryKey(name.into())],
        sprint: None,
    };
    send(&mut client, act(1, plan("PAY-157"))).await;
    offer_before(&mut client, 1).await;
    send(&mut client, act(2, plan("PAY-158"))).await;
    let latest = offer_before(&mut client, 2).await.flatten();
    let undo = Action::undo(latest.expect("a change").change);
    let ask = |action| ToEngine::Act {
        id: 3,
        account: None,
        action,
        confirmed: false,
    };
    send(&mut client, ask(undo)).await;
    assert_eq!(offer_before(&mut client, 3).await, None, "it only asks");

    send(&mut client, ask(Action::SkipUndo)).await;

    let offer = offer_before(&mut client, 3).await.flatten();
    assert_eq!(offer.expect("a change").what, "PAY-157 to the backlog");
}
