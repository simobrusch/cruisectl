//! Git, GitHub, agents and tests, made up. The world keeps the truth and goes on
//! when an engine dies, and it panics at once about what must never happen.

use super::*;
use crate::ports::NamedTemplate;

/// How long each call takes.
pub const SHORT: Duration = Duration::from_secs(1);
/// How long an agent takes.
pub const LONG: Duration = Duration::from_secs(100);
/// The login that the works act for.
pub const ME: &str = "a1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub sha: Sha,
    pub parents: Vec<Sha>,
    pub files: String,
}

#[derive(Clone, Debug, Default)]
pub struct Folder {
    pub commits: Vec<Commit>,
    pub files: String,
    /// The files from before a merge that isn't finished. Until it is gone, nothing can be
    /// pushed.
    pub half_merge: Option<String>,
    /// How many use it now.
    users: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakePr {
    pub id: PrId,
    /// The login that opened it.
    pub by: String,
    pub branch: String,
    pub title: String,
    pub body: String,
    pub state: State,
    pub part: Option<String>,
    /// The commits for which Copilot was asked.
    pub asked: Vec<Sha>,
    /// Whether a person has changed the description since it was opened.
    pub is_edited: bool,
}

/// A test that is gone, with this ID.
pub fn weak_change(id: &str) -> WeakChange {
    WeakChange::Check(Weakened {
        id: WeakId(id.into()),
        kind: WeakKind::TestGone,
        path: "tests/pay.rs".into(),
        line: Some(3),
        was: "fn it_pays()".into(),
        now: String::new(),
        words: "The test it_pays is gone.".into(),
    })
}

/// A check of titles, as its workflow is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TitleCheck {
    pub name: &'static str,
    /// What the title has to begin with.
    pub wants: &'static str,
    /// It also runs when somebody changes the title, not only after a push.
    pub is_for_edits: bool,
}

/// What goes wrong, or is there from the beginning.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each one is a fact of its own"
)]
#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// The first files that are pushed have a failed check.
    pub needs_fix: bool,
    /// A run is cancelled at its first attempt.
    pub is_cancelled: bool,
    /// The main branch has something that conflicts.
    pub has_moved_main: bool,
    /// GitHub makes the next deed, but its answer gets lost.
    pub loses_answer: bool,
    /// Agents go on until somebody stops them.
    pub is_endless: bool,
    /// The main branch merges without a conflict.
    pub merges_cleanly: bool,
    /// The conversation is gone when an agent wants to go on with it.
    pub loses_conversation: bool,
    /// Nobody can tell whether a program of the last engine still runs.
    pub is_loud: bool,
    /// The agent changes nothing and is stopped by the limit of its provider.
    pub has_usage_limit: bool,
    /// GitHub doesn't answer, and surely gets nothing.
    pub is_offline: bool,
    /// The templates that GitHub offers for a repo without one of its own.
    pub owner_templates: Vec<NamedTemplate>,
    /// Copilot reviews by itself what is opened.
    pub has_review_rule: bool,
    /// GitHub doesn't show yet who was asked for a review.
    pub hides_reviewers: bool,
    /// Our own code panics before a commit of this work, and when it reads its facts.
    pub mistake: Option<WorkId>,
    /// Our own code panics when it reads what an agent of this work said.
    pub misreads: Option<WorkId>,
    /// Our own code panics when it is asked for the program of an agent.
    pub has_no_program: bool,
    /// Somebody else is logged in to GitHub now.
    pub has_other_login: bool,
    /// GitHub doesn't tell what a pull request says about itself.
    pub hides_texts: bool,
    /// How the next looks at these texts end, the last one first.
    pub bad_texts: Vec<PortError>,
    /// GitHub names a pull request, but doesn't show it.
    pub hides_prs: bool,
    /// So many pushes are refused by a hook of the repo.
    pub refused_pushes: usize,
    /// So many builds fail before their agent runs.
    pub failed_jobs: usize,
    /// Git can't read the commits.
    pub has_no_commits: bool,
    /// How long it takes to read the facts, if not a moment.
    pub facts_take: Option<Duration>,
    /// The next look for a deed gets this answer.
    pub bad_look: Option<PortError>,
    /// The next look at a pull request gets this answer.
    pub bad_read: Option<PortError>,
    /// The ID of a check that the agent weakened. See [`weak_change`].
    pub weakened: Option<String>,
    /// The login that the works act for, if it isn't [`ME`].
    pub me: Option<String>,
    /// The message of all commits, if it isn't the usual one.
    pub message: Option<String>,
    /// Our tests fail until the files have this.
    pub tests_want: Option<String>,
    /// The server that tests can't reach, if it is another one than `example.com`.
    pub blocked: Option<String>,
    /// The settings name no tests.
    pub has_no_tests: bool,
    /// The guide on the main branch.
    pub guide: Guide,
    /// The template of the main branch for pull requests.
    pub template: Option<String>,
    /// Everybody can read the repo.
    pub is_public: bool,
    /// GitHub doesn't say anything about the repo.
    pub hides_repo: bool,
    /// Only what it says about the repo doesn't arrive.
    pub loses_repo: bool,
    /// The first check hasn't ended yet.
    pub still_runs: bool,
    /// So many other checks have failed, each in a run of its own.
    pub others_fail: usize,
    /// GitHub doesn't say what time it is.
    pub has_no_time: bool,
    /// GitHub gives no answer about the repo.
    pub is_silent_about_repo: bool,
    /// Somebody else changes a description at the same moment as we do.
    pub has_busy_colleague: bool,
    /// People can change our part of a description.
    pub has_editors: bool,
    /// The titles of the pull requests that were merged last.
    pub titles: Vec<String>,
    pub title_check: Option<TitleCheck>,
    /// The user has sent the pull request to the team.
    pub is_sent: bool,
    /// Why runs failed, by their ID. Nobody may read the others.
    pub failures: BTreeMap<u64, WhyFailed>,
    /// How the next looks at one of these end, the last one first.
    pub bad_looks: Vec<PortError>,
}

