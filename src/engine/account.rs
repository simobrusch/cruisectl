//! The Jira account of the user. It's connected when it's first needed, and
//! again after a new login.

use std::convert::identity;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use jiff::Timestamp;
use tokio::sync::Mutex;
use uuid::Uuid;

use super::blocking::NoAnswer;
use super::log::Hidden;
use super::settings_file::{Look, SettingsFile, too_slow};
use crate::cli::Service;
use crate::config::JiraConfig;
use crate::domain::{
    Created, IssueId, JiraAccount, NewStory, PostKind, SprintContents, SprintFacts, Status,
    StoryDetails, StoryForm, StoryKey,
};
use crate::jira::{JiraCloud, Limit, Memory, Web, Writer, connect_over, secret_forms};
use crate::ports::{
    AccountNow, Ask, Current, Fetched, Jira, LostPost, NewPost, NewSprint, NotPosted, OpenPost,
    PortError, Posted, RankMove, Refusal, SprintMove, SprintStart, StatusMove, Unplanned,
};
use crate::secrets::jira::{JiraToken, token_for};
use crate::secrets::{Reading, Secret, SecretStore, or_variable};

const FOREIGN: &str = "This token belongs to another account.";

type Env = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;
type NewWeb = Box<dyn Fn() -> Result<Web, PortError> + Send + Sync>;
/// The account in the settings and its board.
type Settings = Result<(JiraConfig, u64), PortError>;

/// What an account needs from outside.
pub struct Access {
    pub settings: SettingsFile,
    /// The profile as an option for the commands in messages, or empty.
    pub flags: String,
    pub store: Arc<dyn SecretStore>,
    pub env: Env,
    pub web: NewWeb,
    pub hidden: Hidden,
}

impl Access {
    /// Fails if the disk is too slow.
    fn settings_in_time(&self, look: Look) -> Result<Settings, NoAnswer> {
        let config = self.settings.read(look, identity)?;
        Ok(config.and_then(|config| {
            let jira = config.jira.and_then(|jira| Some((jira.board?, jira)));
            let (board, jira) = jira.ok_or_else(|| self.not_connected("setup"))?;
            Ok((jira, board))
        }))
    }

    fn settings(&self, look: Look) -> Settings {
        let settings = self.settings_in_time(look);
        settings.unwrap_or_else(|error| Err(too_slow(error)))
    }

    fn not_connected(&self, command: &str) -> PortError {
        let flags = &self.flags;
        not_connected(format!("Run: cruisectl {command}{flags}"))
    }
}

fn not_connected(next: String) -> PortError {
    let service = "Jira";
    PortError::NotConnected { service, next }
}

/// Always uses the login that counts now.
pub struct Account {
    access: Arc<Access>,
    login: StdMutex<Arc<Login>>,
}

impl Account {
    pub fn new(access: Access) -> Self {
        let access = Arc::new(access);
        let settings = access.settings(Look::First);
        let login = StdMutex::new(Login::new(&access, settings, Arc::default()));
        Self { access, login }
    }

    fn login(&self) -> MutexGuard<'_, Arc<Login>> {
        self.login.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whoever edits the settings by hand doesn't have to start anything again,
    /// as long as nobody is connected yet. If the disk is slow, what was read last stays.
    fn login_now(&self) -> Arc<Login> {
        let mut login = self.login();
        if !login.is_in_use()
            && let Ok(settings) = self.access.settings_in_time(Look::Again)
            && settings != login.settings
        {
            *login = login.with(settings);
        }
        login.clone()
    }
}

/// One login, from the question to the keyring to the end of its use. It never
/// becomes that of another account.
struct Login {
    access: Arc<Access>,
    settings: Settings,
    /// The keyring is asked only once somebody needs the token. What it said
    /// goes away with the connection.
    reading: StdMutex<Option<Arc<Reading>>>,
    /// Whether the keyring has a token, but for another account.
    is_foreign: AtomicBool,
    /// Shared with the logins of the same account.
    memory: Arc<Memory>,
    /// The connection, or why Jira doesn't take this login.
    jira: Mutex<Option<Result<Arc<JiraCloud>, PortError>>>,
}

impl Login {
    fn new(access: &Arc<Access>, settings: Settings, memory: Arc<Memory>) -> Arc<Self> {
        Arc::new(Self {
            settings,
            access: access.clone(),
            reading: StdMutex::default(),
            is_foreign: AtomicBool::default(),
            memory,
            jira: Mutex::default(),
        })
    }

