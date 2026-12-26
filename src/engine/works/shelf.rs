//! All works as they are saved, for those who look at them.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::{Mutex as TurnMutex, OwnedMutexGuard, Semaphore, mpsc::UnboundedSender, watch};
use tokio_util::sync::CancellationToken;

use super::drive::Mail;
use super::outside::{Outside, Settings};
use crate::domain::work::{LoopRules, Phase, Work, WorkId, WorkPlace};
use crate::store::{LostWork, SavedWork};

/// So many works may look up at once what became of their steps after a start.
const LOOKS_AT_ONCE: usize = 2;

/// A work as others see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkState {
    /// As it was saved last.
    pub saved: SavedWork,
    /// Why it does nothing although it could, for the user.
    pub trouble: Option<String>,
    /// Whether a step runs or is being looked up. While it does, nobody else may
    /// use the folder.
    pub is_busy: bool,
}

struct Entry {
    state: WorkState,
    mail: UnboundedSender<Mail>,
}

#[derive(Default)]
struct Shelf {
    entries: Vec<Entry>,
    queue: Vec<WorkId>,
    /// The works that can't be read.
    lost: Vec<LostWork>,
}

/// What the works share.
pub(super) struct Hub {
    pub outside: Outside,
    pub looks: Semaphore,
    pub closing: CancellationToken,
    /// Its number says nothing but that something is new.
    pub changed: watch::Sender<u64>,
    settings: Mutex<Settings>,
    shelf: Mutex<Shelf>,
    /// Whoever loads or adds works or changes the queue has to be alone.
    pub entrance: TurnMutex<()>,
    /// Before that, nobody knows which works there are.
    pub is_loaded: AtomicBool,
    folders: Mutex<Vec<(Branch, Arc<TurnMutex<()>>)>>,
}

/// Each branch of a repo has one folder. GitHub doesn't tell repos apart by
/// large and small letters.
#[derive(Clone, PartialEq, Eq)]
struct Branch {
    repo: String,
    branch: String,
}

