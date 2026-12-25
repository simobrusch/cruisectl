use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::json;
use tempfile::TempDir;
use tokio::time::Instant;

use super::*;
use crate::cli::Service;
use crate::domain::{IssueId, Spot, StatusId, StoryKey};
use crate::engine::Engine;
use crate::engine::blocking::tests::{HANGS, hang, slow_down};
use crate::engine::settings_file::SOON;
use crate::jira::fake::data::Data;
use crate::jira::fake::{Fake, Reply, SITE, Seen};
use crate::jira::refused;
use crate::ports::{LoginProblem, Place, Ports, not_connected};
use crate::secrets::jira::entry;
use crate::secrets::tests::{Locked, MemoryStore};
use crate::secrets::{Secret, SecretStore};
use crate::store::Store;

const MYSELF: &str = "/rest/api/3/myself";
const TOKEN: &str = "made-up-token";
const JIRA: &str = "[jira]\nsite = \"example.atlassian.net\"\nemail = \"alex@example.com\"\n";

struct World {
    folder: TempDir,
    fake: Arc<Fake>,
    store: Arc<MemoryStore>,
    env: Arc<Mutex<Option<&'static str>>>,
    hidden: Hidden,
    /// How long the engine waits for the settings.
    soon: Duration,
    /// The last one in the keyring.
    token: Arc<Mutex<&'static str>>,
}

impl World {
    /// Everything that a connection needs is there.
    fn new() -> Self {
        Self::after([])
    }

    /// The same, but the first logins get these answers.
    fn after(first: impl IntoIterator<Item = Reply>) -> Self {
        let fake = Fake::start();
        let me = json!({"accountId": "alex-1", "displayName": "Alex"});
        for reply in first.into_iter().chain([Reply::json(200, &me)]) {
            fake.on("GET", SITE, MYSELF, reply);
        }
        fake.hold(Data::scrum());
        let world = Self {
            folder: TempDir::new().expect("temp dir"),
            fake: Arc::new(fake),
            store: Arc::default(),
            env: Arc::default(),
            hidden: Hidden::default(),
            soon: Duration::from_secs(2),
            token: Arc::new(Mutex::new(TOKEN)),
        };
        world.write(&format!("{JIRA}board = 7\n"));
        world.save(TOKEN);
        world
    }

    fn settings(&self) -> PathBuf {
        self.folder.path().join("work.toml")
    }

    fn write(&self, settings: &str) {
        fs::write(self.settings(), settings).expect("write");
    }

    fn save(&self, token: &'static str) {
        self.save_for("example.atlassian.net", "alex@example.com", token);
    }

    fn save_for(&self, site: &str, email: &str, token: &'static str) {
        *self.token.lock().expect("lock") = token;
        let jira = JiraConfig {
            site: site.into(),
            email: email.into(),
            board: None,
        };
        let saved = self
            .store
            .set(Service::Jira, &entry(&jira, &Secret::new(token)));
        saved.expect("should save");
    }

    fn account(&self) -> Account {
        self.account_with(self.store.clone())
    }

    fn account_with(&self, store: Arc<dyn SecretStore>) -> Account {
        let (env, fake, hidden) = (self.env.clone(), self.fake.clone(), self.hidden.clone());
        let token = self.token.clone();
        Account::new(Access {
            settings: SettingsFile::new(self.settings(), " --profile work").waiting(self.soon),
            flags: " --profile work".into(),
            store,
            env: Box::new(move |name| {
                assert_eq!(name, "CRUISECTL_JIRA_TOKEN");
                env.lock().expect("lock").map(String::from)
            }),
            web: Box::new(move || {
                let shown = hidden.redact(*token.lock().expect("lock"));
                assert_eq!(shown, "***", "it's hidden before anything is sent");
                Ok(Web::to_fake(&fake))
            }),
            hidden: self.hidden.clone(),
        })
    }

    /// How often someone tried to log in.
    fn logins(&self) -> usize {
        let seen = self.fake.seen();
        seen.iter().filter(|x| x.url.path() == MYSELF).count()
    }

    fn last_login(&self) -> String {
        let seen = self.fake.seen().pop().expect("a request");
        seen.headers["authorization"].clone()
    }
}

async fn stories(account: &Account) -> Result<Vec<StoryKey>, PortError> {
    let fetched = account.fetch(&Ask::everything()).await?;
    let stories = fetched.data.expect("data").stories.into_iter();
    Ok(stories.map(|story| story.key).collect())
}

fn is_rejected(error: &PortError) -> bool {
    let rejected = refused(LoginProblem::Rejected);
    *error == rejected.in_profile(" --profile work")
}

async fn problem(account: &Account) -> String {
    stories(account).await.expect_err("fails").to_string()
}

