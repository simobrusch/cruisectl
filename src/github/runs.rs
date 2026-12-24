//! The pipeline runs of a repo, and the jobs of those that matter now.

mod memory;
mod raw;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use serde::de::DeserializeOwned;

use self::memory::Memory;
use self::raw::{RawJob, RawRun};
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
const JOBS_PER_PAGE: &str = "100";
/// A run with more jobs than this counts as one whose jobs nobody has read.
const MOST_JOBS: usize = 1000;
/// Each of them costs a request of its own.
const MOST_READ: usize = 10;
/// The answers are much shorter without them, and a run names pull requests of
/// other repos there as well.
const NO_PRS: (&str, &str) = ("exclude_pull_requests", "true");

type List = Arc<Found<Page<RawRun>>>;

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
    /// Whether it's time for the jobs of the other runs that aren't over.
    pub jobs: bool,
    /// Whether it's time to look for old runs that wait for approval.
    pub waiting: bool,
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

/// Reads runs with one login, and remembers whose jobs it has read.
#[derive(Debug, Default)]
pub struct Runs(Mutex<HashMap<String, Memory>>);

impl Runs {
    /// An error means that nothing is known about the runs of this repo.
    pub async fn read(&self, on: &Reader, round: &RunRound<'_>) -> Result<ReadRuns, Failed> {
        let mut asking = Asking::new(on, round)?;
        let newest = asking.list(&[NO_PRS, ("per_page", NEWEST)]).await?;
        let is_cut = matches!(*newest, Found::Part(..));
        let mut lists = vec![newest];
        // A list that isn't cut has them all.
        if is_cut && round.waiting {
            let query = [NO_PRS, ("per_page", WAITING), ("status", "waiting")];
            let waiting = asking.list(&query).await;
            lists.extend(asking.or_trouble(waiting));
        }
        let is_listed = |id: u64| lists.iter().any(|list| items(list).any(|run| run.id == id));
        let mut named = round.named.clone();
        named.retain(|id| !is_listed(*id));
        let (alone, gone) = asking.named(&named).await;

        let raw = lists.iter().flat_map(|list| items(list));
        let raw = newest_copies(raw.chain(alone.iter().map(|run| value(run))));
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
            memory.note_workflows(raw.iter().copied());
            let run = |raw: &&RawRun| raw.to_run(round.repo, memory.workflow(raw));
            let runs: Vec<Run> = raw.iter().map(run).collect();
            let due = memory.due(&runs, round);
            (runs, due)
        })
    }

    async fn read_jobs(&self, asking: &mut Asking<'_>, run: &mut Run) {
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
        self.get(&[], query).await
    }

    /// Reads these runs one by one, and says which of them GitHub doesn't have.
    async fn named(&mut self, ids: &[u64]) -> (Vec<Arc<Found<RawRun>>>, Vec<RunId>) {
        let (mut runs, mut gone) = (Vec::new(), Vec::new());
        for id in ids {
            if self.is_over() {
                break;
            }
            match self.get(&[&id.to_string()], &[NO_PRS]).await {
                // The repo is there, because its list was read.
                Err(Failed::NotFound) => gone.push(RunId {
                    repo: self.round.repo.into(),
                    id: *id,
                }),
                run => runs.extend(self.or_trouble(run)),
            }
        }
        (runs, gone)
    }

    async fn jobs(&self, run: &Run) -> Result<Jobs, Failed> {
        let id = run.id.to_string();
        let query = [("filter", "latest"), ("per_page", JOBS_PER_PAGE)];
        let first: Arc<Found<Page<RawJob>>> = self.get(&[&id, "jobs"], &query).await?;
        let with_steps = self.round.on_screen == Some(run.id);
        if let Found::Whole(Page(jobs)) = &*first {
            return Ok(jobs_of(run, jobs, with_steps));
        }
        let parts = self.parts(&[&id, "jobs"]);
        let all = self.on.pages::<RawJob>(&parts, &query, MOST_JOBS).await?;
        Ok(match all {
            Found::Whole(jobs) => jobs_of(run, &jobs, with_steps),
            Found::Part(..) => Jobs::TooMany,
        })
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
        [&["repos", self.owner, self.name, "actions", "runs"], below].concat()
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

fn jobs_of(run: &Run, jobs: &[RawJob], with_steps: bool) -> Jobs {
    // Jobs that were not started again can still have the number of the attempt before.
    let newest = jobs.iter().filter_map(|job| job.run_attempt).max();
    if newest.is_some_and(|attempt| attempt != run.attempt) {
        return Jobs::OfOtherAttempt;
    }
    Jobs::All(jobs.iter().map(|job| job.to_job(with_steps)).collect())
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
mod tests;
