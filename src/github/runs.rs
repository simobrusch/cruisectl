//! The pipeline runs of a repo, and the jobs of those that matter now.

mod memory;
pub(super) mod raw;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use serde::de::DeserializeOwned;

use self::memory::Memory;
use self::raw::{RawJob, RawRun, RawWorkflow};
use super::error::Failed;
use super::found::Found;
use super::pages::Page;
use super::reader::Reader;
use crate::clean::clean;
use crate::domain::{Job, Run};
use crate::ports::RunId;

/// How many of the newest runs to read.
const NEWEST: &str = "20";
/// How many of those that wait for approval, however old they are.
const WAITING: &str = "50";
const PER_PAGE: &str = "100";
/// A run with more jobs than this counts as one whose jobs nobody has read. No repo
/// has as many workflows.
const MOST_ITEMS: usize = 1000;
/// Each of them costs a request of its own.
const MOST_READ: usize = 10;
/// The answers are much shorter without them, and a run names pull requests of
/// other repos there as well.
const NO_PRS: (&str, &str) = ("exclude_pull_requests", "true");

type List = Arc<Found<Page<RawRun>>>;

/// Whose jobs to read, besides those of the run on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JobsDue {
    /// Only those that say how a run has ended.
    #[default]
    Ends,
    /// Those of runs that were started again too, if they can be new.
    Reruns,
    /// Those of all runs that aren't over too.
    All,
}

/// What it's time for, besides the list of the newest runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunsDue {
    pub jobs: JobsDue,
    /// Old runs that wait for approval.
    pub waiting: bool,
    /// The list of workflows, which seldom changes. It is also read when a run is of
    /// an unknown one.
    pub workflows: bool,
}

/// What to read of the runs of one repo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunRound<'a> {
    /// With its owner, such as `shop/pay`.
    pub repo: &'a str,
    /// Runs to read even if the list doesn't reach down to them.
    pub named: Vec<u64>,
    /// The run in front of the user, of whichever repo. Its jobs are read every time,
    /// with their steps.
    pub on_screen: Option<u64>,
    pub due: RunsDue,
    /// The caller has no earlier answer.
    pub whole: bool,
}

/// The runs of one repo. They name no pull request: whoever knows those finds it
/// by the branch and the commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadRuns {
    /// The newest first, each at its newest attempt. Those without jobs weren't asked
    /// for them this time.
    pub runs: Vec<Run>,
    /// Whether the repo has more than these.
    pub is_cut: bool,
    /// Those of [`RunRound::named`] that GitHub doesn't have.
    pub gone: Vec<RunId>,
    /// Why something other than the list of the newest runs couldn't be read.
    pub trouble: Option<Failed>,
}

/// Reads runs with one login, and remembers whose jobs it has read and what the
/// workflows are called.
#[derive(Debug, Default)]
pub struct Runs(Mutex<HashMap<String, Memory>>);

impl Runs {
    /// An error means that nothing is known about the runs of this repo.
    pub async fn read(&self, on: &Reader, round: &RunRound<'_>) -> Result<ReadRuns, Failed> {
        let mut asking = Asking::new(on, round)?;
        let newest = asking.list(&[NO_PRS, ("per_page", NEWEST)]).await?;
        let first: Vec<&RawRun> = items(&newest).collect();
        self.learn(&mut asking, &first, round.due.workflows).await?;
        let is_cut = matches!(*newest, Found::Part(..));
        let mut lists = vec![newest];
        // A list that isn't cut has them all.
        if is_cut && round.due.waiting {
            let query = [NO_PRS, ("per_page", WAITING), ("status", "waiting")];
            let waiting = asking.list(&query).await;
            lists.extend(asking.or_trouble(waiting));
        }
        let is_listed = |id: u64| lists.iter().any(|list| items(list).any(|run| run.id == id));
        let mut named = round.named.clone();
        named.retain(|id| !is_listed(*id));
        let (alone, gone) = self.named(&mut asking, named).await;

        let raw = lists.iter().flat_map(|list| items(list));
        let mut raw = newest_copies(raw.chain(alone.iter().map(|run| value(run))));
        if let Err(failed) = self.learn(&mut asking, &raw, false).await {
            asking.or_trouble::<()>(Err(failed));
            // Under another name, a run would look like one of another workflow.
            self.with_memory(round.repo, |memory| {
                raw.retain(|run| !memory.lacks_workflow(run));
            });
        }
        let (mut runs, due) = self.note(&raw, round);
        for key in due {
            if asking.is_over() {
                break;
            }
            let is_due = |run: &&mut Run| (run.id, run.attempt) == key;
            if let Some(run) = runs.iter_mut().find(is_due) {
                self.read_jobs(&mut asking, run).await;
            }
        }
        Ok(ReadRuns {
            runs,
            is_cut,
            gone,
            trouble: asking.trouble,
        })
    }

