//! What happens to the data when the account changes.

use async_trait::async_trait;
use rusqlite::Connection;

use super::fake::{Reply, after, failing};
use super::noted::rows;
use super::*;
use crate::domain::samples::account;
use crate::domain::{JiraAccount, LogEntry, Stage, StoryDetails};
use crate::ports::{
    AccountNow, Ask, Current, Fetched, Jira, Part, Ports, RankMove, Refusal, SprintMove, Unplanned,
};
use crate::store::wipe_tests::files_hold;
use jiff::{SignedDuration, Timestamp};

const NOT_SENT: &str = "This wasn't sent to Jira, because the account changed.";
const UNCLEAR: &str = "The account changed before Jira had answered, so it's unclear whether this \
    worked.";

const NOT_PINNED: &str = "the engine has to use the login that it looked at";

/// Which Jira counts, and for whom.
pub struct Switch(std::sync::Mutex<(AccountNow, Arc<Fake>)>);

impl Switch {
    fn new(account: JiraAccount, jira: &Arc<Fake>) -> Arc<Self> {
        let now = (AccountNow::Known(account), jira.clone());
        Arc::new(Self(std::sync::Mutex::new(now)))
    }

    fn to(&self, account: AccountNow, jira: &Arc<Fake>) {
        *self.0.lock().expect("lock") = (account, jira.clone());
    }

    fn jira(&self) -> Arc<Fake> {
        self.0.lock().expect("lock").1.clone()
    }

    pub fn ports(self: &Arc<Self>) -> Ports {
        Ports {
            jira: self.clone(),
            ..self.jira().ports()
        }
    }
}

/// Calls have to go to the login that the engine looked at. If it called this
/// one, they could end up at the account that has just taken its place.
#[async_trait]
impl Jira for Switch {
    async fn fetch(&self, _: &Ask) -> Result<Fetched, PortError> {
        panic!("{NOT_PINNED}")
    }

    async fn details(&self, _: &StoryKey, _: Option<u64>) -> Result<StoryDetails, PortError> {
        panic!("{NOT_PINNED}")
    }

    async fn move_story(&self, _: &StatusMove) -> Result<Status, PortError> {
        panic!("{NOT_PINNED}")
    }

    async fn rank(&self, _: &RankMove) -> Result<(), PortError> {
        panic!("{NOT_PINNED}")
    }

    async fn set_sprint(&self, _: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        panic!("{NOT_PINNED}")
    }

    fn current(&self) -> Current {
        let (account, jira) = self.0.lock().expect("lock").clone();
        Current {
            account,
            jira: Some(jira),
        }
    }
}

/// The titles of the others are also in the data from GitHub, which stays.
pub const NOT_IN_A_PULL_REQUEST: &str = "PAY-160";

pub fn other_site() -> JiraAccount {
    JiraAccount {
        site: "other.atlassian.net".into(),
        ..account()
    }
}

/// An engine with the data of the first account, and a Jira for the second.
/// Both have the same stories, so a mistake would go unnoticed.
pub struct Two {
    pub t: Setup,
    pub switch: Arc<Switch>,
    other: Arc<Fake>,
}

impl Two {
    pub async fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let fake = Fake::new();
        let switch = Switch::new(account(), &fake);
        let engine = Engine::with_pause(switch.ports(), open_store(&dir), false, Duration::ZERO);
        let me = Uuid::new_v4();
        engine.sync().await;
        engine.saved().await;
        let (t, other) = (
            Setup {
                engine,
                fake,
                me,
                dir,
            },
            Fake::new(),
        );
        Self { t, switch, other }
    }

    /// Nobody tells the engine.
    pub fn edit_settings(&self) {
        self.switch.to(AccountNow::Known(other_site()), &self.other);
    }

    /// The user logs in to the other site.
    pub fn change(&self) {
        self.edit_settings();
        self.t.engine.login_changed(Service::Jira);
    }

    /// A new engine on the same data.
    pub fn restart(&self) -> Engine {
        Engine::new(self.switch.ports(), open_store(&self.t.dir), false)
    }
}

