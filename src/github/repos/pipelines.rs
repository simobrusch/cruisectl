//! When the pipeline runs of each repo are read, and what one round makes of them.

use std::collections::HashMap;
use std::time::Duration;

use tokio::time::Instant;

use super::{ROUND, Round};
use crate::domain::ItemRef;
use crate::github::budget::{Api, Pace};
use crate::github::error::Failed;
use crate::github::runs::{JobsDue, ReadRuns, RunRound, RunsDue};
use crate::ports::{GitHubAsk, GitHubItem, GitHubPart};

/// Between two looks at the newest runs of a repo.
const PAUSE: Duration = Duration::from_secs(60);
/// The same while somebody looks at runs.
const PAUSE_ON_SCREEN: Duration = Duration::from_secs(20);
/// The jobs of runs that go on. That of a run on the screen are read every time.
const JOBS: Duration = Duration::from_secs(60);
/// Old runs that wait for approval.
const WAITING: Duration = Duration::from_secs(2 * 60);
/// The list of workflows, which seldom changes.
const WORKFLOWS: Duration = Duration::from_secs(10 * 60);
/// So long after its start, a round reads no more runs. The engine gives up a round
/// after 5 minutes, and with it the pull requests that were already read.
const LAST: Duration = Duration::from_secs(4 * 60);
const NEARLY_USED_UP: &str = "Most of what GitHub allows per hour is used up. \
    The pipeline runs are read again later.";

/// The last look at the runs of a repo, by the start of each of its parts.
#[derive(Clone, Debug, Default)]
pub(super) struct Turn {
    list: Option<Instant>,
    jobs: Option<Instant>,
    waiting: Option<Instant>,
    workflows: Option<Instant>,
    /// Whether the engine has got an answer, so that the next one can leave out what
    /// is still the same.
    is_known: bool,
    /// It stays until the next look, since the engine forgets it every time.
    problem: Option<Problem>,
}

#[derive(Clone, Debug)]
struct Problem {
    why: String,
    /// Whether the newest runs were read all the same.
    is_partial: bool,
}

/// By the ID of the repo.
pub(super) type Turns = HashMap<String, Turn>;

/// How long the pauses are, or `None` if only what the user wants is read.
#[derive(Clone, Copy)]
struct Pauses(Option<u32>);

impl Pauses {
    fn new(pace: Pace) -> Self {
        Self(match pace {
            Pace::Normal => Some(1),
            Pace::Slow => Some(2),
            Pace::OnlyUser => None,
        })
    }

    fn is_over(self, since: Option<Instant>, pause: Duration) -> bool {
        let Some(times) = self.0 else { return false };
        since.is_none_or(|since| since.elapsed() >= pause * times)
    }
}

impl Turn {
    fn due(&self, pauses: Pauses) -> RunsDue {
        let jobs = match pauses {
            Pauses(None) => JobsDue::Ends,
            _ if pauses.is_over(self.jobs, JOBS) => JobsDue::All,
            Pauses(Some(_)) => JobsDue::Reruns,
        };
        RunsDue {
            jobs,
            waiting: pauses.is_over(self.waiting, WAITING),
            workflows: pauses.is_over(self.workflows, WORKFLOWS),
        }
    }

    /// After a look at this time that was to read what was due.
    fn after(self, at: Instant, due: RunsDue, read: &Result<ReadRuns, Failed>) -> Self {
        let problem = match read {
            Ok(read) => read.trouble.as_ref(),
            Err(error) => Some(error),
        };
        let problem = problem.map(|why| Problem {
            why: why.to_string(),
            is_partial: read.is_ok(),
        });
        let looked = Self {
            list: Some(at),
            problem,
            ..self
        };
        if read.is_err() {
            return looked;
        }
        let time = |is_due: bool, old| if is_due { Some(at) } else { old };
        Self {
            jobs: time(due.jobs == JobsDue::All, looked.jobs),
            waiting: time(due.waiting, looked.waiting),
            workflows: time(due.workflows, looked.workflows),
            is_known: true,
            ..looked
        }
    }
}

