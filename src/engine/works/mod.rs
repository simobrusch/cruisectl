//! Drives the works of the automatic loop, each by itself.
//!
//! What to do is decided in [`crate::domain::work`]. Here a work is loaded, saved
//! and moved on, and its orders are carried out. A step begins only after the work
//! says so on disk. If anything ends in between, the next start looks what became
//! of it before it does anything again.

mod book;
mod build;
mod carry_out;
mod commit;
mod deeds;
mod drive;
mod entries;
mod findings;
mod look_up;
mod old;
mod outside;
mod page;
mod plan;
mod review;
mod shelf;
mod test_run;
#[cfg(test)]
pub(super) mod tests;
mod wake;
mod words;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use jiff::Timestamp;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinSet;
use uuid::Uuid;

pub use self::book::StoreBook;
use self::drive::{Driver, MISTAKE, Mail, NOTHING_CHANGED, Said, trouble};
use self::findings::{Findings, decision_note};
pub use self::outside::{
    Assignment, Book, Changed, Clock, Cut, Failure, Folders, Guide, Newest, Outside, Page, Reading,
    RealClock, Reviewer, Script, Settings, Start, TestRun, Tested,
};
use self::shelf::Hub;
pub use self::shelf::WorkState;
pub use self::words::{Means, Sources, Words};
use crate::clean::clean;
use crate::domain::review::Decision;
use crate::domain::work::{Event, Hold, LeftOver, Open, WeakId, Wish, Work, WorkId};
use crate::domain::{JiraAccount, StoryKey};
use crate::store::{Beside, Loaded, NoteKind, SavedWork, StoreError};

const LOADING: &str = "cruisectl is still loading. Try again in a moment.";
const GONE: &str = "This work isn't there any more.";
const ENDING: &str = "cruisectl is ending, so nothing was changed. Try again after the next start.";
const NOT_OVER: &str = "This work isn't over. Drop it first.";
/// For an answer to what the user saw, if it is something else by now.
pub const MOVED_ON: &str =
    "This work has moved on since you looked, so nothing was changed. Look at it again.";
const STILL_ENDS: &str =
    "Its last step is still ending, so nothing was changed. Try again in a moment.";
/// Once a work is over, only a start of the engine looks for the end of its step.
const NO_END: &str = "Nobody can tell whether its last step has ended, so nothing was changed. The \
    next start of the engine looks again: close cruisectl, run cruisectl stop, and open it.";
const HAS_BEGUN: &str =
    "This work doesn't wait to begin any more, so it has no place in the queue.";
const NO_REASON: &str = "Write why this is fine. Nothing was changed.";
const NO_QUEUE: &str = "Could not read in which order new works begin, so the oldest comes first. \
     Move them if you want another order.";

/// A story that the user hands over.
#[derive(Clone, Debug)]
pub struct NewWork {
    pub story: StoryKey,
    pub repo: String,
    pub branch: String,
    pub beside: Beside,
}

/// All works of a profile. They stop at once when this is dropped, as if the
/// engine had been killed.
pub struct Works {
    hub: Arc<Hub>,
    tasks: Mutex<JoinSet<()>>,
}

impl Works {
    pub fn new(outside: Outside, settings: Settings) -> Self {
        Self {
            hub: Arc::new(Hub::new(outside, settings)),
            tasks: Mutex::default(),
        }
    }

    /// Loads all works and lets them go on. Call it once, when surely no other
    /// engine of this profile runs. Returns what couldn't be read, for the user.
    pub async fn start(&self) -> Result<Vec<String>, StoreError> {
        let _alone = self.hub.entrance.lock().await;
        if self.hub.closing.is_cancelled() {
            return Ok(Vec::new());
        }
        let book = &self.hub.outside.book;
        let works = book.works().await?;
        let lost = book.lost().await?;
        let queue = book.queue().await.unwrap_or_else(|_| Loaded {
            items: Vec::new(),
            problems: vec![NO_QUEUE.into()],
        });
        if self.hub.closing.is_cancelled() {
            return Ok(Vec::new());
        }
        self.hub.set_queue(queue.items);
        self.hub.set_lost(lost);
        for saved in works.items {
            self.drive(saved, Driver::after_restart);
        }
        self.spawn(wake::wake(self.hub.clone()));
        self.spawn(old::forget_old(self.hub.clone()));
        self.hub.is_loaded.store(true, Ordering::Release);
        Ok([works.problems, queue.problems].concat())
    }

    fn drive(&self, saved: SavedWork, begin: impl FnOnce(Driver) -> Driver) {
        let (sender, mail) = mpsc::unbounded_channel();
        self.hub.put(saved.clone(), sender);
        let driver = Driver::new(self.hub.clone(), saved, mail);
        self.spawn(begin(driver).drive());
    }

    fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        tasks.spawn(task);
    }

    /// Before that, nobody knows which works there are.
    pub fn is_loaded(&self) -> bool {
        self.hub.is_loaded.load(Ordering::Acquire)
    }

    fn check_loaded(&self) -> Result<(), String> {
        self.is_loaded().then_some(()).ok_or_else(|| LOADING.into())
    }

    /// Puts a story at the end of the queue. An error is for the user.
    pub async fn add(&self, new: NewWork) -> Result<WorkId, String> {
        let _alone = self.hub.entrance.lock().await;
        self.check_loaded()?;
        if self.hub.closing.is_cancelled() {
            return Err(ENDING.into());
        }
        let id = WorkId(Uuid::new_v4());
        let now = self.hub.outside.clock.now();
        let work = Work::new(id, new.story, new.repo, new.branch, now);
        if let Some(owner) = self.hub.owner(&work.place()) {
            return Err(format!(
                "{} already works on the branch {}. Finish or drop that first.",
                owner.story.0, owner.branch
            ));
        }
        if self.hub.is_lost(&work.place()) {
            return Err(format!(
                "An earlier work on the branch {} of {} can't be read, so nobody knows how far \
                 it came. Look at that branch. If you want to begin anew, set another \"branch\" \
                 for this repo in your settings.",
                clean(&work.branch),
                clean(&work.repo)
            ));
        }
        if self.has(&work.story, new.beside.account.as_ref()) {
            let story = work.story;
            return Err(format!(
                "{story} is with an agent already. Finish or drop that first."
            ));
        }
        let saved = SavedWork {
            work,
            beside: new.beside,
        };
        let page = Page {
            saved: saved.clone(),
            lines: Vec::new(),
            notes: Vec::new(),
        };
        let book = &self.hub.outside.book;
        book.save(page).await.map_err(|error| trouble(&error))?;
        self.drive(saved, |driver| driver);
        if self.save_queue(self.hub.queue()).await.is_err() {
            // Without a place in it, the work comes last, which is right too.
            tracing::warn!("the queue of the works could not be saved");
        }
        Ok(id)
    }

    /// Whether another work has this story and isn't over. Its branch can have another
    /// name.
    fn has(&self, story: &StoryKey, account: Option<&JiraAccount>) -> bool {
        let is_same = |saved: &SavedWork| {
            let is_same_site = match (&saved.beside.account, account) {
                (Some(its), Some(new)) => its.has_same_site(new),
                (its, new) => its.is_none() && new.is_none(),
            };
            is_same_site && saved.work.story == *story && !saved.work.phase.is_over()
        };
        self.states().iter().any(|state| is_same(&state.saved))
    }

    /// Moves a work that hasn't begun to this place among those that wait. An error
    /// is for the user.
    pub async fn move_to(&self, id: WorkId, place: usize) -> Result<(), String> {
        let _alone = self.hub.entrance.lock().await;
        self.check_loaded()?;
        if self.hub.mail_of(id).is_none() {
            return Err(GONE.into());
        }
        let mut queue = self.hub.queue();
        let Some(old) = queue.iter().position(|other| *other == id) else {
            return Err(HAS_BEGUN.into());
        };
        queue.remove(old);
        queue.insert(place.min(queue.len()), id);
        self.save_queue(queue).await
    }

    async fn save_queue(&self, queue: Vec<WorkId>) -> Result<(), String> {
        let saved = self.hub.outside.book.save_queue(queue.clone()).await;
        saved.map_err(|error| trouble(&error))?;
        self.hub.set_queue(queue);
        Ok(())
    }

    /// Tells a work what the user wants. It counts once this returns without an
    /// error, which is for the user.
    pub async fn wish(&self, id: WorkId, wish: Wish) -> Result<(), String> {
        self.send(id, wish, Said::Nothing).await
    }

    /// Lets these weakened checks pass. The reason is saved with them, and others read it
    /// in the pull request.
    pub async fn accept(
        &self,
        id: WorkId,
        checks: Vec<WeakId>,
        reason: &str,
    ) -> Result<(), String> {
        if clean(reason).trim().is_empty() {
            return Err(NO_REASON.into());
        }
        let said = Said::Reason(reason.to_string());
        self.send(id, Wish::Accept(checks), said).await
    }

    /// Has a finding fixed that the agent has rejected or was never asked to fix, or leaves
    /// it for a reason. That counts more than what any agent says about it.
    pub async fn decide(&self, id: WorkId, point: Open, decision: Decision) -> Result<(), String> {
        self.check_loaded()?;
        let states = self.states();
        let state = states.iter().find(|state| state.saved.work.id == id);
        let work = &state.ok_or(GONE)?.saved.work;
        if work.phase.is_over() {
            return Err(NOTHING_CHANGED.into());
        }
        let notes = self.hub.outside.book.notes(NoteKind::Finding, id).await;
        let notes = notes.map_err(|error| trouble(&error))?;
        let finding = Findings::of(&notes, work).decided(work, &point, &decision)?;
        let is_wanted = decision == Decision::Wants;
        let note = decision_note(&finding, &decision);
        let wish = Wish::Decide { point, is_wanted };
        self.send(id, wish, Said::Decision(note)).await
    }

    /// Gives a work back that the user had taken over, with the files that are in its
    /// folder now.
    pub async fn hand_back(&self, id: WorkId) -> Result<(), String> {
        self.check_loaded()?;
        let states = self.states();
        let state = states.iter().find(|state| state.saved.work.id == id);
        let work = &state.ok_or(GONE)?.saved.work;
        if work.hold != Some(Hold::TakenOver) {
            return Err(NOTHING_CHANGED.into());
        }
        let place = work.place();
        // The step that the user has cut short can still be at its end.
        let _folder = self.hub.folder(&place).await;
        let tree = self.hub.outside.folders.tree(&place).await;
        let tree = tree.map_err(|failure| {
            let why = clean(&failure.why);
            format!("Could not look at the work folder: {why}. Nothing was changed.")
        })?;
        self.wish(id, Wish::HandBack(tree)).await
    }

    /// Takes a work that is over off the lists, if the user saw all that it leaves behind:
    /// it still is as it was at `seen`, with this `left`. Its steps stay in the database. It
    /// touches no folder, no branch and no pull request.
    pub async fn forget(
        &self,
        id: WorkId,
        seen: Timestamp,
        left: Option<&LeftOver>,
    ) -> Result<(), String> {
        // Whoever closes the works waits until this is done.
        let _alone = self.hub.entrance.lock().await;
        self.check_loaded()?;
        if self.hub.closing.is_cancelled() {
            return Err(ENDING.into());
        }
        let mut states = self.states().into_iter();
        let state = states.find(|state| state.saved.work.id == id);
        let state = state.ok_or(GONE)?;
        let work = &state.saved.work;
        if !work.phase.is_over() {
            return Err(NOT_OVER.into());
        }
        // Without the work, nobody would know of the program in its folder.
        if state.is_busy {
            return Err(STILL_ENDS.into());
        }
        if work.step.is_some() {
            return Err(NO_END.into());
        }
        // The last step can end long after the work, which changes only what is left.
        if work.since != seen || work.left_over().as_ref() != left {
            return Err(MOVED_ON.into());
        }
        let book = &self.hub.outside.book;
        book.forget(id).await.map_err(|error| trouble(&error))?;
        self.hub.remove(id);
        Ok(())
    }

    async fn send(&self, id: WorkId, wish: Wish, said: Said) -> Result<(), String> {
        self.check_loaded()?;
        let mail = self.hub.mail_of(id).ok_or(GONE)?;
        let (sender, saved) = oneshot::channel();
        let event = Event::User(wish);
        let done = Some(sender);
        // It has no driver if the engine is about to end, or after a mistake.
        let unheard = || {
            let is_closing = self.hub.closing.is_cancelled();
            if is_closing { ENDING } else { MISTAKE }.to_string()
        };
        mail.send(Mail { event, done, said })
            .map_err(|_| unheard())?;
        saved.await.unwrap_or_else(|_| Err(unheard()))
    }

    pub fn states(&self) -> Vec<WorkState> {
        self.hub.states()
    }

    /// The order in which the works that wait begin.
    pub fn queue(&self) -> Vec<WorkId> {
        self.hub.queue()
    }

    /// Gives a sign whenever something about a work is new.
    pub fn changed(&self) -> watch::Receiver<u64> {
        self.hub.changed.subscribe()
    }

    pub fn set_settings(&self, settings: Settings) {
        if self.hub.settings() != settings {
            self.hub.set_settings(settings);
        }
    }

    /// Lets no step begin any more, stops those that run and waits until their
    /// ends are saved. The next start goes on with them.
    pub async fn close(&self) {
        self.hub.closing.cancel();
        // Whoever loads or adds a work has to be done with it, or its driver would be
        // missed here.
        let _alone = self.hub.entrance.lock().await;
        let mut tasks = {
            let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut *tasks)
        };
        while tasks.join_next().await.is_some() {}
    }
}
