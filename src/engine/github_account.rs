//! The GitHub login of the user. It's connected when it's first needed, and again
//! after a new login or other settings.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use jiff::Timestamp;
use tokio::sync::Mutex;

use super::log::Hidden;
use crate::cli::Service;
use crate::config::setup::github_remote;
use crate::config::{Config, GitHubConfig, TokenFrom, explain};
use crate::domain::{Content, Deed, Made, Subject};
use crate::github::{Connecting, Failed, GitHubCloud, Wanted, Watched};
use crate::ports::{Found, GitHub, GitHubAsk, GitHubFetched, GitHubHands, PortError, Sent};
use crate::secrets::{Reading, Secret, SecretStore, choose, encoded_forms, or_variable};

type Env = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;
type Connect = Box<dyn Fn(Wanted) -> Connecting + Send + Sync>;
type Settings = Result<Settled, PortError>;

/// What an account needs from outside.
pub struct GitHubAccess {
    pub settings: PathBuf,
    /// The profile as an option for the commands in messages, or empty.
    pub flags: String,
    pub store: Arc<dyn SecretStore>,
    pub env: Env,
    pub connect: Connect,
    pub hidden: Hidden,
}

/// What the settings say about GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Settled {
    github: GitHubConfig,
    repos: Vec<String>,
}

impl Settled {
    /// Whether the same login is meant.
    fn has_login_of(&self, other: &Self) -> bool {
        let login = |of: &Self| {
            (
                of.github.host.clone(),
                of.github.user.clone(),
                of.github.token,
            )
        };
        login(self) == login(other)
    }
}

/// The repos on this GitHub: what the settings say, or else the remote of the
/// folder. Two folders can have the same one.
pub fn repos_on_github(config: &Config) -> Vec<String> {
    let mut repos: Vec<String> = Vec::new();
    for repo in &config.repos {
        let named = repo.github.clone();
        let named = named.or_else(|| github_remote(&repo.path, &config.github.host));
        let is_new = |name: &String| !repos.iter().any(|known| known.eq_ignore_ascii_case(name));
        repos.extend(named.filter(is_new));
    }
    repos
}

impl GitHubAccess {
    fn settings(&self) -> Settings {
        let file = &self.settings;
        let config = if file.exists() {
            let config = Config::load(file);
            config.map_err(|problems| PortError::Refused(explain(file, &problems, &self.flags)))?
        } else {
            Config::default()
        };
        let repos = repos_on_github(&config);
        if repos.is_empty() {
            let next = "Add a repo that is on GitHub to your settings.";
            return Err(not_connected(next.into()));
        }
        let github = config.github;
        Ok(Settled { github, repos })
    }
}

fn not_connected(next: String) -> PortError {
    let service = "GitHub";
    PortError::NotConnected { service, next }
}

/// Always uses the login that counts now.
pub struct GitHubAccount {
    access: Arc<GitHubAccess>,
    login: StdMutex<Arc<Login>>,
}

impl GitHubAccount {
    pub fn new(access: GitHubAccess) -> Self {
        let access = Arc::new(access);
        let login = StdMutex::new(Login::new(&access, access.settings()));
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
            if settings != login.settings() {
                *login = Login::new(&self.access, settings);
            }
        }
        login.clone()
    }
}

/// One login, from the question to `gh` or the keyring to the end of its use.
struct Login {
    access: Arc<GitHubAccess>,
    settings: StdMutex<Settings>,
    /// The keyring is asked only once somebody needs the token. What it said goes
    /// away with the connection.
    reading: StdMutex<Option<Arc<Reading>>>,
    /// The connection, or why GitHub doesn't take this login.
    cloud: Mutex<Option<Result<Arc<GitHubCloud>, PortError>>>,
    /// Whether GitHub took the login once and doesn't any more.
    is_refused: AtomicBool,
}

impl Login {
    fn new(access: &Arc<GitHubAccess>, settings: Settings) -> Arc<Self> {
        Arc::new(Self {
            access: access.clone(),
            settings: StdMutex::new(settings),
            reading: StdMutex::default(),
            cloud: Mutex::default(),
            is_refused: AtomicBool::default(),
        })
    }

