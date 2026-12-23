//! The Jira account of the user. It's connected when it's first needed, and
//! again after a new login.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use tokio::sync::Mutex;

use super::log::Hidden;
use crate::cli::Service;
use crate::config::{Config, JiraConfig, explain};
use crate::domain::{JiraAccount, Status, StoryDetails, StoryKey};
use crate::jira::{JiraCloud, Web, connect_over, secret_forms};
use crate::ports::{
    AccountNow, Ask, Current, Fetched, Jira, LoginProblem, PortError, RankMove, Refusal,
    SprintMove, StatusMove,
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
    pub settings: PathBuf,
    /// The profile as an option for the commands in messages, or empty.
    pub flags: String,
    pub store: Arc<dyn SecretStore>,
    pub env: Env,
    pub web: NewWeb,
    pub hidden: Hidden,
}

impl Access {
    fn settings(&self) -> Settings {
        let file = &self.settings;
        let config = if file.exists() {
            let config = Config::load(file);
            config.map_err(|problems| PortError::Refused(explain(file, &problems, &self.flags)))?
        } else {
            Config::default()
        };
        let jira = config.jira.and_then(|jira| Some((jira.board?, jira)));
        let (board, jira) = jira.ok_or_else(|| self.not_connected("setup"))?;
        Ok((jira, board))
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
        let login = StdMutex::new(Login::new(&access));
        Self { access, login }
    }

    fn login(&self) -> MutexGuard<'_, Arc<Login>> {
        self.login.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whoever edits the settings by hand doesn't have to start anything again,
    /// as long as nobody is connected yet.
    fn login_now(&self) -> Arc<Login> {
        let mut login = self.login();
        if !login.is_in_use() {
            let settings = self.access.settings();
            if settings != login.settings {
                *login = login.with(settings);
            }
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
    /// The connection, or why Jira doesn't take this login.
    jira: Mutex<Option<Result<Arc<JiraCloud>, PortError>>>,
}

impl Login {
    fn new(access: &Arc<Access>) -> Arc<Self> {
        Arc::new(Self {
            settings: access.settings(),
            access: access.clone(),
            reading: StdMutex::default(),
            is_foreign: AtomicBool::default(),
            jira: Mutex::default(),
        })
    }

    /// The same for other settings. The keyring isn't asked a second time.
    fn with(&self, settings: Settings) -> Arc<Self> {
        Arc::new(Self {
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

    /// Does something with Jira. A login that Jira no longer takes is not used
    /// again, since too many wrong ones block the account.
    async fn work<T>(
        &self,
        work: impl AsyncFnOnce(&JiraCloud) -> Result<T, PortError>,
    ) -> Result<T, PortError> {
        let result = self.try_to(work).await;
        // Whoever shows it doesn't know the profile.
        result.map_err(|error| error.in_profile(&self.access.flags))
    }

    async fn try_to<T>(
        &self,
        work: impl AsyncFnOnce(&JiraCloud) -> Result<T, PortError>,
    ) -> Result<T, PortError> {
        let jira = self.connected().await?;
        let result = work(&jira).await;
        if let Err(PortError::Login(problem @ (LoginProblem::Rejected | LoginProblem::Blocked))) =
            &result
        {
            *self.jira.lock().await = Some(Err(PortError::Login(problem.clone())));
        }
        result
    }

    async fn connected(&self) -> Result<Arc<JiraCloud>, PortError> {
        let mut known = self.jira.lock().await;
        if let Some(known) = &*known {
            return known.clone();
        }
        let jira = self.connect().await.map(Arc::new);
        // Everything else can be better the next time.
        if matches!(jira, Ok(_) | Err(PortError::Login(_))) {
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
        Ok(JiraCloud::new(client, &jira.site, me, *board))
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
            Ok(JiraToken::Missing) => Err(self.access.not_connected("login jira")),
            Err(error) => Err(not_connected(or_variable(error, Service::Jira))),
        }
    }
}

#[async_trait]
impl Jira for Login {
    async fn fetch(&self, ask: &Ask) -> Result<Fetched, PortError> {
        self.work(async |jira| jira.fetch(ask).await).await
    }

    async fn details(&self, key: &StoryKey, known: Option<u64>) -> Result<StoryDetails, PortError> {
        self.work(async |jira| jira.details(key, known).await).await
    }

    async fn move_story(&self, change: &StatusMove) -> Result<Status, PortError> {
        self.work(async |jira| jira.move_story(change).await).await
    }

    async fn rank(&self, change: &RankMove) -> Result<(), PortError> {
        self.work(async |jira| jira.rank(change).await).await
    }

    async fn set_sprint(&self, change: &SprintMove) -> Result<Vec<Refusal>, PortError> {
        self.work(async |jira| jira.set_sprint(change).await).await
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

    async fn set_sprint(&self, change: &SprintMove) -> Result<Vec<Refusal>, PortError> {
        self.login_now().set_sprint(change).await
    }

    fn current(&self) -> Current {
        let login = self.login_now();
        Current {
            account: login.account(),
            jira: Some(login),
        }
    }

    fn login_changed(&self) {
        *self.login() = Login::new(&self.access);
    }

    /// A login that works stays, and a keyring that hasn't answered yet isn't
    /// asked a second time.
    fn try_login_again(&self) {
        let mut login = self.login();
        if login.has_failed() {
            *login = Login::new(&self.access);
        }
    }
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