impl Round<'_> {
    /// Reads the runs of all repos whose turn it is. Those that the engine asks for by
    /// name are always read, and their repo with them.
    pub(super) async fn read_runs(
        &mut self,
        ask: &GitHubAsk,
        turns: &mut Turns,
        started: Instant,
    ) -> Result<(), Failed> {
        let on_screen = match &ask.on_screen {
            Some(ItemRef::Run(id)) => Some(*id),
            _ => None,
        };
        let named = |repo: &str| -> Vec<u64> {
            let runs = ask.runs.iter().filter(|run| run.repo == repo);
            runs.map(|run| run.id).collect()
        };
        let pace = self.on.pace(Api::Rest);
        let pauses = Pauses::new(pace);
        let pause = if on_screen.is_some() {
            PAUSE_ON_SCREEN
        } else {
            PAUSE
        };
        let list = |repo: &str| turns.get(repo).and_then(|turn| turn.list);
        let watched = &self.watched.repos;
        let mut due: Vec<_> = watched
            .iter()
            .map(|repo| (repo, named(repo)))
            .filter(|(repo, named)| !named.is_empty() || pauses.is_over(list(repo), pause))
            .collect();
        let is_shown = |named: &[u64]| on_screen.is_some_and(|id| named.contains(&id));
        due.sort_by_key(|(repo, named)| (!is_shown(named), list(repo)));

        // The pull requests may have used up their time already, so this has its own.
        let begun = Instant::now();
        let last = started + LAST;
        let on = self.on.until(last);
        for (repo, named) in due {
            let at = Instant::now();
            // What nobody asked for isn't unreadable, so it stays due.
            if begun.elapsed() >= ROUND || at >= last {
                break;
            }
            let turn = turns.get(repo).cloned().unwrap_or_default();
            let due = turn.due(pauses);
            let round = RunRound {
                repo,
                named,
                on_screen,
                due,
                whole: !turn.is_known,
            };
            let read = self.lists.runs.read(&on, &round).await;
            let trouble = match &read {
                Ok(read) => read.trouble.clone(),
                Err(error) => Some(error.clone()),
            };
            if let Some(error @ (Failed::Login(_) | Failed::Offline)) = trouble {
                return Err(error);
            }
            let is_closed = matches!(trouble, Some(Failed::Limit { .. } | Failed::NotSent(_)));
            turns.insert(repo.clone(), turn.after(at, due, &read));
            if let Ok(read) = read {
                self.take_runs(repo, read);
            }
            // The others would fail in the same way.
            if is_closed {
                break;
            }
        }
        if pace == Pace::OnlyUser {
            self.problems.push(NEARLY_USED_UP.into());
        }
        Ok(())
    }

    fn take_runs(&mut self, repo: &str, read: ReadRuns) {
        self.runs.extend(read.runs);
        if read.is_cut {
            self.cut.push(GitHubPart::Runs(repo.into()));
        }
        let gone = read.gone.into_iter().map(GitHubItem::Run);
        self.gone.extend(gone);
        self.read_runs_of.insert(repo.into());
    }

    /// What went wrong at the last look at each repo.
    pub(super) fn tell_problems_of_runs(&mut self, turns: &Turns) {
        for repo in &self.watched.repos {
            let problem = turns.get(repo).and_then(|turn| turn.problem.as_ref());
            let Some(Problem { why, is_partial }) = problem else {
                continue;
            };
            // Mostly about the repo itself, and then its pull requests have told it.
            if !is_partial && self.problems.contains(&format!("{repo}: {why}")) {
                continue;
            }
            let what = if *is_partial {
                "Some of the pipeline runs"
            } else {
                "The pipeline runs"
            };
            let text = format!("{repo}: {what} couldn't be read. {why}");
            self.problems.push(text);
        }
    }
}
