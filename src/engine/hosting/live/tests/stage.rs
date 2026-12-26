//! What the tests share: an engine with the stories of the demo, folders and logins that
//! do as they are told, and a note of all that was done.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;
use tempfile::TempDir;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::agent::live::{LiveAgents, LiveJob, LiveLogin, NotOpened, Opened};
use crate::agent::{AgentPlace, Logins};
use crate::config::Config;
use crate::domain::Reviewer;
use crate::domain::fixtures::key;
use crate::domain::work::{HandOver, WorkPlace, WorkRequest};
use crate::domain::{
    AgentAnswer, AgentOffer, AgentRequest, AgentStart, JiraAccount, Session, Sha, Snapshot,
};
use crate::engine::Engine;
use crate::engine::hosting::folders::{LiveFolders, Look, Opening};
use crate::engine::hosting::live::Live;
use crate::engine::hosting::{AgentLogins, Host};
use crate::engine::works::Failure;
use crate::engine::works::tests::stage::outside;
use crate::engine::works::tests::world::{Plan, World};
use crate::protocol::ActionOutcome;
use crate::pty::{self, Launch, Limits, Network};
use crate::store::{SavedSession, Store};
use crate::terminal::{Colors, Size};

/// Far more than anything here takes.
const PATIENCE: Duration = Duration::from_secs(60);
pub const SIZE: Size = Size {
    columns: 80,
    rows: 24,
};
pub const STORY: &str = "PAY-155";
pub const REPO: &str = "shop/billing-api";
/// Waits for a line, as an agent that waits for the user.
pub const WAITS: &str = "read -r line";

/// What the folders and the logins do, and what was asked of them.
pub struct Fake {
    pub folder: PathBuf,
    pub now: Mutex<Now>,
    did: Mutex<Vec<String>>,
    jobs: Mutex<Vec<LiveJob>>,
    /// Lets one work that is being put away go on, if it has to wait.
    pub go_on: Notify,
    /// The login isn't good any more.
    pub bad_login: Notify,
}

pub struct Now {
    pub script: String,
    /// The branch of the folder that an agent had before.
    pub before: Result<Option<String>, Failure>,
    pub notes: Vec<String>,
    pub opens: Result<(), Failure>,
    pub login_opens: Result<(), NotOpened>,
    pub looks: Result<Look, Failure>,
    pub takes_over: Result<Option<String>, Failure>,
    pub about_login: Option<String>,
    pub is_slow: bool,
    /// The same for the making of the folder.
    pub opens_slowly: bool,
    pub program: PathBuf,
    /// Is done while the login is opened.
    pub meanwhile: Option<Box<dyn FnOnce() + Send>>,
}

pub fn commit() -> Sha {
    Sha("1".repeat(40))
}

pub fn failure(why: &str) -> Failure {
    Failure {
        why: why.into(),
        again: false,
    }
}

impl Fake {
    fn new(folder: PathBuf) -> Self {
        let now = Now {
            script: WAITS.into(),
            before: Ok(None),
            notes: Vec::new(),
            opens: Ok(()),
            login_opens: Ok(()),
            looks: Ok(Look {
                commit: Some(commit()),
                remarks: Vec::new(),
            }),
            takes_over: Ok(None),
            about_login: None,
            is_slow: false,
            opens_slowly: false,
            program: "/bin/sh".into(),
            meanwhile: None,
        };
        Self {
            folder,
            now: Mutex::new(now),
            did: Mutex::default(),
            jobs: Mutex::default(),
            go_on: Notify::new(),
            bad_login: Notify::new(),
        }
    }

    pub fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().expect("no panic")
    }

    fn note(&self, what: impl Into<String>) {
        self.did.lock().expect("no panic").push(what.into());
    }

    /// Without the looks, which come again and again.
    pub fn did(&self) -> Vec<String> {
        let did = self.did.lock().expect("no panic");
        did.iter().filter(|what| *what != "look").cloned().collect()
    }

    pub fn looks(&self) -> usize {
        let did = self.did.lock().expect("no panic");
        did.iter().filter(|what| *what == "look").count()
    }

    /// The only agent that was prepared.
    pub fn job(&self) -> LiveJob {
        let mut jobs = self.jobs.lock().expect("no panic");
        assert_eq!(jobs.len(), 1);
        jobs.remove(0)
    }
}

fn on(work: &WorkPlace) -> String {
    format!("{} {}", work.repo, work.branch)
}

#[async_trait]
impl LiveFolders for Fake {
    async fn branch_at(&self, repo: &str, path: &Path) -> Result<Option<String>, Failure> {
        self.note(format!("branch of {repo}"));
        assert_eq!(path, self.folder);
        self.now().before.clone()
    }

