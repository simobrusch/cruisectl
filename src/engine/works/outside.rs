//! What the engine of the works needs from outside, so that tests can make it up.

use std::sync::Arc;

use async_trait::async_trait;
use jiff::Timestamp;
use tokio_util::sync::CancellationToken;

use crate::agent::{AgentEnd, AgentPlace, StepJob, StepRunner};
use crate::domain::Sha;
use crate::domain::weakened::{Agreed, WeakChange};
use crate::domain::work::{
    Answer, Facts, LoopLimits, LoopRules, Merged, Step, StepRecord, Tree, WeakId, Work, WorkId,
    WorkPlace,
};
use crate::ports::{GitHub, LoopDeed, LoopHands};
use crate::store::{Loaded, Note, NoteKind, SavedWork, StepLine, StoreError};

/// All that acts for the works. An agent gets none of it: only its own folder,
/// through the runner.
#[derive(Clone)]
pub struct Outside {
    pub runner: Arc<dyn StepRunner>,
    pub folders: Arc<dyn Folders>,
    pub github: Arc<dyn GitHub>,
    pub hands: Arc<dyn LoopHands>,
    pub clock: Arc<dyn Clock>,
    pub script: Arc<dyn Script>,
    pub book: Arc<dyn Book>,
}

pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}

/// The clock of this computer.
pub struct RealClock;

impl Clock for RealClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }
}

/// Why a step didn't do what it should.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// Fits into the question to the user, without a full stop.
    pub why: String,
    /// Whether another try may help.
    pub again: bool,
}

/// How a step ended that a stop can cut short.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cut<T> {
    Done(T),
    /// Nothing of it runs any more. What it had done by then is unknown.
    Stopped,
}

/// The folder of a work as it was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub base: Sha,
    /// The files of that commit.
    pub tree: Tree,
}

/// The newest commit of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Newest {
    pub commit: Sha,
    pub parents: Vec<Sha>,
    pub tree: Tree,
    /// The files that a merge of the main branch has written, as long as it isn't over. Its
    /// commit can be there already, but nothing can be pushed until then.
    pub open_merge: Option<Tree>,
}

/// The work folders, and all that Git and the tests do in them. Every call ends
/// only when nothing of it runs any more. An error of a call that only reads
/// means that nobody could look.
#[async_trait]
pub trait Folders: Send + Sync {
    async fn make(&self, work: &WorkPlace) -> Result<Start, Failure>;

    /// The folder with this branch, if it is there and whole.
    async fn find(&self, work: &WorkPlace) -> Result<Option<Start>, Failure>;

    /// Whether surely no program of an earlier step runs there any more.
    async fn is_quiet(&self, work: &WorkPlace) -> Result<bool, Failure>;

    /// The files that are there now.
    async fn tree(&self, work: &WorkPlace) -> Result<Tree, Failure>;

    /// What an agent gets to see, with an empty folder for this step. Give it back with
    /// [`Folders::leave_place`].
    async fn agent_place(&self, work: &WorkPlace) -> Result<AgentPlace, Failure>;

    /// Deletes what a step that is over has left in the folder for itself. If that isn't
    /// possible now, the next start of the engine does it.
    async fn leave_place(&self, place: &AgentPlace);

    /// Deletes what earlier engines and agents have left and nobody needs any more. Steps
    /// can run meanwhile.
    async fn clean_up(&self);

    /// Runs our tests. Returns whether they passed, also if there are none.
    async fn test(&self, work: &WorkPlace, stop: CancellationToken) -> Result<Cut<bool>, Failure>;

    async fn newest(&self, work: &WorkPlace) -> Result<Newest, Failure>;

    /// Commits all files if they are still these, or ends the merge that waits with
    /// them. Commits that an agent has made after `since` stay. `None` if there is
    /// nothing new.
    async fn commit(
        &self,
        work: &WorkPlace,
        since: &Sha,
        files: &Tree,
        message: &str,
    ) -> Result<Option<Sha>, Failure>;

    /// The weakened checks, also those that the user has accepted.
    async fn inspect(&self, work: &WorkPlace) -> Result<Vec<WeakChange>, Failure>;

    /// Pushes this commit, and never over one that somebody else has pushed.
    async fn push(&self, work: &WorkPlace, commit: &Sha) -> Result<(), Failure>;

    /// The commit that the branch has on GitHub, if it is there.
    async fn remote(&self, work: &WorkPlace) -> Result<Option<Sha>, Failure>;

    /// Merges the newest main branch into the one of the work, whose newest commit is
    /// this.
    async fn merge_main(&self, work: &WorkPlace, since: &Sha) -> Result<Merged, Failure>;

    /// Leaves a merge that is half done, so that this is the newest commit again
    /// and the files are the ones from before the merge. Does nothing if there is
    /// none.
    async fn leave_merge(&self, work: &WorkPlace, head: Option<&Sha>) -> Result<(), Failure>;
}

/// What an agent has said, as far as its step needs it.
#[derive(Clone, PartialEq, Eq)]
pub enum Reading {
    /// The text of the plan.
    Plan(String),
    /// What it says about the points that it was told about.
    Built(Vec<Answer>),
    /// The findings of our reviewer, which are saved together with the end of
    /// the step.
    Reviewed(Vec<Note>),
    /// It can't go on, in its words.
    GaveUp(String),
    Failed(Failure),
}

/// The words of the loop: what agents and GitHub get to read, and what the
/// answers mean. It changes nothing.
#[async_trait]
pub trait Script: Send + Sync {
    /// The program that does this step.
    fn program(&self, work: &Work, step: Step) -> String;

    /// The job for this step of an agent.
    async fn job(&self, saved: &SavedWork, record: &StepRecord) -> Result<StepJob, Failure>;

    /// What the agent has said after it came to its end.
    async fn read(&self, saved: &SavedWork, record: &StepRecord, end: &AgentEnd) -> Reading;

    async fn message(&self, saved: &SavedWork) -> Result<String, Failure>;

    /// The deed of a step on GitHub: the pull request to open, our part of its
    /// text, the review to ask for or the run to start again.
    async fn deed(&self, saved: &SavedWork, record: &StepRecord) -> Result<LoopDeed, Failure>;

    /// What GitHub and our reviewer say now. What couldn't be read is a gap in it.
    async fn facts(&self, github: &dyn GitHub, saved: &SavedWork) -> Facts;
}

/// Where works are saved. Each call saves all of it or nothing.
#[async_trait]
pub trait Book: Send + Sync {
    async fn works(&self) -> Result<Loaded<SavedWork>, StoreError>;

    async fn queue(&self) -> Result<Loaded<WorkId>, StoreError>;

    /// The weakened checks of a work that the user has accepted, with their reasons.
    async fn accepted(&self, work: WorkId) -> Result<Vec<(WeakId, Agreed)>, StoreError>;

    async fn save(&self, page: Page) -> Result<(), StoreError>;

    async fn save_queue(&self, queue: Vec<WorkId>) -> Result<(), StoreError>;
}

/// A work and what is new about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub saved: SavedWork,
    pub lines: Vec<StepLine>,
    pub notes: Vec<(NoteKind, Note)>,
}

/// What the user set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub limits: LoopLimits,
    pub rules: LoopRules,
    /// Rules of single repos, such as `shop/pay`.
    pub of_repos: Vec<(String, LoopRules)>,
}

impl Settings {
    pub fn rules_of(&self, repo: &str) -> LoopRules {
        let mut repos = self.of_repos.iter();
        let own = repos.find(|(name, _)| name.eq_ignore_ascii_case(repo));
        own.map_or(self.rules, |(_, rules)| *rules)
    }
}