/// The pull requests and sessions are of other services.
pub fn assert_empty(now: &Snapshot) {
    assert!(now.stories.is_empty() && now.sprints.is_empty() && now.columns.is_empty());
    assert!(now.pending.is_empty() && now.denied.is_empty());
    assert_eq!((now.me.id.as_str(), now.synced_at), ("", None));
    assert!(!now.prs.is_empty() && !now.sessions.is_empty());
}

/// What a start without any account in the settings would show.
fn saved_stories(t: &Setup) -> usize {
    let database = Connection::open(database(&t.dir)).expect("open");
    let sql = "SELECT count(*) FROM cache WHERE kind IN ('story', 'sprint')";
    let count = database.query_row(sql, [], |row| row.get::<_, i64>(0));
    usize::try_from(count.expect("count")).expect("a count")
}

fn log_of(engine: &Engine) -> Vec<LogEntry> {
    engine.subscribe().borrow().log.clone()
}

#[tokio::test(start_paused = true)]
async fn after_a_start_only_data_of_the_same_account_is_shown() {
    let board = JiraAccount {
        board: 8,
        ..account()
    };
    let email = JiraAccount {
        email: "sam@example.com".into(),
        ..account()
    };
    for now in [other_site(), board, email]
        .map(AccountNow::Known)
        .into_iter()
        .chain([AccountNow::Nobody])
    {
        let two = Two::new().await;
        two.t.act(move_to("PAY-142", "Done")).await;
        assert_eq!(two.restart().subscribe().borrow().stories.len(), 14);

        two.switch.to(now.clone(), &two.other);
        let engine = two.restart();

        assert_empty(&engine.subscribe().borrow());
        let log = log_of(&engine);
        assert_eq!((log.len(), log[0].result.as_str()), (1, "ok"));
        let is_elsewhere = now != AccountNow::Known(account())
            && !matches!(&now, AccountNow::Known(now) if now.site == account().site);
        let site = is_elsewhere.then(|| account().site);
        assert_eq!(log[0].site, site, "{now:?}");
        engine.saved().await;
        assert_eq!(saved_stories(&two.t), 0, "{now:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_account_starts_with_nothing() {
    let two = Two::new().await;
    two.t.act(move_to("PAY-142", "Done")).await;

    let title = two.t.story(NOT_IN_A_PULL_REQUEST).title;
    assert!(files_hold(two.t.dir.path(), &title));

    two.change();

    assert_empty(&two.t.now());
    assert_eq!(two.t.now().log[0].site, Some(account().site));
    two.t.engine.saved().await;
    assert_eq!(saved_stories(&two.t), 0);
    assert!(!files_hold(two.t.dir.path(), &title));
    assert_eq!(two.t.undo().await, failed(NOTHING_TO_UNDO));

    two.t.engine.sync().await;
    two.t.engine.saved().await;
    assert_eq!(
        two.t.status("PAY-142"),
        "In Progress",
        "as the other site has it"
    );
    assert_eq!(two.other.changes(), [""; 0]);
    assert_eq!(two.restart().subscribe().borrow().stories.len(), 14);
}

#[tokio::test(start_paused = true)]
async fn an_answer_of_an_old_login_is_dropped() {
    let two = Two::new().await;
    two.t.fake.on_fetch(after(10));
    let sync = two.t.start_sync().await;

    two.change();
    wait_ms(1).await;

    assert!(sync.is_finished(), "nobody waits for it");
    wait_ms(15_000).await;
    two.t.engine.saved().await;
    assert_empty(&two.t.now());
    assert_eq!(saved_stories(&two.t), 0);
}

/// It may have arrived already, just before the new login.
#[tokio::test(start_paused = true)]
async fn an_answer_that_crosses_a_new_login_is_dropped_too() {
    let two = Two::new().await;
    let engine = &two.t.engine;
    let old = *engine.logins().borrow();
    let answer = two.t.fake.world.jira.fetch(&Ask::everything()).await;

    two.change();

    assert!(!engine.take_jira(old, answer.clone()));
    assert_empty(&two.t.now());
    assert!(engine.take_jira(*engine.logins().borrow(), answer));
    assert_eq!(two.t.now().stories.len(), 14);
}

#[tokio::test(start_paused = true)]
async fn changes_of_the_old_account_end_and_never_reach_the_new_one() {
    let two = Two::new().await;
    two.t.fake.on_change(after(10));
    let running = two.t.start(move_to("PAY-142", "Done")).await;
    let waiting = two.t.start(move_to("PAY-142", "To Do")).await;
    let sent = two.t.fake.changes();
    assert_eq!(sent.len(), 1);

    two.change();
    wait_ms(1).await;

    assert!(running.is_finished() && waiting.is_finished());
    assert_eq!(running.await.expect("act"), failed(UNCLEAR));
    assert_eq!(waiting.await.expect("act"), failed(NOT_SENT));
    assert_empty(&two.t.now());
    two.t.engine.sync().await;
    wait_ms(60_000).await;
    two.t.engine.saved().await;
    assert_eq!((two.t.fake.changes(), two.other.changes()), (sent, vec![]));
    assert_eq!(two.t.status("PAY-142"), "In Progress");
    let last = rows(&two.t).pop().expect("an entry");
    assert_eq!(
        (last.stage, last.result.as_str()),
        (Stage::Finished, UNCLEAR)
    );
    assert_eq!(last.site, Some(account().site));
}

/// Until Jira gets the change, only its entry in the log is saved.
#[tokio::test(start_paused = true)]
async fn a_change_that_was_about_to_be_sent_goes_nowhere() {
    for steps in 0..8 {
        let two = Two::new().await;
        let (engine, me) = (two.t.engine.clone(), two.t.me);
        let act = tokio::spawn(async move {
            let action = move_to("PAY-142", "Done");
            engine.act(me, 0, action, true).await
        });
        for _ in 0..steps {
            tokio::task::yield_now().await;
        }

        two.change();

        let outcome = act.await.expect("act");
        assert_eq!(two.other.changes(), [""; 0], "{steps}: {outcome:?}");
        let was_sent = !two.t.fake.changes().is_empty();
        assert!(!was_sent || outcome != failed(NOT_SENT), "{steps}");
    }
}

/// Such as with a new token.
#[tokio::test(start_paused = true)]
async fn a_new_login_of_the_same_account_keeps_the_board_and_the_changes() {
    let two = Two::new().await;
    two.t.fake.on_change(after(5));
    let running = two.t.start(move_to("PAY-142", "Done")).await;
    two.t.fake.on_fetch(after(10));
    let sync = two.t.start_sync().await;

    two.t.engine.login_changed(Service::Jira);
    wait_ms(1).await;

    assert!(sync.is_finished());
    assert_eq!(two.t.now().stories.len(), 14);
    assert!(matches!(running.await.expect("act"), Done(_)));
    two.t.fake.on_fetch(Reply::default());
    two.t.engine.sync().await;
    assert_eq!(two.t.status("PAY-142"), "Done");
    assert_eq!(two.t.now().log[0].site, None, "it's the site of now");
    assert!(matches!(two.t.undo().await, Done(_)));
}

/// The settings can be edited while nobody is logged in.
#[tokio::test(start_paused = true)]
async fn a_change_in_the_settings_is_noticed_without_a_new_login() {
    let two = Two::new().await;
    two.switch.to(AccountNow::Known(other_site()), &two.other);

    let outcome = two.t.act(move_to("PAY-142", "Done")).await;

    assert_eq!(outcome, failed(NOT_SENT));
    assert_eq!(
        (two.t.fake.changes(), two.other.changes()),
        (vec![], vec![])
    );
    assert_empty(&two.t.now());

    two.switch.to(AccountNow::Unknown, &two.other);
    two.t.engine.sync().await;
    assert_eq!(
        two.t.now().stories.len(),
        14,
        "a typing mistake isn't another account"
    );
}

#[tokio::test(start_paused = true)]
async fn another_person_behind_the_same_email_starts_with_nothing() {
    let two = Two::new().await;
    two.t.fake.on_change(after(30));
    let running = two.t.start(move_to("PAY-142", "Done")).await;
    two.t.fake.become_someone_else("sam-1");

    two.t.engine.sync().await;
    wait_ms(1).await;

    assert!(running.is_finished());
    assert_eq!(running.await.expect("act"), failed(UNCLEAR));
    let now = two.t.now();
    assert_eq!((now.me.id.as_str(), now.stories.len()), ("sam-1", 14));
    assert!(now.pending.is_empty());
}

#[tokio::test(start_paused = true)]
async fn after_a_logout_only_the_log_is_left() {
    let two = Two::new().await;
    two.t.act(move_to("PAY-142", "Done")).await;

    two.t.engine.logged_out(Service::Jira);

    assert_empty(&two.t.now());
    assert_eq!(two.t.now().log.len(), 1);
    two.t.engine.saved().await;
    assert_eq!(saved_stories(&two.t), 0);
    assert_eq!(two.t.undo().await, failed(NOTHING_TO_UNDO));
    assert_empty(&two.restart().subscribe().borrow());
}

/// The new board is ready before the old one is gone from the disk.
#[tokio::test(start_paused = true)]
async fn a_quick_sync_does_not_keep_the_old_board_on_the_disk() {
    let two = Two::new().await;
    let title = two.t.story(NOT_IN_A_PULL_REQUEST).title;
    let other = two.other.world.jira.fetch(&Ask::everything()).await;
    let mut other = other.expect("fetch");
    for story in &mut other.data.as_mut().expect("data").stories {
        story.title = "Another title".into();
    }

    two.change();
    let engine = &two.t.engine;
    assert!(engine.take_jira(*engine.logins().borrow(), Ok(other)));
    engine.saved().await;

    assert_eq!(saved_stories(&two.t), 14 + 2);
    assert!(!files_hold(two.t.dir.path(), &title));
}

/// Another account was not asked to wait, and nothing of its data is missing.
#[tokio::test(start_paused = true)]
async fn pauses_and_gaps_belong_to_the_old_account() {
    let two = Two::new().await;
    let engine = &two.t.engine;
    let mut data = two.t.fake.world.jira.fetch(&Ask::everything()).await;
    let answer = data.as_mut().expect("fetch");
    answer.missing = vec![Part::Stories(Some(42))];
    engine.change(|state| state.take_jira(data));
    assert!(!engine.lock().unread.lists.is_empty());
    let until = Timestamp::now() + SignedDuration::from_secs(600);
    two.t.fake.on_fetch(failing(PortError::Busy { until }));
    engine.sync().await;
    assert_eq!(two.t.now().pauses.len(), 1);
    engine.lock().save_age();

    two.change();

    assert_empty(&two.t.now());
    assert!(two.t.now().pauses.is_empty());
    assert!(engine.lock().unread.lists.is_empty());
    engine.saved().await;
    let meta = open_store(&two.t.dir).load_meta().expect("load");
    let meta = meta.expect("meta");
    assert_eq!((meta.synced_at, meta.account), (None, Some(other_site())));
    engine.sync().await;
    assert_eq!(two.t.now().stories.len(), 14);
}

/// The same key can be of a story in both accounts. The user pressed it before
/// the news of the other one came.
#[tokio::test(start_paused = true)]
async fn an_action_for_another_account_does_nothing() {
    let two = Two::new().await;
    let (engine, me) = (&two.t.engine, two.t.me);
    let old = two.t.now().account.clone();
    two.change();
    engine.sync().await;
    let shown = engine.subscribe().borrow().clone();
    assert_ne!(shown.account, old);

    for action in [move_to("PAY-142", "Done"), Action::undo(1)] {
        let outcome = engine.act_for(old.as_ref(), me, 1, action, true).await;

        assert_eq!(outcome, failed(NOT_SENT));
    }

    assert_eq!(two.other.changes(), [""; 0]);
    assert_eq!(engine.subscribe().borrow().stories, shown.stories);
    let action = move_to("PAY-142", "Done");
    let new = shown.account.as_ref();
    let outcome = engine.act_for(new, me, 2, action, true).await;
    assert_eq!(outcome, done("Moved PAY-142 to Done."));
}