    fn settings(&self) -> Settings {
        let settings = self.settings.lock();
        settings.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn reading(&self) -> MutexGuard<'_, Option<Arc<Reading>>> {
        self.reading.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether GitHub answered this login, or is asked just now.
    fn is_in_use(&self) -> bool {
        self.cloud.try_lock().map_or(true, |cloud| cloud.is_some())
    }

    /// The connection, if there is one already.
    fn cloud_now(&self) -> Option<Arc<GitHubCloud>> {
        let cloud = self.cloud.try_lock().ok()?;
        cloud.as_ref()?.as_ref().ok().cloned()
    }

    /// Whether another try could end better.
    fn has_failed(&self) -> bool {
        let found_nothing = self.reading().as_ref().is_some_and(|x| x.found_nothing());
        let is_refused = |cloud: &Option<Result<_, _>>| matches!(cloud, Some(Err(_)));
        self.is_refused.load(Ordering::Relaxed)
            || found_nothing
            || self.cloud.try_lock().is_ok_and(|cloud| is_refused(&cloud))
    }

    /// Takes other settings that don't change the login. Returns whether it could.
    fn goes_on_with(&self, new: &Settings) -> bool {
        let old = self.settings();
        if *new == old {
            return true;
        }
        let (Ok(new), Ok(old), Some(cloud)) = (new, old, self.cloud_now()) else {
            return false;
        };
        if !new.has_login_of(&old) {
            return false;
        }
        cloud.watch(new.repos.clone(), new.github.ai_reviewers.clone());
        let mut settings = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
        *settings = Ok(new.clone());
        true
    }

    async fn read<T>(
        &self,
        read: impl AsyncFnOnce(&GitHubCloud) -> Result<T, PortError>,
    ) -> Result<T, PortError> {
        let result = match self.connected().await {
            Ok(cloud) => read(&cloud).await,
            Err(error) => Err(error),
        };
        self.noted(result)
    }

    /// The client itself never uses a login again that GitHub refused. Only a new
    /// one asks `gh` and the settings who it is now.
    fn noted<T>(&self, result: Result<T, PortError>) -> Result<T, PortError> {
        if let Err(PortError::Login { problem, .. }) = &result
            && problem.is_refused()
        {
            self.is_refused.store(true, Ordering::Relaxed);
        }
        // Whoever shows it doesn't know the profile.
        result.map_err(|error| error.in_profile(&self.access.flags))
    }

    async fn connected(&self) -> Result<Arc<GitHubCloud>, PortError> {
        let mut known = self.cloud.lock().await;
        if let Some(known) = &*known {
            return known.clone();
        }
        let cloud = self.connect().await.map(Arc::new);
        // Everything else can be better the next time.
        if matches!(cloud, Ok(_) | Err(PortError::Login { .. })) {
            *known = Some(cloud.clone());
        }
        cloud
    }

    async fn connect(&self) -> Result<GitHubCloud, PortError> {
        let Settled { github, repos } = self.settings()?;
        let own = match github.token {
            TokenFrom::Gh => Ok(None),
            TokenFrom::Any | TokenFrom::Own => self.own_token().await,
        };
        if github.token == TokenFrom::Own {
            let flags = &self.access.flags;
            let missing = || not_connected(format!("Run: cruisectl login github{flags}"));
            let own = own.clone().map_err(not_connected)?;
            own.ok_or_else(missing)?;
        }
        let wanted = Wanted {
            host: github.host,
            user: github.user,
            from: github.token,
            own: own.clone().ok().flatten(),
        };
        let connected = (self.access.connect)(wanted).await;
        let connected = connected.map_err(|error| match (error, own) {
            // Our own token may be fine, and only the keyring isn't.
            (Failed::Login(text), Err(keyring)) => Failed::Login(format!("{keyring} {text}")),
            (error, _) => error,
        })?;
        self.reading().take();
        tracing::info!("connected to GitHub");
        let watched = Watched {
            repos,
            ai_reviewers: github.ai_reviewers,
            notifications: connected.abilities.notifications,
        };
        Ok(GitHubCloud::new(connected.client, watched))
    }

    /// The token that the user made for cruisectl. The error says what to do.
    async fn own_token(&self) -> Result<Option<Secret>, String> {
        let service = Service::Github;
        let start = || Arc::new(Reading::start(self.access.store.clone(), service));
        let reading = self.reading().get_or_insert_with(start).clone();
        let found = choose(reading.answer().await, service, &*self.access.env);
        let found = found.map_err(|error| or_variable(error, service))?;
        if let Some(token) = &found {
            self.access.hidden.add(encoded_forms(token));
        }
        Ok(found)
    }
}

#[async_trait]
impl GitHub for GitHubAccount {
    async fn fetch(&self, ask: &GitHubAsk) -> Result<GitHubFetched, PortError> {
        let login = self.login_now();
        login.read(async |cloud| cloud.fetch(ask).await).await
    }

    async fn look(&self, at: &Subject) -> Result<Content, PortError> {
        let login = self.login_now();
        login.read(async |cloud| cloud.look(at).await).await
    }

    fn login_changed(&self) {
        let settings = self.access.settings();
        *self.login() = Login::new(&self.access, settings);
    }

    /// A login that works stays, and a keyring that hasn't answered yet isn't asked
    /// a second time. The user may also have edited the settings.
    fn try_login_again(&self) {
        let settings = self.access.settings();
        let mut login = self.login();
        if login.has_failed() || !login.goes_on_with(&settings) {
            *login = Login::new(&self.access, settings);
        } else if let Some(cloud) = login.cloud_now() {
            cloud.try_login_again();
        }
    }
}

#[async_trait]
impl GitHubHands for GitHubAccount {
    /// To connect can take a minute, and the user would no longer wait for the deed
    /// by then. Nobody can have seen anything to act on before that either.
    async fn make(&self, me: &str, deed: &Deed) -> Result<Made, PortError> {
        let login = self.login_now();
        let Some(cloud) = login.cloud_now() else {
            let text = "GitHub isn't connected yet. Try again in a moment.";
            return Err(PortError::NotSent(text.into()));
        };
        login.noted(cloud.make(me, deed).await)
    }

    async fn find_out(&self, me: &str, deed: &Deed, sent: &Sent) -> Result<Found, PortError> {
        let login = self.login_now();
        let find = async |cloud: &GitHubCloud| cloud.find_out(me, deed, sent).await;
        login.read(find).await
    }

    async fn now(&self) -> Option<Timestamp> {
        self.login_now().cloud_now()?.now().await
    }
}

#[cfg(test)]
#[path = "github_account_tests.rs"]
mod tests;