    /// A new one, which asks the keyring again.
    fn next(&self) -> Arc<Self> {
        let settings = self.access.settings(Look::Changed);
        let memory = self.memory_for(&settings);
        Self::new(&self.access, settings, memory)
    }

    /// What the last login knew, unless the account is another one.
    fn memory_for(&self, settings: &Settings) -> Arc<Memory> {
        if self.settings.is_ok() && *settings == self.settings {
            self.memory.clone()
        } else {
            Arc::default()
        }
    }

    /// The same for other settings. The keyring isn't asked a second time.
    fn with(&self, settings: Settings) -> Arc<Self> {
        Arc::new(Self {
            memory: self.memory_for(&settings),
            settings,
            access: self.access.clone(),
            reading: StdMutex::new(self.reading().clone()),
            is_foreign: AtomicBool::default(),
            jira: Mutex::default(),
        })
    }

    fn reading(&self) -> MutexGuard<'_, Option<Arc<Reading>>> {
        self.reading.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    fn has_forgotten_the_token(&self) -> bool {
        self.reading().is_none()
    }

    /// Whether Jira answered this login, or is asked just now.
    fn is_in_use(&self) -> bool {
        self.jira.try_lock().map_or(true, |jira| jira.is_some())
    }

    /// Whether another try could end better.
    fn has_failed(&self) -> bool {
        let found_nothing = self.is_foreign.load(Ordering::Relaxed)
            || self.reading().as_ref().is_some_and(|x| x.found_nothing());
        let is_refused = |jira: &Option<Result<_, _>>| matches!(jira, Some(Err(_)));
        found_nothing || self.jira.try_lock().is_ok_and(|jira| is_refused(&jira))
    }

    fn account(&self) -> AccountNow {
        match &self.settings {
            Ok((jira, board)) => AccountNow::Known(JiraAccount {
                site: jira.site.clone(),
                email: jira.email.clone(),
                board: *board,
            }),
            Err(PortError::NotConnected { .. }) => AccountNow::Nobody,
            Err(_) => AccountNow::Unknown,
        }
    }

    /// Reads something from Jira.
    async fn read<T>(
        &self,
        read: impl AsyncFnOnce(&JiraCloud) -> Result<T, PortError>,
    ) -> Result<T, PortError> {
        let result = match self.connected().await {
            Ok(jira) => read(&jira).await,
            Err(error) => Err(error),
        };
        self.noted(result).await
    }

    /// Changes something in Jira. Its time includes that to connect.
    async fn change<T>(
        &self,
        change: impl AsyncFnOnce(Writer<'_>) -> Result<T, PortError>,
    ) -> Result<T, PortError> {
        let limit = Limit::start();
        let result = match limit.prepare(self.connected()).await {
            Ok(jira) => change(jira.writer(limit)).await,
            Err(error) => Err(error),
        };
        self.noted(result).await
    }

    /// A login that Jira no longer takes is not used again, since too many wrong
    /// ones block the account.
    async fn noted<T>(&self, result: Result<T, PortError>) -> Result<T, PortError> {
        if let Err(error @ PortError::Login { problem, .. }) = &result
            && problem.is_refused()
        {
            *self.jira.lock().await = Some(Err(error.clone()));
        }
        // Whoever shows it doesn't know the profile.
        result.map_err(|error| error.in_profile(&self.access.flags))
    }

    async fn connected(&self) -> Result<Arc<JiraCloud>, PortError> {
        let mut known = self.jira.lock().await;
        if let Some(known) = &*known {
            return known.clone();
        }
        let jira = self.connect().await.map(Arc::new);
        // Everything else can be better the next time.
        if matches!(jira, Ok(_) | Err(PortError::Login { .. })) {
            *known = Some(jira.clone());
        }
        jira
    }

    async fn connect(&self) -> Result<JiraCloud, PortError> {
        let (jira, board) = self.settings.as_ref().map_err(Clone::clone)?;
        let token = self.token(jira).await?;
        self.access.hidden.add(secret_forms(&jira.email, &token));
        let web = (self.access.web)()?;
        let (client, me) = connect_over(web, &jira.site, &jira.email, &token).await?;
        self.reading().take();
        tracing::info!("connected to Jira");
        Ok(JiraCloud::new(
            client,
            &jira.site,
            me,
            *board,
            self.memory.clone(),
        ))
    }

    async fn token(&self, jira: &JiraConfig) -> Result<Secret, PortError> {
        let start = || Arc::new(Reading::start(self.access.store.clone(), Service::Jira));
        let reading = self.reading().get_or_insert_with(start).clone();
        let found = token_for(jira, reading.answer().await, &*self.access.env);
        let is_foreign = matches!(found, Ok(JiraToken::Foreign));
        self.is_foreign.store(is_foreign, Ordering::Relaxed);
        match found {
            Ok(JiraToken::Stored(token) | JiraToken::Variable(token)) => Ok(token),
            Ok(JiraToken::Foreign) => {
                let flags = &self.access.flags;
                Err(not_connected(format!(
                    "{FOREIGN} Run: cruisectl login jira{flags}"
                )))
            }
            Ok(JiraToken::Missing) => {
                self.memory.keep_for(None);
                Err(self.access.not_connected("login jira"))
            }
            Err(error) => Err(not_connected(or_variable(error, Service::Jira))),
        }
    }
}

#[async_trait]
impl Jira for Login {
    async fn fetch(&self, ask: &Ask) -> Result<Fetched, PortError> {
        self.read(async |jira| jira.fetch(ask).await).await
    }

