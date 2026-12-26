//! An item with everything that belongs to it.

use std::cmp::Reverse;

use super::tab::Tab;
use crate::domain::work::{WorkId, WorkView};
use crate::domain::{
    Gap, ItemRef, Person, Pr, PrId, Run, RunIndex, Session, Snapshot, Story, StoryKey, is_done,
    is_unstarted, newest_sessions,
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
    /// What agents do with it by themselves. Those that need the user come first, then the
    /// others that aren't over.
    pub works: Vec<&'a WorkView>,
    /// Only if it has no pull request.
    pub run: Option<&'a Run>,
    pub run_index: RunIndex<'a>,
}

impl<'a> Subject<'a> {
    /// `None` if the snapshot does not have the item.
    pub fn find(item: &ItemRef, s: &'a Snapshot) -> Option<Self> {
        match item {
            ItemRef::Story(key) => {
                let story = story_in(s, key)?;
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
                let story = key.and_then(|key| story_in(s, key));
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
            ItemRef::Work(id) => {
                let work = s.works.iter().flatten().find(|work| work.id == *id)?;
                let subject = Self::new(s, None, Vec::new(), None);
                Some(Self {
                    works: vec![work],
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
        let is_about = |work: &&WorkView| {
            let is_its = Some(&work.story) == key && snapshot.is_same_site(work.account.as_ref());
            is_its || prs.iter().any(|pr| Some(&pr.id) == work.pr.as_ref())
        };
        let works = snapshot.works.iter().flatten();
        let mut works: Vec<_> = works.filter(is_about).collect();
        works.sort_by_key(|work| {
            let is_over = work.phase.is_over();
            (is_over, !work.needs_user(), Reverse(work.since))
        });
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
            works,
            run: None,
            run_index: RunIndex::new(snapshot),
        }
    }

    pub fn tabs(&self) -> Vec<Tab> {
        let exists = |tab: &Tab| match tab {
            Tab::Agent => {
                self.story.is_some() || !self.sessions.is_empty() || !self.works.is_empty()
            }
            _ if self.is_only_work() => false,
            Tab::Checks => true,
            Tab::Story => self.story.is_some(),
            Tab::Overview | Tab::Changes | Tab::Review => self.run.is_none(),
        };
        Tab::ALL.into_iter().filter(exists).collect()
    }

    /// Whether neither the story nor the pull request of a work is here.
    fn is_only_work(&self) -> bool {
        self.story.is_none() && self.prs.is_empty() && self.run.is_none()
    }

    /// Whether the engine has told what agents do by themselves. A demo has nothing of that.
    pub fn knows_works(&self) -> bool {
        self.snapshot.works.is_some() || self.snapshot.demo
    }

    /// The only session whose state counts.
    pub fn newest_session(&self) -> Option<&'a Session> {
        self.sessions.last().copied()
    }

    pub fn is_agent_working(&self) -> bool {
        let session = self.newest_session();
        session.is_some_and(|session| session.state.is_active())
            || self.works.iter().any(|work| work.is_under_way())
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
        let (mut current, mut replaced) = self.run_index.sorted_runs_of(pr);
        for runs in [&mut current, &mut replaced] {
            runs.sort_by_key(|run| Reverse((run.at, run.id)));
        }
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
}

fn story_in<'a>(s: &'a Snapshot, key: &StoryKey) -> Option<&'a Story> {
    s.stories.iter().find(|story| story.key == *key)
}

/// The item whose view shows this one too: runs belong to a pull request, and
/// pull requests to a story.
pub fn home(item: &ItemRef, s: &Snapshot) -> ItemRef {
    let pr = match item {
        ItemRef::Work(id) => return home_of_work(*id, s),
        ItemRef::Story(_) => None,
        ItemRef::Pr(id) => Some(id.clone()),
        ItemRef::Run(id) => pr_of_run(*id, s),
    };
    let Some(id) = pr else {
        return item.clone();
    };
    let pr = s.prs.iter().find(|pr| pr.id == id);
    let key = pr.and_then(|pr| pr.story.as_ref());
    match key.filter(|key| story_in(s, key).is_some()) {
        Some(key) => ItemRef::Story(key.clone()),
        None => ItemRef::Pr(id),
    }
}

/// Its story, or else its pull request. If neither is here, it's the work.
fn home_of_work(id: WorkId, s: &Snapshot) -> ItemRef {
    let work = s.works.iter().flatten().find(|work| work.id == id);
    let story = work.filter(|work| s.is_same_site(work.account.as_ref()));
    let story = story.and_then(|work| story_in(s, &work.story));
    if let Some(story) = story {
        return ItemRef::Story(story.key.clone());
    }
    let pr = work.and_then(|work| work.pr.as_ref());
    match pr.filter(|id| s.prs.iter().any(|pr| pr.id == **id)) {
        Some(pr) => home(&ItemRef::Pr(pr.clone()), s),
        None => ItemRef::Work(id),
    }
}

pub fn pr_of_run(id: u64, s: &Snapshot) -> Option<PrId> {
    let index = RunIndex::new(s);
    let owns = |pr: &&Pr| index.runs_of(pr).any(|run| run.id == id);
    s.prs.iter().find(owns).map(|pr| pr.id.clone())
}
