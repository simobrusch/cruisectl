//! An item with everything that belongs to it.

use std::cmp::Reverse;

use super::checks::urgency;
use super::tab::Tab;
use crate::domain::{
    Check, CheckState, Gap, ItemRef, Person, Pr, PrId, Run, RunIndex, RunState, Session, Snapshot,
    Story, StoryKey, is_done, is_unstarted, newest, newest_sessions,
};

/// Why no check of a pull request is known.
pub enum NoChecks {
    /// Nobody has read the runs of its repo.
    Unread,
    /// GitHub says so.
    NoneRan,
    /// There may be some, but they are not among the newest runs of its repo.
    NoneFound,
}

pub struct Subject<'a> {
    pub snapshot: &'a Snapshot,
    pub story: Option<&'a Story>,
    /// Open ones first, then the newest.
    pub prs: Vec<&'a Pr>,
    /// Oldest first; the last one is the newest as the domain sees it.
    pub sessions: Vec<&'a Session>,
    /// Only if it has no pull request.
    pub run: Option<&'a Run>,
    pub run_index: RunIndex<'a>,
}

impl<'a> Subject<'a> {
    /// `None` if the snapshot does not have the item.
    pub fn find(item: &ItemRef, s: &'a Snapshot) -> Option<Self> {
        match item {
            ItemRef::Story(key) => {
                let story = story(s, key)?;
                let mut prs: Vec<&Pr> = s
                    .prs
                    .iter()
                    .filter(|pr| pr.story.as_ref() == Some(key))
                    .collect();
                prs.sort_by_key(|pr| (!pr.is_open(), Reverse(pr.updated)));
                Some(Self::new(s, Some(story), prs, Some(key)))
            }
            ItemRef::Pr(id) => {
                let pr = s.prs.iter().find(|pr| pr.id == *id)?;
                let key = pr.story.as_ref();
                let story = key.and_then(|key| story(s, key));
                Some(Self::new(s, story, vec![pr], key))
            }
            ItemRef::Run(id) => {
                let run = s.runs.iter().find(|run| run.id == *id)?;
                let subject = Self::new(s, None, Vec::new(), None);
                Some(Self {
                    run: Some(run),
                    ..subject
                })
            }
        }
    }

    fn new(
        snapshot: &'a Snapshot,
        story: Option<&'a Story>,
        prs: Vec<&'a Pr>,
        key: Option<&StoryKey>,
    ) -> Self {
        let sessions = snapshot.sessions.iter();
        let is_ours = |x: &&Session| Some(&x.story) == key && snapshot.is_of_site(x);
        let mut sessions: Vec<_> = sessions.filter(is_ours).collect();
        let newest = newest_sessions(snapshot).find(|x| Some(&x.story) == key);
        let newest = newest.map(|session| session.id);
        sessions.sort_by_key(|session| (Some(session.id) == newest, session.since));
        Self {
            snapshot,
            story,
            prs,
            sessions,
            run: None,
            run_index: RunIndex::new(snapshot),
        }
    }

    pub fn tabs(&self) -> Vec<Tab> {
        let exists = |tab: &Tab| match tab {
            Tab::Checks => true,
            Tab::Story => self.story.is_some(),
            Tab::Agent => self.story.is_some() || !self.sessions.is_empty(),
            Tab::Overview | Tab::Changes | Tab::Review => self.run.is_none(),
        };
        Tab::ALL.into_iter().filter(exists).collect()
    }

