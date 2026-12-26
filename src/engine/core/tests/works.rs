//! Works of agents in the engine: their start, their end and what the user sees and
//! wants of them. What a work does is tested where it is driven.

mod handing_over;
mod sources;
mod start_and_end;
mod wishes;

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;

use super::*;
use crate::agent::Logins;
use crate::config::Config;
use jiff::Timestamp;

use crate::domain::Reviewer;
use crate::domain::work::{HandOver, Hold, Phase, UserWish, WorkId, WorkRequest, WorkView};
use crate::engine::hosting::{AgentLogins, Host};
use crate::engine::server::Server;
use crate::engine::works::StoreBook;
use crate::engine::works::tests::stage::outside;
use crate::engine::works::tests::world::{Plan, World};
use crate::git::branch_name;

/// A repo of the demo, in which claude may work.
const REPO: &str = "shop/billing-api";
/// The login at GitHub in the demo.
const ME: &str = "github-alex";
const STORY: &str = "PAY-155";
/// Longer than any work takes here.
const FOREVER: Duration = Duration::from_secs(100 * 60 * 60);
const MINUTE: Duration = Duration::from_secs(60);

/// The logins of agents, made up.
#[derive(Default)]
struct FakeLogins {
    /// What it answers from now on.
    now: Mutex<Logins>,
    takes: Mutex<Duration>,
    asked: AtomicUsize,
}

impl FakeLogins {
    fn say(&self, about: Option<&str>, is_open: bool) {
        *self.now.lock().expect("no panic") = Logins {
            about: about.map(Into::into),
            is_open,
        };
    }

    fn take(&self, time: Duration) {
        *self.takes.lock().expect("no panic") = time;
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::Relaxed)
    }
}

#[async_trait]
impl AgentLogins for FakeLogins {
    async fn settle(&self) -> Logins {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let takes = *self.takes.lock().expect("no panic");
        sleep(takes).await;
        self.now.lock().expect("no panic").clone()
    }
}

/// An engine with works in a made-up world. The world stays when the engine ends.
struct Office {
    t: Setup,
    world: Arc<World>,
    logins: Arc<FakeLogins>,
    /// The text of the settings, or why they can't be read.
    settings: Arc<Mutex<Result<String, String>>>,
    /// The folder of the repo.
    home: TempDir,
    works: JoinHandle<()>,
}

fn of_repo(rest: &str) -> String {
    let repo = format!("[[repos]]\npath = \"~/billing\"\ngithub = \"{REPO}\"");
    format!("{repo}\nagents = [\"claude\"]\n{rest}\n")
}

impl Office {
    /// The works aren't running yet.
    async fn closed(plan: Plan) -> Self {
        let plan = Plan {
            me: Some(ME.into()),
            ..plan
        };
        let home = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(home.path().join("billing")).expect("create");
        Self {
            t: synced_engine().await,
            world: Arc::new(World::new(plan)),
            logins: Arc::default(),
            settings: Arc::new(Mutex::new(Ok(of_repo("")))),
            home,
            works: tokio::spawn(async {}),
        }
    }

    async fn open(plan: Plan) -> Self {
        let mut office = Self::closed(plan).await;
        office.run();
        office.until("loaded", |now| now.works.is_some()).await;
        office
    }

    fn host(&self) -> Host {
        let book: StoreBook = self.t.engine.book();
        let (settings, home) = (self.settings.clone(), self.home.path().to_path_buf());
        let read = move |_| {
            let text = settings.lock().expect("no panic").clone()?;
            let config = Config::parse(&text, Some(&home));
            config.map_err(|problems| problems[0].to_string())
        };
        let outside = outside(&self.world, Arc::new(book));
        Host::new(outside, self.logins.clone(), Arc::new(read))
    }

    fn run(&mut self) {
        self.run_with(self.host());
    }

    fn run_with(&mut self, host: Host) {
        self.t.engine.set_host(host);
        let engine = self.t.engine.clone();
        self.works = tokio::spawn(async move { engine.run_works().await });
    }