    /// The runs, and those whose jobs are to be read.
    fn note(&self, raw: &[&RawRun], round: &RunRound<'_>) -> (Vec<Run>, Vec<(u64, u32)>) {
        self.with_memory(round.repo, |memory| {
            memory.begin(round.whole);
            let run = |raw: &&RawRun| raw.to_run(round.repo, memory.workflow(raw));
            let runs: Vec<Run> = raw.iter().map(run).collect();
            let due = memory.due(&runs, round);
            (runs, due)
        })
    }

    /// Reads what the workflows are called, if it's time or one is unknown. An error
    /// means that one stays unknown.
    async fn learn(
        &self,
        asking: &mut Asking<'_>,
        raw: &[&RawRun],
        is_time: bool,
    ) -> Result<(), Failed> {
        let repo = asking.round.repo;
        let lacks_one = self.with_memory(repo, |memory| {
            raw.iter().any(|run| memory.lacks_workflow(run))
        });
        if !lacks_one && !is_time {
            return Ok(());
        }
        let list = match asking.workflows().await {
            Err(failed) if lacks_one => return Err(failed),
            list => asking.or_trouble(list),
        };
        if let Some(list) = list {
            self.with_memory(repo, |memory| memory.note_workflows(&list, raw));
        }
        Ok(())
    }

    /// Reads these runs one by one, and says which of them GitHub doesn't have. After
    /// one without an answer, the others have to wait for the next round, so that
    /// there is time left for the jobs.
    async fn named(
        &self,
        asking: &mut Asking<'_>,
        mut ids: Vec<u64>,
    ) -> (Vec<Arc<Found<RawRun>>>, Vec<RunId>) {
        let repo = asking.round.repo;
        self.with_memory(repo, |memory| memory.sort_named(&mut ids));
        let (mut runs, mut gone) = (Vec::new(), Vec::new());
        for id in ids {
            if asking.is_over() || asking.unanswered > 0 {
                break;
            }
            self.with_memory(repo, |memory| memory.ask_named(id));
            match asking.get(&["runs", &id.to_string()], &[NO_PRS]).await {
                // The repo is there, because its list was read.
                Err(Failed::NotFound) => gone.push(RunId {
                    repo: repo.into(),
                    id,
                }),
                run => runs.extend(asking.or_trouble(run)),
            }
        }
        (runs, gone)
    }

    async fn read_jobs(&self, asking: &mut Asking<'_>, run: &mut Run) {
        self.with_memory(&run.repo, |memory| memory.ask_jobs(run));
        let jobs = asking.jobs(run).await;
        let is_known = match asking.or_trouble(jobs) {
            Some(Jobs::All(jobs)) => {
                run.jobs = Some(jobs);
                true
            }
            Some(Jobs::TooMany) => true,
            Some(Jobs::OfOtherAttempt) | None => false,
        };
        if is_known {
            self.with_memory(&run.repo, |memory| memory.has_read(run));
        }
    }

    fn with_memory<T>(&self, repo: &str, work: impl FnOnce(&mut Memory) -> T) -> T {
        let mut memories = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        work(memories.entry(repo.into()).or_default())
    }
}

/// What GitHub says about the jobs of a run.
enum Jobs {
    All(Vec<Job>),
    TooMany,
    /// The run was started again after the list was read, or the jobs lag behind.
    OfOtherAttempt,
}

/// The requests of one round.
struct Asking<'a> {
    on: &'a Reader,
    round: &'a RunRound<'a>,
    owner: &'a str,
    name: &'a str,
    /// The first thing that went wrong.
    trouble: Option<Failed>,
    /// How many requests got no answer.
    unanswered: u32,
}

impl<'a> Asking<'a> {
    fn new(on: &'a Reader, round: &'a RunRound<'a>) -> Result<Self, Failed> {
        let Some((owner, name)) = round.repo.split_once('/') else {
            let text = format!(
                "\"{}\" is no repo of GitHub. Write it with its owner, such as shop/pay.",
                clean(round.repo)
            );
            return Err(Failed::NotSent(text));
        };
        Ok(Self {
            on,
            round,
            owner,
            name,
            trouble: None,
            unanswered: 0,
        })
    }