    async fn open(&self, work: &WorkPlace) -> Result<Opening, Failure> {
        self.note(format!("open {}", on(work)));
        let is_slow = self.now().opens_slowly;
        if is_slow {
            self.go_on.notified().await;
        }
        let now = self.now();
        now.opens.clone()?;
        Ok(Opening {
            place: AgentPlace {
                folder: self.folder.clone(),
                git: "/git".into(),
                covered: Vec::new(),
                reads: Vec::new(),
                tools: Vec::new(),
                temp: "/temp".into(),
                network: Network::default(),
            },
            commit: commit(),
            notes: now.notes.clone(),
        })
    }

    async fn look(&self, _: &WorkPlace) -> Result<Look, Failure> {
        self.note("look");
        self.now().looks.clone()
    }

    async fn take_over(&self, work: &WorkPlace) -> Result<Option<String>, Failure> {
        let is_slow = self.now().is_slow;
        if is_slow {
            self.go_on.notified().await;
        }
        self.note(format!("take over {}", on(work)));
        self.now().takes_over.clone()
    }

    async fn leave(&self, place: &AgentPlace) {
        assert_eq!(place.temp, Path::new("/temp"));
        self.note("leave");
    }
}

#[async_trait]
impl LiveAgents for Arc<Fake> {
    async fn open(&self, place: &AgentPlace, job: LiveJob) -> Result<Opened, NotOpened> {
        self.note("login");
        self.jobs.lock().expect("no panic").push(job);
        let mut now = self.now();
        if let Some(meanwhile) = now.meanwhile.take() {
            meanwhile();
        }
        now.login_opens.clone()?;
        let launch = Launch {
            program: now.program.clone(),
            args: vec!["-c".into(), now.script.clone().into()],
            folder: place.folder.clone(),
            env: vec![("PATH".into(), "/usr/bin:/bin".into())],
            size: pty::Size {
                rows: 1,
                columns: 1,
            },
            limits: Limits::CleanUpOnly {
                in_work_folder: false,
            },
        };
        Ok(Opened {
            launch,
            login: Box::new(FakeLogin(self.clone())),
        })
    }
}

struct FakeLogin(Arc<Fake>);

#[async_trait]
impl LiveLogin for FakeLogin {
    async fn watch(&mut self, over: &CancellationToken) -> Option<String> {
        let bad = over.run_until_cancelled(self.0.bad_login.notified()).await;
        bad.map(|()| "The login belongs to somebody else.".into())
    }

    async fn finish(self: Box<Self>) -> Option<String> {
        self.0.note("login back");
        self.0.now().about_login.clone()
    }
}

struct NoLogins;

#[async_trait]
impl AgentLogins for NoLogins {
    async fn settle(&self) -> Logins {
        Logins {
            about: None,
            is_open: true,
        }
    }
}

pub fn of_repo(rest: &str) -> String {
    format!("[[repos]]\npath = \"~/billing\"\ngithub = \"{REPO}\"\nagents = [\"claude\"]\n{rest}")
}

/// An engine with agents in terminals. Works by themselves are made up too.
pub struct Stage {
    pub engine: Engine,
    pub fake: Arc<Fake>,
    pub settings: Arc<Mutex<String>>,
    works: Option<JoinHandle<()>>,
    world: Arc<World>,
    pub dir: TempDir,
}

impl Stage {
    pub async fn new() -> Self {
        let stage = Self::without_agents().await;
        stage.begin();
        stage
    }