#[derive(Default)]
pub struct Truth {
    pub plan: Plan,
    pub folders: HashMap<String, Folder>,
    pub remote: BTreeMap<String, Commit>,
    pub prs: Vec<FakePr>,
    pub attempts: BTreeMap<u64, u32>,
    /// The title that each run of the check for titles has seen.
    pub seen_titles: BTreeMap<u64, String>,
    /// What was read of GitHub because it is too long for the facts.
    pub looked: Vec<Subject>,
    /// What was sent to GitHub, in its order.
    pub deeds: Vec<String>,
    /// What each conversation has cost.
    pub prices: HashMap<Uuid, u64>,
    /// The steps that agents did.
    pub runs: Vec<(WorkId, String)>,
    /// The places that agents got and that nobody has given back.
    pub places: usize,
    /// How often old things were cleaned up.
    pub cleaned: usize,
    pub agents: usize,
    pub most_agents: usize,
    pub looks: usize,
    pub most_looks: usize,
}

pub struct World {
    truth: Mutex<Truth>,
    began: Instant,
    /// How many points were passed, and at which one everything stands still.
    points: Mutex<(usize, Option<usize>)>,
    pub died: Notify,
}

/// Counts somebody as long as it lives, also if the engine dies meanwhile.
pub struct Counted<'a>(&'a World, fn(&mut Truth) -> &mut usize);

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        *(self.1)(&mut self.0.truth()) -= 1;
    }
}

impl World {
    pub fn new(plan: Plan) -> Self {
        let truth = Truth {
            plan,
            attempts: BTreeMap::from([(7, 1)]),
            ..Truth::default()
        };
        Self {
            truth: Mutex::new(truth),
            began: Instant::now(),
            points: Mutex::new((0, None)),
            died: Notify::new(),
        }
    }

    pub fn truth(&self) -> MutexGuard<'_, Truth> {
        self.truth.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn time(&self) -> Timestamp {
        let passed = SignedDuration::try_from(self.began.elapsed()).expect("a short time");
        fixtures::at(1_000_000) + passed
    }

    pub fn count_agent(&self) -> Counted<'_> {
        let mut truth = self.truth();
        truth.agents += 1;
        truth.most_agents = truth.most_agents.max(truth.agents);
        Counted(self, |truth| &mut truth.agents)
    }

    pub fn count_look(&self) -> Counted<'_> {
        let mut truth = self.truth();
        truth.looks += 1;
        truth.most_looks = truth.most_looks.max(truth.looks);
        Counted(self, |truth| &mut truth.looks)
    }

    /// Lets the engine stand still for good at this point, as if it was killed.
    pub fn die_at(&self, point: Option<usize>) {
        self.points.lock().expect("points").1 = point;
    }

    pub fn points(&self) -> usize {
        self.points.lock().expect("points").0
    }

    /// A place where the engine can die.
    pub async fn point(&self) {
        let is_last = {
            let mut points = self.points.lock().expect("points");
            points.0 += 1;
            points.1 == Some(points.0)
        };
        if is_last {
            self.died.notify_one();
            std::future::pending::<()>().await;
        }
    }

    /// Uses a folder for a moment, and nobody else may do that then.
    pub async fn in_folder<T>(&self, work: &WorkPlace, act: impl FnOnce(&mut Truth) -> T) -> T {
        self.point().await;
        let user = self.enter(&work.branch);
        sleep(SHORT).await;
        let result = act(&mut self.truth());
        drop(user);
        self.point().await;
        result
    }

    pub fn enter(&self, branch: &str) -> InFolder<'_> {
        let mut truth = self.truth();
        let folder = truth.folders.entry(branch.into()).or_default();
        folder.users += 1;
        assert_eq!(folder.users, 1, "two of them are in the folder {branch}");
        InFolder(self, branch.into())
    }
}

/// Somebody who uses a folder.
pub struct InFolder<'a>(&'a World, String);

impl Drop for InFolder<'_> {
    fn drop(&mut self) {
        let mut truth = self.0.truth();
        let folder = truth.folders.get_mut(&self.1);
        folder.expect("a folder").users -= 1;
    }
}

impl Clock for World {
    fn now(&self) -> Timestamp {
        self.time()
    }
}