#[tokio::test]
async fn with_settings_and_a_token_the_board_is_read() {
    let world = World::new();
    let account = world.account();

    let stories = stories(&account).await.expect("should read");

    assert_eq!(stories.len(), 4);
    let login = "Basic YWxleEBleGFtcGxlLmNvbTptYWRlLXVwLXRva2Vu";
    assert_eq!(world.last_login(), login);
    assert_eq!(world.hidden.redact(login), "Basic ***");
    account.fetch(&Ask::default()).await.expect("should read");
    assert_eq!(world.logins(), 1);
}

#[tokio::test]
async fn what_is_missing_is_named_with_the_next_step() {
    let set_up = "No connection to Jira yet. Run: cruisectl setup --profile work";
    let world = World::new();
    let account = world.account();
    fs::remove_file(world.settings()).expect("remove");
    assert_eq!(problem(&account).await, set_up);
    for settings in ["", JIRA] {
        world.write(settings);

        assert_eq!(problem(&account).await, set_up, "{settings}");
    }

    // Whoever adds the line by hand doesn't have to start anything again.
    world.write(&format!("{JIRA}board = 7\n"));
    assert!(stories(&account).await.is_ok());

    let removed = world.store.delete(Service::Jira);
    assert!(removed.expect("should delete"));
    assert_eq!(
        problem(&world.account()).await,
        "No connection to Jira yet. Run: cruisectl login jira --profile work"
    );
}

#[tokio::test]
async fn a_mistake_in_the_settings_is_named() {
    let world = World::new();
    world.write(&format!("{JIRA}board = 0\n"));

    let text = problem(&world.account()).await;

    assert!(
        text.contains("work.toml, line 4: \"board\" must be")
            && text.ends_with("run: cruisectl setup --profile work"),
        "{text}"
    );
    assert!(world.fake.seen().is_empty());
}

/// Too many wrong logins block the account.
#[tokio::test]
async fn a_rejected_token_is_tried_again_only_when_asked() {
    let world = World::new();
    world.fake.on("GET", SITE, MYSELF, Reply::text(401, ""));
    let account = world.account();
    // The first answer was the good one.
    world.save("wrong-token");
    stories(&account).await.expect("should read");
    account.login_changed();

    for _ in 0..3 {
        let error = stories(&account).await.expect_err("fails");
        assert!(is_rejected(&error), "{error:?}");
        let command = "then run: cruisectl login jira --profile work";
        assert!(error.to_string().ends_with(command), "{error}");
    }
    assert_eq!(world.logins(), 2);

    account.try_login_again();
    stories(&account).await.expect_err("fails");
    assert_eq!(world.logins(), 3);
}

/// Such as one that expired.
#[tokio::test]
async fn a_token_that_stops_working_is_not_used_again() {
    let world = World::new();
    let account = world.account();
    stories(&account).await.expect("should read");
    let board = "/rest/agile/1.0/board/7/sprint";
    world.fake.on("GET", SITE, board, Reply::text(401, ""));
    stories(&account).await.expect_err("fails");
    let before = world.fake.seen().len();

    let error = stories(&account).await.expect_err("fails");

    assert!(is_rejected(&error), "{error:?}");
    assert_eq!(world.fake.seen().len(), before);
}

#[tokio::test]
async fn a_new_login_is_used_without_a_restart() {
    let world = World::new();
    let account = world.account();
    stories(&account).await.expect("should read");
    let old = world.last_login();
    world.save("new-token");

    // An ordinary sync by hand keeps the login that works.
    account.try_login_again();
    stories(&account).await.expect("should read");
    assert_eq!(world.last_login(), old);

    account.login_changed();
    stories(&account).await.expect("should read");
    assert_ne!(world.last_login(), old);
    assert_eq!(world.hidden.redact("new-token made-up-token"), "*** ***");
}

#[tokio::test]
async fn being_offline_is_no_reason_to_give_up() {
    let world = World::after(Some(Reply::text(200, "").lost()));
    let account = world.account();

    let error = stories(&account).await.expect_err("fails");
    assert!(matches!(error, PortError::NoAnswer(_)), "{error:?}");

    assert!(stories(&account).await.is_ok());
}

#[tokio::test(start_paused = true)]
async fn a_locked_keyring_is_waited_for_once() {
    let world = World::new();
    let (keyring, questions, unlock) = Locked::new();
    let account = world.account_with(Arc::new(keyring));
    let start = Instant::now();

    for _ in 0..2 {
        assert_eq!(
            problem(&account).await,
            "No connection to Jira yet. Your keyring didn't answer in 10 seconds. \
             Unlock it and try again. Without a keyring, set CRUISECTL_JIRA_TOKEN instead."
        );
        // Asking again would open another window over the first one.
        account.try_login_again();
    }

    assert_eq!(start.elapsed(), Duration::from_secs(10));
    // The variable is for those without a keyring.
    *world.env.lock().expect("lock") = Some(TOKEN);
    tokio::time::resume();
    assert!(stories(&account).await.is_ok());
    drop((unlock, account));
    assert_eq!(questions.iter().count(), 1);
}