impl Branch {
    fn of(place: &WorkPlace) -> Self {
        Self {
            repo: place.repo.to_ascii_lowercase(),
            branch: place.branch.clone(),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing in here panics halfway through a change.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Hub {
    pub fn new(outside: Outside, settings: Settings) -> Self {
        Self {
            outside,
            looks: Semaphore::new(LOOKS_AT_ONCE),
            closing: CancellationToken::new(),
            changed: watch::Sender::new(0),
            settings: Mutex::new(settings),
            shelf: Mutex::default(),
            entrance: TurnMutex::default(),
            is_loaded: AtomicBool::new(false),
            folders: Mutex::default(),
        }
    }

    pub fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    pub fn set_settings(&self, settings: Settings) {
        *lock(&self.settings) = settings;
        self.has_changed();
    }

    pub fn rules_of(&self, repo: &str) -> LoopRules {
        lock(&self.settings).rules_of(repo)
    }

    fn has_changed(&self) {
        self.changed
            .send_modify(|number| *number = number.wrapping_add(1));
    }

    pub fn put(&self, saved: SavedWork, mail: UnboundedSender<Mail>) {
        let state = WorkState {
            // Its driver looks first what became of it.
            is_busy: saved.work.step.is_some(),
            saved,
            trouble: None,
        };
        lock(&self.shelf).entries.push(Entry { state, mail });
        self.has_changed();
    }

    /// Its driver ends too, as nobody can send it anything any more.
    pub fn remove(&self, id: WorkId) {
        let is_other = |entry: &Entry| entry.state.saved.work.id != id;
        lock(&self.shelf).entries.retain(is_other);
        self.has_changed();
    }

    pub fn states(&self) -> Vec<WorkState> {
        let shelf = lock(&self.shelf);
        shelf
            .entries
            .iter()
            .map(|entry| entry.state.clone())
            .collect()
    }

    /// The works that wait to begin, in the order in which they will. Those without
    /// a place come last.
    pub fn queue(&self) -> Vec<WorkId> {
        let shelf = lock(&self.shelf);
        let works = shelf.entries.iter().map(|entry| &entry.state.saved.work);
        let waiting = works.filter(|work| work.phase == Phase::Queued);
        let mut waiting: Vec<WorkId> = waiting.map(|work| work.id).collect();
        let place = |id: &WorkId| shelf.queue.iter().position(|other| other == id);
        waiting.sort_by_key(|id| place(id).unwrap_or(usize::MAX));
        waiting
    }

    /// The works that count for the number of agents and pull requests.
    pub fn works_in_use(&self) -> Vec<SavedWork> {
        let shelf = lock(&self.shelf);
        // After a mistake of ours nobody drives a work any more, and its agent has
        // ended. But colleagues still see its pull request.
        let is_in_use = |entry: &&Entry| {
            !entry.mail.is_closed() || entry.state.saved.work.phase == Phase::WithTeam
        };
        let entries = shelf.entries.iter().filter(is_in_use);
        entries.map(|entry| entry.state.saved.clone()).collect()
    }

    pub fn set_queue(&self, queue: Vec<WorkId>) {
        lock(&self.shelf).queue = queue;
        self.has_changed();
    }

    pub fn set_lost(&self, lost: Vec<LostWork>) {
        lock(&self.shelf).lost = lost;
    }

    /// The branch of a work that can't be read, if it has had this folder or this story.
    pub fn lost_branch(&self, place: &WorkPlace) -> Option<String> {
        let shelf = lock(&self.shelf);
        let mut lost = shelf.lost.iter();
        let lost = lost.find(|lost| {
            let is_same = lost.branch == place.branch || is_branch_of_same_story(lost, place);
            is_same && lost.repo.eq_ignore_ascii_case(&place.repo)
        });
        lost.map(|lost| lost.branch.clone())
    }

    pub fn mail_of(&self, id: WorkId) -> Option<UnboundedSender<Mail>> {
        let shelf = lock(&self.shelf);
        let mut entries = shelf.entries.iter();
        let entry = entries.find(|entry| entry.state.saved.work.id == id);
        entry.map(|entry| entry.mail.clone())
    }

    /// Changes the state of a work, and tells the others if it is another one now.
    fn change(&self, id: WorkId, change: impl FnOnce(&mut WorkState)) {
        let mut shelf = lock(&self.shelf);
        let mut entries = shelf.entries.iter_mut();
        let Some(entry) = entries.find(|entry| entry.state.saved.work.id == id) else {
            return;
        };
        let before = entry.state.clone();
        change(&mut entry.state);
        let is_new = entry.state != before;
        drop(shelf);
        if is_new {
            self.has_changed();
        }
    }

    /// Both at once, or somebody could take a folder for free in between.
    pub fn publish(&self, saved: &SavedWork, is_busy: bool) {
        self.change(saved.work.id, |state| {
            state.saved = saved.clone();
            state.is_busy = is_busy;
        });
    }

    pub fn set_trouble(&self, id: WorkId, trouble: Option<String>) {
        self.change(id, |state| state.trouble = trouble);
    }

    pub fn set_busy(&self, id: WorkId, is_busy: bool) {
        self.change(id, |state| state.is_busy = is_busy);
    }

    /// The other work that has this folder and isn't over yet.
    pub fn owner(&self, place: &WorkPlace) -> Option<WorkPlace> {
        let shelf = lock(&self.shelf);
        let works = shelf.entries.iter().map(|entry| &entry.state.saved.work);
        let places = works.filter(|work| !work.phase.is_over()).map(Work::place);
        let mut others = places.filter(|other| other.id != place.id);
        others.find(|other| Branch::of(other) == Branch::of(place))
    }

    /// Waits until nothing else happens in the folder. It is free again when this
    /// is dropped.
    pub async fn folder(&self, place: &WorkPlace) -> OwnedMutexGuard<()> {
        let branch = Branch::of(place);
        let turn = {
            let mut folders = lock(&self.folders);
            let known = folders.iter().find(|(known, _)| *known == branch);
            let known = known.map(|(_, turn)| turn.clone());
            known.unwrap_or_else(|| {
                let turn = Arc::<TurnMutex<()>>::default();
                folders.push((branch, turn.clone()));
                turn
            })
        };
        turn.lock_owned().await
    }
}

/// Whether it had this story, and the setting for branches is still the same up to the key.
/// What comes after the key can be the title, which only a repo that isn't public has there.
fn is_branch_of_same_story(lost: &LostWork, place: &WorkPlace) -> bool {
    let key = place.story.0.to_ascii_lowercase();
    let start = |branch: &str| {
        let branch = branch.to_ascii_lowercase();
        branch.split_once(&key).map(|(start, _)| start.to_string())
    };
    let starts = start(&lost.branch).zip(start(&place.branch));
    lost.story == place.story && starts.is_some_and(|(one, other)| one == other)
}
