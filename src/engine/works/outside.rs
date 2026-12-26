//! What the engine of the works needs from outside, so that tests can make it up.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use jiff::Timestamp;
use tokio_util::sync::CancellationToken;

use super::review::Given;
use crate::agent::{AgentEnd, AgentPlace, StepJob, StepRunner, TestEnd, TestStop};
use crate::domain::Sha;
use crate::domain::pr_text::Places;
use crate::domain::weakened::{Agreed, FilePair, WeakChange};
use crate::domain::work::{
    Answer, Facts, LoopLimits, LoopRules, Merged, Step, StepRecord, Tree, WeakId, WorkId, WorkPlace,
};
use crate::ports::{GitHub, LoopDeed, LoopHands};
use crate::store::{Loaded, LostWork, Note, NoteKind, SavedWork, StepLine, StoreError, ToldStory};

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

/// What our tests said, and about which files.
#[derive(Clone, PartialEq, Eq)]
pub struct Tested {
    /// The files that they ran on: those that a commit would have, and nothing else.
    pub tree: Tree,
    /// `None` if the settings name no command, so nobody has tested anything.
    pub run: Option<TestRun>,
}

/// One run of the command of the settings, which came to its end or took too long.
#[derive(Clone, PartialEq, Eq)]
pub struct TestRun {
    pub command: String,
    pub end: TestEnd,
}

impl TestRun {
    pub fn has_passed(&self) -> bool {
        self.end.how == TestStop::Ended && self.end.code == Some(0)
    }
}

impl Tested {
    /// Also `true` if there is no command.
    pub fn is_fine(&self) -> bool {
        self.run.as_ref().is_none_or(TestRun::has_passed)
    }
}

/// Without what the tests wrote.
impl fmt::Debug for Tested {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let how = self.run.as_ref().map(|run| (run.end.how, run.end.code));
        f.debug_struct("Tested")
            .field("tree", &self.tree)
            .field("run", &how)
            .finish()
    }
}

/// The rules of a repo for those who work in it, as its main branch has them. An agent
/// can change those in its folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guide {
    /// The name and the text of each file.
    pub files: Vec<(String, String)>,
    /// What is there but can't be read, each with the reason and without a full stop.
    pub left_out: Vec<String>,
}

/// The text that the main branch has for the description of a new pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoTemplate {
    None,
    Text(String),
    /// Only a person can choose.
    Several,
    /// It is there but can't be read, or the settings name one that isn't there.
    Unread,
}

/// What a commit has changed since the branch and the main branch have parted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    /// All files of the commit.
    pub tree: Tree,
    pub files: Vec<FilePair>,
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

    /// A copy of exactly this commit, for an agent that only reads. Nothing that anybody
    /// does in the folder meanwhile gets into it. Give it back in the same way.
    async fn review_place(&self, work: &WorkPlace, commit: &Sha) -> Result<AgentPlace, Failure>;

    async fn changed(&self, work: &WorkPlace, commit: &Sha) -> Result<Changed, Failure>;

    /// Deletes what a step that is over has left in the folder for itself, and the copy if
    /// it had one. If that isn't possible now, the next start of the engine does it.
    async fn leave_place(&self, place: &AgentPlace);

    /// Deletes what earlier engines and agents have left and nobody needs any more. Steps
    /// can run meanwhile.
    async fn clean_up(&self);

    /// Runs our tests on a copy of the files that a commit would have, so that nothing
    /// else can make them pass. They change nothing in the folder, and what they do with
    /// Git ends with the copy.
    async fn test(&self, work: &WorkPlace, stop: CancellationToken)
    -> Result<Cut<Tested>, Failure>;

    /// `CLAUDE.md` and `AGENTS.md` as the main branch had them at the last fetch.
    async fn guide(&self, work: &WorkPlace) -> Result<Guide, Failure>;

    /// The template of the main branch as it was at the last fetch. `wanted` is its path in
    /// the settings.
    async fn template(
        &self,
        work: &WorkPlace,
        wanted: Option<&str>,
    ) -> Result<RepoTemplate, Failure>;

    /// The names of folders of this computer that an agent can have learned here, and that
    /// nobody else should read.
    async fn places(&self, work: &WorkPlace) -> Result<Places, Failure>;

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