    async fn details(&self, key: &StoryKey, known: Option<u64>) -> Result<StoryDetails, PortError> {
        self.read(async |jira| jira.details(key, known).await).await
    }

    async fn move_story(&self, change: &StatusMove) -> Result<Status, PortError> {
        self.change(async |jira| jira.move_story(change).await)
            .await
    }

    async fn rank(&self, change: &RankMove) -> Result<(), PortError> {
        self.change(async |jira| jira.rank(change).await).await
    }

    async fn set_sprint(&self, change: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        let mut refused = Vec::new();
        let plan = async |jira: Writer<'_>| {
            let result = jira.set_sprint(change).await;
            result.map_err(|failed| {
                refused = failed.refused;
                failed.error
            })
        };
        let result = Box::pin(self.change(plan)).await;
        result.map_err(|error| Unplanned { error, refused })
    }

    async fn form(
        &self,
        project: Option<&str>,
        kind: Option<&str>,
    ) -> Result<StoryForm, PortError> {
        self.change(async |jira| jira.form(project, kind).await)
            .await
    }

    async fn create(&self, story: &NewStory) -> Result<Created, PortError> {
        self.change(async |jira| jira.create(story).await).await
    }

    async fn estimate(&self, id: &IssueId, points: f32) -> Result<(), PortError> {
        self.change(async |jira| jira.estimate(id, points).await)
            .await
    }

    async fn find_created(
        &self,
        project: &str,
        marks: &[Uuid],
        since: Timestamp,
    ) -> Result<Option<(Uuid, Created)>, PortError> {
        self.read(async |jira| jira.find_created(project, marks, since).await)
            .await
    }

    async fn take_back(&self, key: &StoryKey, mark: Uuid, is_sure: bool) -> Result<(), PortError> {
        self.change(async |jira| jira.take_back(key, mark, is_sure).await)
            .await
    }

    async fn open_post(&self, key: &StoryKey, kind: &PostKind) -> Result<OpenPost, PortError> {
        self.read(async |jira| jira.open_post(key, kind).await)
            .await
    }

    async fn post(&self, post: &NewPost) -> Result<Posted, NotPosted> {
        let sent = self.change(async |jira| match jira.post(post).await {
            Err(NotPosted::Error(error)) => Err(error),
            sent => Ok(sent),
        });
        sent.await?
    }

    async fn find_post(&self, lost: &LostPost) -> Result<Option<Posted>, PortError> {
        self.read(async |jira| jira.find_post(lost).await).await
    }

    async fn sprints(&self) -> Result<Vec<SprintFacts>, PortError> {
        self.read(async |jira| jira.sprints().await).await
    }

    async fn sprint(&self, id: u64) -> Result<SprintFacts, PortError> {
        self.read(async |jira| jira.sprint(id).await).await
    }

    async fn sprint_contents(&self, id: u64) -> Result<SprintContents, PortError> {
        self.read(async |jira| jira.sprint_contents(id).await).await
    }

