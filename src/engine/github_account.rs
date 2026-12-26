//! The GitHub login of the user. It's connected when it's first needed, and again
//! after a new login or other settings.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use jiff::Timestamp;
use tokio::sync::Mutex;

use super::blocking::NoAnswer;
use super::log::Hidden;
use super::settings_file::{Look, SettingsFile, too_slow};
use crate::cli::Service;
use crate::config::setup::github_remote;
use crate::config::{Config, GitHubConfig, RepoConfig, TokenFrom};
use crate::domain::{Content, Deed, Evidence, Made, Pr, PrId, Subject};
use crate::github::{Connected, Connecting, Failed, GitHubCloud, Source, Wanted, Watched};
use crate::ports::{
    AboutRepo, Found, GitHub, GitHubAsk, GitHubFetched, GitHubHands, PortError, PrTexts, Sent,
};
use crate::secrets::github::{GitHubToken, entry, token_for};
use crate::secrets::{Reading, Secret, SecretError, SecretStore, or_variable};

const FOREIGN: &str = "The token in your keyring is for another host.";

type Env = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;
type Connect = Box<dyn Fn(Wanted) -> Connecting + Send + Sync>;
type Settings = Result<Settled, PortError>;

/// What an account needs from outside.
pub struct GitHubAccess {
    pub settings: SettingsFile,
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

/// Whether the same login is meant.
fn is_same_login(one: &GitHubConfig, other: &GitHubConfig) -> bool {
    let login = |of: &GitHubConfig| (of.host.clone(), of.user.clone(), of.token);
    login(one) == login(other)
}

/// The repos on this GitHub: what the settings say, or else the remote of the
/// folder. Two folders can have the same one.
pub fn repos_on_github(config: &Config) -> Vec<String> {
    names(&with_names(config.clone()))
}

/// The same settings, but each repo has its name on GitHub if it has one. This goes to the
/// folders.
pub fn with_names(config: Config) -> Config {
    let named = |repo: RepoConfig| RepoConfig {
        github: (repo.github).or_else(|| github_remote(&repo.path, &config.github.host)),
        ..repo
    };
    Config {
        repos: config.repos.into_iter().map(named).collect(),
        ..config
    }
}

/// The repos that have a name, each one once.
fn names(config: &Config) -> Vec<String> {
    let mut repos: Vec<String> = Vec::new();
    for name in config.repos.iter().filter_map(|repo| repo.github.as_ref()) {
        if !repos.iter().any(|known| known.eq_ignore_ascii_case(name)) {
            repos.push(name.clone());
        }
    }
    repos
}

/// The environments of this repo for which a yes is enough. If two folders have the
/// same repo, that's only what both of them say. One that is missing counts too, as
/// far as the settings name its repo.
fn quick_environments(config: &Config, repo: &str) -> Vec<String> {
    let folders = config.repos.iter();
    let folders = folders.filter_map(|of| Some((of.github.clone()?, &of.quick_environments)));
    let missing = config.missing_repos.iter();
    let missing = missing.map(|of| (of.github.clone(), &of.quick_environments));
    let lists = folders.chain(missing);
    let lists = lists.filter(|(name, _)| name.eq_ignore_ascii_case(repo));
    let lists = lists.map(|(_, quick)| quick.clone());
    let both = |mut all: Vec<String>, more: Vec<String>| {
        all.retain(|name| more.contains(name));
        all
    };
    lists.reduce(both).unwrap_or_default()
}

impl GitHubAccess {
    /// Each repo has its name on GitHub if it has one. Fails if the disk is too slow.
    fn config(&self, look: Look) -> Result<Result<Config, PortError>, NoAnswer> {
        self.settings.read(look, with_names)
    }

    /// Fails if the disk is too slow.
    fn settings_in_time(&self, look: Look) -> Result<Settings, NoAnswer> {
        Ok(self.config(look)?.and_then(|config| {
            let repos = names(&config);
            if repos.is_empty() {
                let next = "Add a repo that is on GitHub to your settings.";
                return Err(not_connected(next.into()));
            }
            let github = config.github;
            Ok(Settled { github, repos })
        }))
    }