    /// Nobody has set up what agents need, as in the demo.
    pub async fn without_agents() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        for name in ["billing", "api", "folder"] {
            std::fs::create_dir(dir.path().join(name)).expect("folder");
        }
        let folder = dir.path().canonicalize().expect("a path").join("folder");
        let plan = Plan {
            me: Some("github-alex".into()),
            is_endless: true,
            ..Plan::default()
        };
        let stage = Self {
            engine: engine(&dir),
            fake: Arc::new(Fake::new(folder)),
            settings: Arc::new(Mutex::new(of_repo(""))),
            works: None,
            world: Arc::new(World::new(plan)),
            dir,
        };
        stage.engine.sync().await;
        stage
    }

    fn begin(&self) {
        let live = self.live();
        self.begin_with_live(live);
    }

    fn live(&self) -> Live {
        let agents = Arc::new(self.fake.clone());
        let mut live = Live::new(self.fake.clone(), agents, self.dir.path());
        live.pause = Duration::from_millis(10);
        live
    }

    /// No story can be handed over there.
    pub async fn closed() -> Self {
        let stage = Self::without_agents().await;
        let host = stage.host().closed("Not yet.");
        stage.engine.set_host(host.with_live(stage.live()));
        stage
    }

    pub fn begin_with_live(&self, live: Live) {
        self.engine.set_host(self.host().with_live(live));
    }

    fn host(&self) -> Host {
        let (settings, home) = (self.settings.clone(), self.dir.path().to_path_buf());
        let read = move |_| {
            let text = settings.lock().expect("no panic").clone();
            let config = Config::parse(&text, Some(&home));
            config.map_err(|problems| problems[0].to_string())
        };
        let outside = outside(&self.world, Arc::new(self.engine.book()));
        Host::new(outside, Arc::new(NoLogins), Arc::new(read))
    }

    /// From now on, the engine does what it does by itself.
    pub async fn run(&mut self) {
        let engine = self.engine.clone();
        self.works = Some(tokio::spawn(async move { engine.run_works().await }));
        self.until(|now| now.works.is_some()).await;
    }

    /// Ends the sessions and waits for what follows, as a stop of the engine does it.
    pub async fn stop(&self) {
        self.engine.end_sessions(PATIENCE).await;
        self.engine.close_works().await;
        self.engine.give_up_running();
        self.engine.saved().await;
    }

    /// The next engine is there, on the same database.
    pub async fn next_engine(&mut self) {
        if let Some(works) = self.works.take() {
            works.abort();
        }
        self.engine = engine(&self.dir);
        self.engine.sync().await;
        self.begin();
    }

    /// As the last engine left them, which is closed.
    pub fn save(&self, sessions: &[SavedSession]) {
        let mut store = open_store(&self.dir);
        store.save_sessions(sessions).expect("save");
    }

    pub fn account(&self) -> Option<JiraAccount> {
        self.snapshot().account.clone()
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.engine.subscribe().borrow().clone()
    }

    pub async fn ask(&self, request: AgentRequest) -> AgentAnswer {
        let screen = (SIZE, Colors::default());
        self.engine.agent(self.account(), request, screen).await
    }

    pub async fn look(&self) -> AgentOffer {
        match self.ask(AgentRequest::Look(key(STORY))).await {
            AgentAnswer::Offer(offer) => *offer,
            other => panic!("{other:?}"),
        }
    }

    /// As the user agrees to it, without a change.
    pub async fn seen(&self) -> AgentStart {
        yes_to(&self.look().await)
    }

    pub fn handing_over(&self, branch: &str) -> HandOver {
        HandOver {
            story: key(STORY),
            account: self.account(),
            me: Some("github-alex".into()),
            repo: REPO.into(),
            agent: Some("claude".into()),
            model: None,
            branch: branch.into(),
            reviewer: Reviewer {
                id: "claude".into(),
                name: "Claude Code".into(),
                model: None,
            },
        }
    }

    pub async fn hand_over(&self, branch: &str) -> ActionOutcome {
        let request = WorkRequest::Start(self.handing_over(branch));
        self.engine.work(request).await
    }

    pub async fn begin_with(&self, start: AgentStart) -> AgentAnswer {
        self.ask(AgentRequest::Start(Box::new(start))).await
    }

    pub async fn start(&self) -> Uuid {
        match self.begin_with(self.seen().await).await {
            AgentAnswer::Started(session) => session,
            other => panic!("{other:?}"),
        }
    }

    pub async fn until(&self, fits: impl Fn(&Snapshot) -> bool) -> Arc<Snapshot> {
        let mut updates = self.engine.subscribe();
        let found = timeout(PATIENCE, updates.wait_for(|now| fits(now))).await;
        let Ok(found) = found else {
            panic!("it stays: {:?}", self.snapshot().sessions);
        };
        found.expect("an engine").clone()
    }

    pub async fn until_session(&self, id: Uuid, fits: impl Fn(&Session) -> bool) -> Session {
        let is_it = |x: &&Session| x.id == id && fits(x);
        let now = self
            .until(|now| now.sessions.iter().any(|x| is_it(&x)))
            .await;
        let found = now.sessions.iter().find(is_it);
        found.expect("just seen").clone()
    }

    /// Its last note says where the files are.
    pub async fn until_put_away(&self, id: Uuid) -> Session {
        self.until_session(id, |x| {
            let last = x.notes.last();
            last.is_some_and(|note| note.starts_with("Its files are in "))
        })
        .await
    }

    pub fn files_are_there(&self) -> String {
        format!("Its files are in {}.", self.fake.folder.display())
    }
}

/// Without a word of their own.
pub fn yes_to(offer: &AgentOffer) -> AgentStart {
    let repo = &offer.repos[0];
    let agent = &repo.agents[0];
    AgentStart {
        story: offer.story.clone(),
        repo: repo.name.clone(),
        agent: agent.id.clone(),
        model: agent.model.clone(),
        branch: repo.branch.clone().expect("a branch"),
        instructions: offer.instructions.clone(),
        task: offer.task.clone(),
    }
}

fn engine(dir: &TempDir) -> Engine {
    // Only there may a script play an agent.
    Engine::new(crate::demo::ports(Timestamp::now()), open_store(dir), true)
}

fn open_store(dir: &TempDir) -> Store {
    Store::open(&dir.path().join("data.db")).expect("store")
}