    /// The only session whose state counts.
    pub fn newest_session(&self) -> Option<&'a Session> {
        self.sessions.last().copied()
    }

    pub fn is_agent_working(&self) -> bool {
        self.newest_session()
            .is_some_and(|session| session.state.is_active())
    }

    pub fn is_me(&self, person: &Person) -> bool {
        self.snapshot.is_me(person)
    }

    /// Whether the story is in the last column of the board.
    pub fn is_done(&self) -> bool {
        self.story
            .is_some_and(|story| is_done(self.snapshot, story))
    }

    pub fn is_unstarted(&self) -> bool {
        let story = self.story;
        story.is_some_and(|story| is_unstarted(self.snapshot, story)) && self.prs.is_empty()
    }

    /// The runs of a pull request: those that count, and those that newer ones
    /// have replaced. The newest come first.
    pub fn runs_of(&self, pr: &Pr) -> (Vec<&'a Run>, Vec<&'a Run>) {
        let mut runs: Vec<&Run> = self.run_index.runs_of(pr).collect();
        runs.sort_by_key(|run| Reverse((run.at, run.id)));
        let is_replaced = |run: &&Run| self.run_index.is_superseded(run);
        let (replaced, current) = runs.into_iter().partition(is_replaced);
        (current, replaced)
    }

    /// Whether GitHub has told what runs there are for a pull request. Otherwise it
    /// may have some although we know none.
    pub fn knows_runs_of(&self, pr: &Pr) -> bool {
        let mut repos = self.snapshot.repos.iter();
        let repo = repos.find(|repo| repo.id == pr.id.repo);
        repo.is_some_and(|repo| repo.synced_at.is_some())
    }

    /// What to say if there is neither a run nor another check.
    pub fn no_checks(&self, pr: &Pr) -> NoChecks {
        if !self.knows_runs_of(pr) {
            NoChecks::Unread
        } else if pr.clean.gaps().contains(&Gap::NoCheckRan) {
            NoChecks::NoneRan
        } else {
            NoChecks::NoneFound
        }
    }

    /// The checks of a pull request that belong to none of its known runs, the most
    /// urgent first. Only the newest runs of a repo are read, and other services
    /// have none.
    pub fn other_checks(&self, pr: &Pr) -> Vec<(RunState, Check)> {
        let known: Vec<u64> = self.run_index.runs_of(pr).map(|run| run.id).collect();
        let is_known = |check: &Check| check.run.is_some_and(|run| known.contains(&run));
        let mut others = newest(pr.checks.clone());
        others.retain(|check| !is_known(check));
        let with_state = others
            .into_iter()
            .map(|check| (state_of(check.state), check));
        let mut others: Vec<_> = with_state.collect();
        others.sort_by_key(|(state, _)| urgency(*state));
        others
    }

    pub fn has_failed_run(&self, pr: &Pr) -> bool {
        let (current, _) = self.runs_of(pr);
        current.iter().any(|run| run.state.has_failed())
    }
}

/// The same state as that of a run, so that both look alike.
fn state_of(check: CheckState) -> RunState {
    match check {
        CheckState::Waiting => RunState::Queued,
        CheckState::Running => RunState::Running,
        CheckState::Passed => RunState::Passed,
        CheckState::Skipped => RunState::Skipped,
        CheckState::Neutral => RunState::Neutral,
        CheckState::Failed => RunState::Failed,
        CheckState::TimedOut => RunState::TimedOut,
        CheckState::Cancelled => RunState::Cancelled,
        CheckState::ActionRequired => RunState::ActionRequired,
        CheckState::StartupFailure => RunState::StartupFailure,
        CheckState::AwaitingApproval => RunState::WaitingForApproval,
        CheckState::Stale => RunState::Stale,
        CheckState::Other => RunState::Other,
    }
}

fn story<'a>(s: &'a Snapshot, key: &StoryKey) -> Option<&'a Story> {
    s.stories.iter().find(|story| story.key == *key)
}

/// The item whose view shows this one too: runs belong to a pull request, and
/// pull requests to a story.
pub fn home(item: &ItemRef, s: &Snapshot) -> ItemRef {
    let pr = match item {
        ItemRef::Story(_) => None,
        ItemRef::Pr(id) => Some(id.clone()),
        ItemRef::Run(id) => pr_of_run(*id, s),
    };
    let Some(id) = pr else {
        return item.clone();
    };
    let pr = s.prs.iter().find(|pr| pr.id == id);
    let key = pr.and_then(|pr| pr.story.as_ref());
    match key.filter(|key| story(s, key).is_some()) {
        Some(key) => ItemRef::Story(key.clone()),
        None => ItemRef::Pr(id),
    }
}

pub fn pr_of_run(id: u64, s: &Snapshot) -> Option<PrId> {
    let index = RunIndex::new(s);
    let owns = |pr: &&Pr| index.runs_of(pr).any(|run| run.id == id);
    s.prs.iter().find(owns).map(|pr| pr.id.clone())
}