    fn settings(&self, look: Look) -> Settings {
        let settings = self.settings_in_time(look);
        settings.unwrap_or_else(|error| Err(too_slow(error)))
    }
}

fn not_connected(next: String) -> PortError {
    let service = "GitHub";
    PortError::NotConnected { service, next }
}

/// The ways to log in that the settings leave.
pub struct Ways {
    pub wanted: Wanted,
    /// Why the user's own token isn't one of them, although there could be one.
    pub why_not_own: Option<String>,
}

impl Ways {
    /// `stored` is what the keyring said, or `None` if nobody asked it because the
    /// settings want only `gh`.
    pub fn new(
        github: &GitHubConfig,
        stored: Option<Result<Option<Secret>, SecretError>>,
        env: &dyn Fn(&str) -> Option<String>,
        flags: &str,
    ) -> Result<Self, PortError> {
        let found = stored.map(|stored| token_for(&github.host, stored, env));
        let (own, why_not_own) = match found {
            Some(Ok(GitHubToken::Found(token))) => (Some(token), None),
            Some(Ok(GitHubToken::Foreign)) => (None, Some(FOREIGN.into())),
            Some(Ok(GitHubToken::Missing)) | None => (None, None),
            Some(Err(error)) => (None, Some(or_variable(error, Service::Github))),
        };
        if github.token == TokenFrom::Own && own.is_none() {
            let login = format!("Run: cruisectl login github{flags}");
            return Err(not_connected(match why_not_own {
                None => login,
                Some(why) if why == FOREIGN => format!("{why} {login}"),
                // Another token wouldn't help.
                Some(why) => why,
            }));
        }
        let wanted = Wanted {
            host: github.host.clone(),
            user: github.user.clone(),
            from: github.token,
            own,
            hidden: Hidden::default(),
            old: None,
        };
        Ok(Self {
            wanted,
            why_not_own,
        })
    }

    /// What to tell the user after a failed login. The text of the error comes last,
    /// as it can end with a command.
    pub fn explained(why_not_own: Option<String>, error: Failed) -> PortError {
        match (error, why_not_own) {
            // Our own token may be fine, and only nobody could read it.
            (Failed::Login(text), Some(why)) => Failed::Login(format!("{why} {text}")).into(),
            (error, _) => error.into(),
        }
    }
}

/// Always uses the login that counts now.
pub struct GitHubAccount {
    access: Arc<GitHubAccess>,
    login: StdMutex<Arc<Login>>,
}

impl GitHubAccount {
    pub fn new(access: GitHubAccess) -> Self {
        let access = Arc::new(access);
        let login = StdMutex::new(Login::new(&access, access.settings(Look::First)));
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
            && settings != login.settings()
        {
            *login = Login::new(&self.access, settings);
        }
        login.clone()
    }
}

/// A connection, and what the next login has to know of it.
struct Link {
    cloud: GitHubCloud,
    connected: Connected,
}

/// One login, from the question to `gh` or the keyring to the end of its use.
struct Login {
    access: Arc<GitHubAccess>,
    settings: StdMutex<Settings>,
    /// The keyring is asked only once somebody needs the token. What it said goes
    /// away with the connection.
    reading: StdMutex<Option<Arc<Reading>>>,
    /// The connection, or why GitHub doesn't take this login.
    link: Mutex<Option<Result<Arc<Link>, PortError>>>,
    /// The connection before this one. It is there for the user until it's clear
    /// what becomes of it.
    old: StdMutex<Option<Arc<Link>>>,
    /// Whether GitHub took the login once and doesn't any more.
    is_refused: AtomicBool,
    /// Why the last try to connect failed.
    problem: StdMutex<Option<String>>,
}

impl Login {
    fn new(access: &Arc<GitHubAccess>, settings: Settings) -> Arc<Self> {
        Self::after(None, access, settings)
    }

    fn after(old: Option<Arc<Link>>, access: &Arc<GitHubAccess>, settings: Settings) -> Arc<Self> {
        Arc::new(Self {
            access: access.clone(),
            settings: StdMutex::new(settings),
            reading: StdMutex::default(),
            link: Mutex::default(),
            old: StdMutex::new(old),
            is_refused: AtomicBool::default(),
            problem: StdMutex::default(),
        })
    }