    /// Ends the engine as a stop does it.
    async fn stop(&self) {
        Server::new(self.t.engine.clone()).close().await;
    }

    /// The next engine is there, and has the last board. Its works don't run yet.
    async fn next_engine(&mut self) {
        let engine = Engine::new(self.t.fake.ports(), open_store(&self.t.dir), true);
        self.works.abort();
        self.t.engine = engine;
        self.t.engine.sync().await;
    }

    fn set(&self, settings: Result<&str, &str>) {
        let settings = settings.map(of_repo).map_err(Into::into);
        *self.settings.lock().expect("no panic") = settings;
    }

    fn problems(&self) -> Vec<String> {
        self.t.now().problems.clone()
    }

    async fn until(&self, what: &str, is_true: impl Fn(&Snapshot) -> bool) -> Arc<Snapshot> {
        let mut now = self.t.engine.subscribe();
        let found = tokio::time::timeout(FOREVER, now.wait_for(|now| is_true(now))).await;
        let Ok(found) = found else {
            panic!("never {what}: {:?}", self.t.now().works);
        };
        found.expect("an engine").clone()
    }

    async fn until_work(&self, what: &str, is_true: impl Fn(&WorkView) -> bool) -> WorkView {
        let is_there = |now: &Snapshot| now.works.iter().flatten().any(&is_true);
        let now = self.until(what, is_there).await;
        let mut works = now.works.iter().flatten();
        works.find(|work| is_true(work)).expect("a work").clone()
    }

    async fn until_held(&self) -> WorkView {
        self.until_work("held", |work| work.hold.is_some()).await
    }

    async fn until_phase(&self, phase: Phase) -> WorkView {
        let is_there = |work: &WorkView| work.phase == phase;
        self.until_work(&format!("{phase:?}"), is_there).await
    }

    /// As the settings say it now, or the usual ones if they are broken.
    fn branch(&self, of: &str) -> String {
        let text = self.settings.lock().expect("no panic").clone();
        let config = text.ok().and_then(|text| {
            let home = self.home.path();
            Config::parse(&text, Some(home)).ok()
        });
        let repo = config.as_ref().and_then(|config| config.repos.first());
        let pattern = repo.map_or(crate::config::DEFAULT_BRANCH, |repo| &repo.branch);
        let now = self.t.now();
        let mut stories = now.stories.iter();
        let story = stories.find(|story| story.key == key(of));
        let story = story.expect("the story");
        let branch = branch_name(pattern, &story.key, &story.title, &story.kind);
        branch.expect("a branch")
    }

    fn handing_over(&self) -> HandOver {
        self.handing_over_of(STORY)
    }

    fn handing_over_of(&self, story: &str) -> HandOver {
        HandOver {
            story: key(story),
            account: self.t.now().account.clone(),
            me: Some(ME.into()),
            repo: REPO.into(),
            agent: None,
            model: None,
            branch: self.branch(story),
            reviewer: Reviewer {
                id: "claude".into(),
                name: "Claude Code".into(),
                model: None,
            },
        }
    }

    /// Hands the story over, and returns its work.
    async fn begin(&self) -> WorkId {
        let request = WorkRequest::Start(self.handing_over());
        let outcome = self.t.engine.work(request).await;
        assert_eq!(outcome, done(&format!("{STORY} is handed to claude.")));
        self.works()[0].id
    }

    async fn tell(&self, work: WorkId, what: UserWish) -> ActionOutcome {
        let works = self.works();
        let mut works = works.iter().filter(|now| now.id == work);
        let seen = works.next().map_or(Timestamp::UNIX_EPOCH, |now| now.since);
        self.tell_about(work, seen, what).await
    }

    async fn tell_about(&self, work: WorkId, seen: Timestamp, what: UserWish) -> ActionOutcome {
        let request = WorkRequest::Tell { work, seen, what };
        self.t.engine.work(request).await
    }

    fn works(&self) -> Vec<WorkView> {
        self.t.now().works.clone().expect("loaded")
    }

    fn agents(&self) -> usize {
        self.world.truth().agents
    }
}