/// Why there is no job for an agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoJob {
    Failed(Failure),
    /// GitHub gives no answer for now. Trying again later can help, and nobody has to do
    /// anything.
    Unreachable,
}

impl From<Failure> for NoJob {
    fn from(failure: Failure) -> Self {
        Self::Failed(failure)
    }
}

/// What an agent is told in a step.
#[derive(Clone)]
pub struct Assignment {
    pub job: StepJob,
    /// The story in it, to notice later that somebody has changed it.
    pub story: Option<ToldStory>,
    /// What a reviewer was given.
    pub given: Option<Given>,
}

/// The words of the loop: what agents and GitHub get to read, and what the
/// answers mean. It changes nothing.
#[async_trait]
pub trait Script: Send + Sync {
    /// The program that does this step, as far as these settings tell.
    fn program(&self, saved: &SavedWork, step: Step, settings: &Settings) -> String;

    /// The job for this step of an agent. It can take minutes while a service doesn't
    /// answer, and ends at once if nobody waits for it any more.
    async fn job(&self, saved: &SavedWork, record: &StepRecord) -> Result<Assignment, NoJob>;

    /// What the agent has said after it came to its end. `given` comes from its assignment.
    async fn read(
        &self,
        saved: &SavedWork,
        record: &StepRecord,
        given: Option<&Given>,
        end: &AgentEnd,
    ) -> Reading;

    /// What to keep of the words of an agent that has changed files.
    fn notes(&self, _: &StepRecord, _: &AgentEnd) -> Vec<(NoteKind, Note)> {
        Vec::new()
    }

    /// What to remember if the story has changed since an agent has read it last. Nobody
    /// is held up by a service that doesn't answer.
    async fn look_again(&self, saved: &SavedWork) -> Option<ToldStory>;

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

    /// Where the works are that can't be read.
    async fn lost(&self) -> Result<Vec<LostWork>, StoreError>;

    async fn queue(&self) -> Result<Loaded<WorkId>, StoreError>;

    /// All that is known about the steps of a work, the oldest first.
    async fn steps(&self, work: WorkId) -> Result<Loaded<StepLine>, StoreError>;

    async fn notes(&self, kind: NoteKind, work: WorkId) -> Result<Loaded<Note>, StoreError>;

    /// The weakened checks of a work that the user has accepted, with their reasons.
    async fn accepted(&self, work: WorkId) -> Result<Vec<(WeakId, Agreed)>, StoreError>;

    async fn save(&self, page: Page) -> Result<(), StoreError>;

    /// Saves a note while a step runs, before something happens that it is about.
    async fn keep(&self, work: WorkId, kind: NoteKind, note: Note) -> Result<(), StoreError>;

    /// Deletes a work that nobody needs any more.
    async fn forget(&self, work: WorkId) -> Result<(), StoreError>;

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
    pub reviewers: Vec<Reviewer>,
}

/// That another program reviews in a repo than the one that has written the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reviewer {
    pub repo: String,
    pub writer: String,
    pub program: String,
}

impl Settings {
    pub fn rules_of(&self, repo: &str) -> LoopRules {
        let mut repos = self.of_repos.iter();
        let own = repos.find(|(name, _)| name.eq_ignore_ascii_case(repo));
        own.map_or(self.rules, |(_, rules)| *rules)
    }

    /// The program that reviews what this one has written.
    pub fn reviewer_of<'a>(&'a self, repo: &str, writer: &'a str) -> &'a str {
        let mut reviewers = self.reviewers.iter();
        let other =
            reviewers.find(|one| one.repo.eq_ignore_ascii_case(repo) && one.writer == writer);
        other.map_or(writer, |one| &one.program)
    }
}