    fn settings(&self) -> Settings {
        let settings = self.settings.lock();
        settings.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn reading(&self) -> MutexGuard<'_, Option<Arc<Reading>>> {
        self.reading.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn problem(&self) -> MutexGuard<'_, Option<String>> {
        self.problem.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn old(&self) -> MutexGuard<'_, Option<Arc<Link>>> {
        self.old.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether GitHub answered this login, or is asked just now.
    fn is_in_use(&self) -> bool {
        self.link.try_lock().map_or(true, |link| link.is_some())
    }

    /// The connection, if there is one already.
    fn link(&self) -> Option<Arc<Link>> {
        let link = self.link.try_lock().ok()?;
        link.as_ref()?.as_ref().ok().cloned()
    }

    /// The same, or the one before it as long as nobody knows more.
    fn link_now(&self) -> Option<Arc<Link>> {
        let old = self.old().clone();
        old.or_else(|| self.link())
    }

    /// Whether another try could end better.
    fn has_failed(&self) -> bool {
        let found_nothing = self.reading().as_ref().is_some_and(|x| x.found_nothing());
        let is_refused = |link: &Option<Result<_, _>>| matches!(link, Some(Err(_)));
        self.is_refused.load(Ordering::Relaxed)
            || found_nothing
            || self.link.try_lock().is_ok_and(|link| is_refused(&link))
    }

    /// Takes other settings that don't change the login. Returns whether it could.
    fn goes_on_with(&self, new: &Settings) -> bool {
        let old = self.settings();
        if *new == old {
            return true;
        }
        let (Ok(new), Ok(old), Some(link)) = (new, old, self.link()) else {
            return false;
        };
        if !is_same_login(&new.github, &old.github) {
            return false;
        }
        link.cloud
            .watch(new.repos.clone(), new.github.ai_reviewers.clone());
        let mut settings = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
        *settings = Ok(new.clone());
        true
    }

    async fn read<T>(
        &self,
        read: impl AsyncFnOnce(&GitHubCloud) -> Result<T, PortError>,
    ) -> Result<T, PortError> {
        let result = match self.connected().await {
            Ok(link) => read(&link.cloud).await,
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

    async fn connected(&self) -> Result<Arc<Link>, PortError> {
        let mut known = self.link.lock().await;
        if let Some(known) = &*known {
            return known.clone();
        }
        let link = self.connect().await.map(Arc::new);
        let problem = link.as_ref().err().cloned();
        let problem = problem.map(|error| error.in_profile(&self.access.flags).to_string());
        *self.problem() = problem;
        // Everything else can be better the next time.
        if matches!(link, Ok(_) | Err(PortError::Login { .. })) {
            *known = Some(link.clone());
        }
        // If it could stay, it is the new one.
        self.old().take();
        link
    }

    async fn connect(&self) -> Result<Link, PortError> {
        let Settled { github, repos } = self.settings()?;
        let stored = match github.token {
            TokenFrom::Gh => None,
            TokenFrom::Any | TokenFrom::Own => Some(self.stored().await),
        };
        let old = self.old().as_ref().map(|old| old.connected.clone());
        let stored = match (stored, &old) {
            // The keyring can't say whether there is another one now.
            (Some(Err(_)), Some(old)) if old.source == Source::Own => {
                Some(Ok(Some(entry(&github.host, &old.client.token()))))
            }
            (stored, _) => stored,
        };
        let ways = Ways::new(&github, stored, &*self.access.env, &self.access.flags)?;
        let Ways {
            wanted,
            why_not_own,
        } = ways;
        let hidden = self.access.hidden.clone();
        let wanted = Wanted {
            hidden,
            old,
            ..wanted
        };
        let connected = (self.access.connect)(wanted).await;
        let connected = connected.map_err(|error| Ways::explained(why_not_own, error))?;
        self.reading().take();
        tracing::info!("connected to GitHub");
        let watched = Watched {
            repos,
            ai_reviewers: github.ai_reviewers,
            teams: connected.abilities.teams,
            notifications: connected.abilities.notifications,
        };
        let cloud = GitHubCloud::new(connected.client.clone(), watched);
        Ok(Link { cloud, connected })
    }

    /// What the keyring has, which is asked only once.
    async fn stored(&self) -> Result<Option<Secret>, SecretError> {
        let start = || {
            let store = self.access.store.clone();
            Arc::new(Reading::start(store, Service::Github))
        };
        let reading = self.reading().get_or_insert_with(start).clone();
        reading.answer().await
    }
}

#[async_trait]
impl GitHub for GitHubAccount {
    async fn fetch(&self, ask: &GitHubAsk) -> Result<GitHubFetched, PortError> {
        let login = self.login_now();
        login.read(async |cloud| cloud.fetch(ask).await).await
    }

    async fn pr(&self, id: &PrId) -> Result<Option<Pr>, PortError> {
        let login = self.login_now();
        login.read(async |cloud| cloud.pr(id).await).await
    }

    async fn pr_with_evidence(&self, id: &PrId) -> Result<Option<(Pr, Evidence)>, PortError> {
        let login = self.login_now();
        login
            .read(async |cloud| cloud.pr_with_evidence(id).await)
            .await
    }

    async fn look(&self, at: &Subject) -> Result<Content, PortError> {
        let login = self.login_now();
        login.read(async |cloud| cloud.look(at).await).await
    }

    async fn about_repo(&self, repo: &str) -> Result<AboutRepo, PortError> {
        let login = self.login_now();
        login.read(async |cloud| cloud.about_repo(repo).await).await
    }

    async fn pr_texts(&self, pr: &PrId) -> Result<PrTexts, PortError> {
        let login = self.login_now();
        login.read(async |cloud| cloud.pr_texts(pr).await).await
    }

    fn login_changed(&self) {
        let settings = self.access.settings(Look::Changed);
        *self.login() = Login::new(&self.access, settings);
    }

    /// A login that works stays, and a keyring that hasn't answered yet isn't asked
    /// a second time. The user may also have edited the settings.
    fn try_login_again(&self) {
        let settings = self.access.settings_in_time(Look::Again);
        let mut login = self.login();
        let settings = settings.unwrap_or_else(|_| login.settings());
        if login.has_failed() || !login.goes_on_with(&settings) {
            *login = Login::new(&self.access, settings);
        } else if let Some(link) = login.link() {
            if link.cloud.could_gain() {
                *login = Login::after(Some(link), &self.access, settings);
            } else {
                link.cloud.try_login_again();
            }
        }
    }

    /// The settings are read again each time, unlike the rest of them: whoever takes an
    /// environment out has to count on it. With another login, the same name can be
    /// another repo.
    fn quick_environments(&self, repo: &str) -> Vec<String> {
        let login = self.login().clone();
        let (Ok(Ok(new)), Ok(old)) = (self.access.config(Look::Strict), login.settings()) else {
            return Vec::new();
        };
        if !is_same_login(&new.github, &old.github) {
            return Vec::new();
        }
        quick_environments(&new, repo)
    }
}

#[async_trait]
impl GitHubHands for GitHubAccount {
    /// To connect can take a minute, and the user would no longer wait for the deed
    /// by then. Nobody can have seen anything to act on before that either.
    async fn make(&self, me: &str, deed: &Deed) -> Result<Made, PortError> {
        let login = self.login_now();
        let Some(link) = login.link_now() else {
            let soon = || "GitHub isn't connected yet. Try again in a moment.".into();
            let why = login.problem().clone().unwrap_or_else(soon);
            return Err(PortError::NotSent(why));
        };
        login.noted(link.cloud.make(me, deed).await)
    }

    async fn find_out(&self, me: &str, deed: &Deed, sent: &Sent) -> Result<Found, PortError> {
        let login = self.login_now();
        let find = async |cloud: &GitHubCloud| cloud.find_out(me, deed, sent).await;
        login.read(find).await
    }

    async fn now(&self) -> Option<Timestamp> {
        self.login_now().link_now()?.cloud.now().await
    }
}

#[cfg(test)]
#[path = "github_account_tests.rs"]
pub(super) mod tests;