    async fn list(&self, query: &[(&str, &str)]) -> Result<List, Failed> {
        self.get(&["runs"], query).await
    }

    async fn workflows(&self) -> Result<Vec<RawWorkflow>, Failed> {
        let list = self.all(&["workflows"], &[], RawWorkflow::clone).await?;
        // Then all of them go by their file.
        Ok(list.unwrap_or_default())
    }

    async fn jobs(&self, run: &Run) -> Result<Jobs, Failed> {
        let id = run.id.to_string();
        let with_steps = self.round.on_screen == Some(run.id);
        let job = |job: &RawJob| (job.run_attempt, job.to_job(with_steps));
        let below = ["runs", &id, "jobs"];
        let jobs = self.all(&below, &[("filter", "latest")], job).await?;
        Ok(jobs.map_or(Jobs::TooMany, |jobs| jobs_of(run, jobs)))
    }

    /// The items of a whole list, or `None` if there are too many. The first page is
    /// mostly all there is, and costs nothing as long as it stays the same.
    async fn all<T: DeserializeOwned + Send + Sync + 'static, U>(
        &self,
        below: &[&str],
        query: &[(&str, &str)],
        make: impl Fn(&T) -> U,
    ) -> Result<Option<Vec<U>>, Failed> {
        let query = [query, &[("per_page", PER_PAGE)]].concat();
        let first: Arc<Found<Page<T>>> = self.get(below, &query).await?;
        if let Found::Whole(Page(items)) = &*first {
            return Ok(Some(items.iter().map(make).collect()));
        }
        let parts = self.parts(below);
        match self.on.pages::<T>(&parts, &query, MOST_ITEMS).await? {
            Found::Whole(items) => Ok(Some(items.iter().map(make).collect())),
            Found::Part(items, _) if items.len() >= MOST_ITEMS => Ok(None),
            Found::Part(..) => {
                let text = "GitHub didn't send the whole list in time. Try again.";
                Err(Failed::NoAnswer(text.into()))
            }
        }
    }

    async fn get<T: DeserializeOwned + Send + Sync + 'static>(
        &self,
        below: &[&str],
        query: &[(&str, &str)],
    ) -> Result<Arc<Found<T>>, Failed> {
        let answer = self.on.get(&self.parts(below), query).await?;
        Ok(answer.into_inner())
    }

    fn parts<'b>(&'b self, below: &[&'b str]) -> Vec<&'b str> {
        [&["repos", self.owner, self.name, "actions"], below].concat()
    }

    fn or_trouble<T>(&mut self, answer: Result<T, Failed>) -> Option<T> {
        answer
            .map_err(|failed| {
                self.unanswered += u32::from(matches!(failed, Failed::NoAnswer(_)));
                self.trouble.get_or_insert(failed);
            })
            .ok()
    }

    /// Whether the next request would fail in the same way. One without an answer can
    /// be bad luck, but each takes a while.
    fn is_over(&self) -> bool {
        let is_closed = matches!(
            self.trouble,
            Some(Failed::Login(_) | Failed::Limit { .. } | Failed::Offline | Failed::NotSent(_))
        );
        is_closed || self.unanswered > 1
    }
}

fn jobs_of(run: &Run, jobs: Vec<(Option<u32>, Job)>) -> Jobs {
    // Jobs that were not started again can still have the number of the attempt before.
    let newest = jobs.iter().filter_map(|(attempt, _)| *attempt).max();
    if newest.is_some_and(|attempt| attempt != run.attempt) {
        return Jobs::OfOtherAttempt;
    }
    Jobs::All(jobs.into_iter().map(|(_, job)| job).collect())
}

fn value<T>(found: &Found<T>) -> &T {
    let (Found::Whole(value) | Found::Part(value, _)) = found;
    value
}

fn items(list: &Found<Page<RawRun>>) -> impl Iterator<Item = &RawRun> {
    value(list).0.iter()
}

/// Each run once, the newest first. What is read one after another can hold a run
/// twice, before and after a change.
fn newest_copies<'a>(runs: impl Iterator<Item = &'a RawRun>) -> Vec<&'a RawRun> {
    let mut newest: BTreeMap<u64, &RawRun> = BTreeMap::new();
    for run in runs {
        let age = |run: &RawRun| (run.run_attempt, run.updated_at);
        let known = newest.entry(run.id).or_insert(run);
        // Of two that seem to be the same, the later one was read later.
        if age(run) >= age(known) {
            *known = run;
        }
    }
    newest.into_values().rev().collect()
}

#[cfg(test)]
pub(super) mod tests;