#[tokio::test]
async fn a_keyring_that_failed_is_asked_again_with_the_next_sync_by_hand() {
    let world = World::new();
    world.store.delete(Service::Jira).expect("should delete");
    let account = world.account();
    problem(&account).await;
    world.save(TOKEN);
    problem(&account).await;

    account.try_login_again();

    assert!(stories(&account).await.is_ok());
}

/// The settings may have been edited since the login, or point somewhere else
/// because someone changed them.
#[tokio::test]
async fn a_token_goes_only_to_the_account_it_was_saved_for() {
    let foreign = "No connection to Jira yet. This token belongs to another account. \
                   Run: cruisectl login jira --profile work";
    let world = World::new();
    let account = world.account();
    for (site, email) in [
        ("other.atlassian.net", "alex@example.com"),
        ("example.atlassian.net", "sam@example.com"),
    ] {
        world.save_for(site, email, TOKEN);
        account.login_changed();
        assert_eq!(problem(&account).await, foreign);
    }
    let old_form = world.store.set(Service::Jira, &Secret::new(TOKEN));
    old_form.expect("should save");
    account.login_changed();
    assert_eq!(problem(&account).await, foreign);
    assert!(world.fake.seen().is_empty());

    // Whoever has logged in elsewhere since can go on with a sync by hand.
    world.save(TOKEN);
    account.try_login_again();
    assert!(stories(&account).await.is_ok());
}

#[tokio::test]
async fn no_token_goes_to_a_site_outside_of_jira_cloud() {
    let world = World::new();
    world.write(&format!("{JIRA}board = 7\n").replace("atlassian.net", "example.com"));

    let text = problem(&world.account()).await;

    assert!(
        text.contains("line 2: Write the address of your site"),
        "{text}"
    );
    assert!(world.fake.seen().is_empty());
}

#[tokio::test]
async fn the_answer_of_the_keyring_is_not_kept() {
    let world = World::new();
    let account = world.account();

    stories(&account).await.expect("should read");

    assert!(account.login().has_forgotten_the_token());
}

/// The two sites have stories with the same keys.
#[tokio::test]
async fn after_a_change_of_the_site_nothing_of_the_old_one_is_left() {
    const OTHER: &str = "other.atlassian.net";
    let world = World::new();
    let database = world.folder.path().join("data.db");
    let ports = Ports {
        jira: Arc::new(world.account()),
        ..not_connected()
    };
    let engine = Engine::new(ports, Store::open(&database).expect("store"), false);
    engine.sync().await;
    assert_eq!(engine.subscribe().borrow().stories.len(), 4);
    let before = world.fake.seen().len();

    let settings = format!("{JIRA}board = 7\n").replace(SITE, OTHER);
    world.write(&settings);
    engine.login_changed(Service::Jira);
    let now = engine.subscribe().borrow().clone();
    assert!(now.stories.is_empty() && now.me.id.is_empty());
    engine.sync().await;

    // The token is still that of the first site.
    let now = engine.subscribe().borrow().clone();
    assert!(now.stories.is_empty());
    assert!(
        now.problems[0].contains("belongs to another account"),
        "{:?}",
        now.problems
    );
    assert_eq!(world.fake.seen().len(), before, "nobody was asked");

    let me = json!({"accountId": "alex-2", "displayName": "Alex"});
    world.fake.on("GET", OTHER, MYSELF, Reply::json(200, &me));
    world.save_for(OTHER, "alex@example.com", "other-token");
    engine.login_changed(Service::Jira);
    engine.sync().await;

    let logins: Vec<_> = world.fake.seen()[before..]
        .iter()
        .map(Seen::login)
        .collect();
    assert!(!logins.is_empty());
    let is_right = |login: &String| login.ends_with(" alex@example.com:other-token");
    assert!(logins.iter().all(is_right), "{logins:?}");
    assert!(logins[0].starts_with(OTHER));
}

#[tokio::test]
async fn a_whole_story_is_read_with_the_same_login() {
    let world = World::new();
    let account = world.account();
    let key = stories(&account).await.expect("should read").remove(0);

    let details = account.details(&key, None).await.expect("should read");

    let page = format!("https://example.atlassian.net/browse/{key}");
    assert_eq!((details.url, world.logins()), (page, 1));
}