    async fn create_sprint(&self, sprint: &NewSprint) -> Result<(), PortError> {
        self.change(async |jira| jira.create_sprint(sprint).await)
            .await
    }

    async fn start_sprint(&self, start: &SprintStart) -> Result<(), PortError> {
        self.change(async |jira| jira.start_sprint(start).await)
            .await
    }

    async fn drop_from_sprint(
        &self,
        sprint: u64,
        stories: &[IssueId],
    ) -> Result<Vec<IssueId>, PortError> {
        self.change(async |jira| jira.drop_from_sprint(sprint, stories).await)
            .await
    }

    async fn close_sprint(&self, sprint: &SprintFacts) -> Result<(), PortError> {
        self.change(async |jira| jira.close_sprint(sprint).await)
            .await
    }
}

#[async_trait]
impl Jira for Account {
    async fn fetch(&self, ask: &Ask) -> Result<Fetched, PortError> {
        self.login_now().fetch(ask).await
    }

    async fn details(&self, key: &StoryKey, known: Option<u64>) -> Result<StoryDetails, PortError> {
        self.login_now().details(key, known).await
    }

    async fn move_story(&self, change: &StatusMove) -> Result<Status, PortError> {
        self.login_now().move_story(change).await
    }

    async fn rank(&self, change: &RankMove) -> Result<(), PortError> {
        self.login_now().rank(change).await
    }

    async fn set_sprint(&self, change: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        self.login_now().set_sprint(change).await
    }

    async fn form(
        &self,
        project: Option<&str>,
        kind: Option<&str>,
    ) -> Result<StoryForm, PortError> {
        self.login_now().form(project, kind).await
    }

    async fn create(&self, story: &NewStory) -> Result<Created, PortError> {
        self.login_now().create(story).await
    }

    async fn estimate(&self, id: &IssueId, points: f32) -> Result<(), PortError> {
        self.login_now().estimate(id, points).await
    }

    async fn find_created(
        &self,
        project: &str,
        marks: &[Uuid],
        since: Timestamp,
    ) -> Result<Option<(Uuid, Created)>, PortError> {
        self.login_now().find_created(project, marks, since).await
    }

    async fn take_back(&self, key: &StoryKey, mark: Uuid, is_sure: bool) -> Result<(), PortError> {
        self.login_now().take_back(key, mark, is_sure).await
    }

    async fn open_post(&self, key: &StoryKey, kind: &PostKind) -> Result<OpenPost, PortError> {
        self.login_now().open_post(key, kind).await
    }

    async fn post(&self, post: &NewPost) -> Result<Posted, NotPosted> {
        self.login_now().post(post).await
    }

    async fn find_post(&self, lost: &LostPost) -> Result<Option<Posted>, PortError> {
        self.login_now().find_post(lost).await
    }

    async fn sprints(&self) -> Result<Vec<SprintFacts>, PortError> {
        self.login_now().sprints().await
    }

    async fn sprint(&self, id: u64) -> Result<SprintFacts, PortError> {
        self.login_now().sprint(id).await
    }

    async fn sprint_contents(&self, id: u64) -> Result<SprintContents, PortError> {
        self.login_now().sprint_contents(id).await
    }

    async fn create_sprint(&self, sprint: &NewSprint) -> Result<(), PortError> {
        self.login_now().create_sprint(sprint).await
    }

    async fn start_sprint(&self, start: &SprintStart) -> Result<(), PortError> {
        self.login_now().start_sprint(start).await
    }

    async fn drop_from_sprint(
        &self,
        sprint: u64,
        stories: &[IssueId],
    ) -> Result<Vec<IssueId>, PortError> {
        self.login_now().drop_from_sprint(sprint, stories).await
    }

    async fn close_sprint(&self, sprint: &SprintFacts) -> Result<(), PortError> {
        self.login_now().close_sprint(sprint).await
    }

    fn current(&self) -> Current {
        let login = self.login_now();
        Current {
            account: login.account(),
            jira: Some(login),
        }
    }

    fn login_changed(&self) {
        let mut login = self.login();
        *login = login.next();
    }

    /// A login that works stays, and a keyring that hasn't answered yet isn't
    /// asked a second time.
    fn try_login_again(&self) {
        let mut login = self.login();
        if login.has_failed() {
            *login = login.next();
        }
    }
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
