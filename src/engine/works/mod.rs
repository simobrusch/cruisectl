//! Drives the works of the automatic loop, each by itself.
//!
//! What to do is decided in [`crate::domain::work`]. Here a work is loaded, saved
//! and moved on, and its orders are carried out. A step begins only after the work
//! says so on disk. If anything ends in between, the next start looks what became
//! of it before it does anything again.

mod book;
mod carry_out;
mod deeds;
mod drive;
mod entries;
mod look_up;
mod outside;
mod shelf;
#[cfg(test)]
mod tests;
mod wake;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinSet;
use uuid::Uuid;

pub use self::book::StoreBook;
use self::drive::{Driver, MISTAKE, Mail, trouble};
pub use self::outside::{
    Book, Clock, Cut, Failure, Folders, Newest, Outside, Page, Reading, RealClock, Script,
    Settings, Start,
};
use self::shelf::Hub;
pub use self::shelf::WorkState;
use crate::domain::StoryKey;
use crate::domain::work::{Event, Wish, Work, WorkId};
use crate::store::{Beside, Loaded, SavedWork, StoreError};

const LOADING: &str = "cruisectl is still loading. Try again in a moment.";
const GONE: &str = "This work isn't there any more.";
const ENDING: &str = "cruisectl is ending, so nothing was changed. Try again after the next start.";
const HAS_BEGUN: &str =
    "This work doesn't wait to begin any more, so it has no place in the queue.";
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
        let book = &self.hub.outside.book;
        let works = book.works().await?;
        let queue = book.queue().await.unwrap_or_else(|_| Loaded {
            items: Vec::new(),
            problems: vec![NO_QUEUE.into()],
        });
        self.hub.set_queue(queue.items);
        for saved in works.items {
            self.drive(saved, Driver::after_restart);
        }
        self.spawn(wake::wake(self.hub.clone()));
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

    fn check_loaded(&self) -> Result<(), String> {
        let is_loaded = self.hub.is_loaded.load(Ordering::Acquire);
        is_loaded.then_some(()).ok_or_else(|| LOADING.into())
    }

    /// Puts a story at the end of the queue. An error is for the user.
    pub async fn add(&self, new: NewWork) -> Result<WorkId, String> {
        let _alone = self.hub.entrance.lock().await;
        self.check_loaded()?;
        let id = WorkId(Uuid::new_v4());
        let now = self.hub.outside.clock.now();
        let work = Work::new(id, new.story, new.repo, new.branch, now);
        if let Some(owner) = self.hub.owner(&work.place()) {
            return Err(format!(
                "{} already works on the branch {}. Finish or drop that first.",
                owner.story.0, owner.branch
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
        mail.send(Mail { event, done }).map_err(|_| unheard())?;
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
        self.hub.set_settings(settings);
    }

    /// Lets no step begin any more, stops those that run and waits until their
    /// ends are saved. The next start goes on with them.
    pub async fn close(&self) {
        self.hub.closing.cancel();
        let mut tasks = {
            let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut *tasks)
        };
        while tasks.join_next().await.is_some() {}
    }
}