/// The engine gives up after a while, and then nobody could tell what became of
/// a change that is sent only now.
#[tokio::test]
async fn the_time_to_connect_counts_for_a_change() {
    let me = json!({"accountId": "alex-1", "displayName": "Alex"});
    let slow = Reply::json(200, &me).after(Duration::from_secs(14));
    let world = World::after([Reply::text(200, "").lost(), slow]);
    let account = world.account();
    // The keyring needs no more time than that.
    problem(&account).await;
    tokio::time::pause();
    let start = Instant::now();

    let moved = account.move_story(&to_done()).await;

    let text = "This took too long. Try again later.";
    assert_eq!(moved, Err(PortError::NotSent(text.into())));
    assert!(start.elapsed() < Duration::from_secs(14));
    let is_write = |seen: &Seen| seen.method != "GET";
    assert!(!world.fake.seen().iter().any(is_write));
}

fn to_done() -> StatusMove {
    StatusMove {
        id: IssueId("10001".into()),
        key: StoryKey("PAY-1".into()),
        expected: StatusId("1".into()),
        to: vec![StatusId("4".into())],
        via: None,
        fields: Vec::new(),
    }
}

/// Puts PAY-3 before PAY-2, which the lists don't show yet.
async fn ranked(world: &World, account: &Account) {
    world.fake.edit(|data| data.writes.lags = true);
    let change = RankMove {
        id: IssueId("10002".into()),
        key: StoryKey("PAY-2".into()),
        place: Place::Before(StoryKey("PAY-1".into())),
        expected: Spot {
            sprint: Some(1),
            previous: Some(StoryKey("PAY-1".into())),
            next: None,
        },
    };
    account.rank(&change).await.expect("should rank");
}

async fn order(account: &Account) -> Vec<String> {
    let fetched = account.fetch(&Ask::everything()).await.expect("a board");
    let stories = fetched.data.expect("data").stories;
    let keys = crate::domain::ranked(&stories, Some(1));
    keys.into_iter().map(|key| key.0).collect()
}

/// Otherwise the card would jump back.
#[tokio::test]
async fn our_changes_are_remembered_after_a_new_login() {
    let world = World::new();
    let account = world.account();
    assert_eq!(order(&account).await, ["PAY-1", "PAY-2"]);
    ranked(&world, &account).await;
    assert_eq!(order(&account).await, ["PAY-2", "PAY-1"]);

    account.login_changed();

    assert_eq!(order(&account).await, ["PAY-2", "PAY-1"]);
}

/// Another account can have stories with the same keys.
#[tokio::test]
async fn our_changes_are_forgotten_with_the_account() {
    let someone = json!({"accountId": "sam-1", "displayName": "Sam"});
    let changes: [fn(&World); 3] = [
        |world| {
            let settings = format!("{JIRA}board = 7\n").replace("alex@", "sam@");
            world.write(&settings);
            world.save_for(SITE, "sam@example.com", TOKEN);
        },
        // The same login, but Jira says that it belongs to someone else now.
        |_| {},
        // Logged out in between.
        |world| {
            world.store.delete(Service::Jira).expect("should delete");
        },
    ];
    for (number, change) in changes.into_iter().enumerate() {
        let world = World::new();
        let account = world.account();
        order(&account).await;
        ranked(&world, &account).await;

        change(&world);
        account.login_changed();
        match number {
            1 => {
                world
                    .fake
                    .on("GET", SITE, MYSELF, Reply::json(200, &someone));
                // The answers come one by one, and this is still the old one.
                order(&account).await;
                account.login_changed();
            }
            2 => {
                problem(&account).await;
                world.save(TOKEN);
                account.login_changed();
            }
            _ => {}
        }

        assert_eq!(order(&account).await, ["PAY-1", "PAY-2"], "{number}");
    }
}

/// Else the whole engine would stand still, and nobody could even stop it.
#[tokio::test]
async fn settings_that_hang_hold_nobody_up() {
    let world = World::new();
    let account = world.account();
    hang(&world.settings());
    let start = Instant::now();

    // What was read before still counts.
    assert_eq!(stories(&account).await.map(|all| all.is_empty()), Ok(false));
    for _ in 0..10 {
        account.login_changed();
    }
    assert!(start.elapsed() < HANGS / 2);

    let account = world.account();
    for _ in 0..10 {
        let why = stories(&account).await.expect_err("fails").to_string();
        assert_eq!(why, "The disk took too long.");
    }
    assert!(start.elapsed() < HANGS);
}

/// Such as with many repos on a slow network disk.
#[tokio::test]
async fn settings_on_a_slow_disk_still_lead_to_a_login() {
    let mut world = World::new();
    world.soon = SOON;
    let good = fs::read_to_string(world.settings()).expect("settings");
    fs::write(world.settings(), "[oops").expect("write");
    let account = world.account();
    slow_down(&world.settings(), Duration::from_secs(1), &good);

    let start = Instant::now();
    assert!(stories(&account).await.is_err());
    account.current();
    assert!(
        start.elapsed() < Duration::from_millis(800),
        "nobody waits for it"
    );

    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(stories(&account).await.is_ok());
}
