//! Saves works in the database, away from the thread of the engine.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use tokio::task::spawn_blocking;
use tokio::time::{Instant, sleep};

use super::entries::ACCEPTED;
use super::outside::{Book, Page};
use crate::domain::weakened::Agreed;
use crate::domain::work::{WeakId, WorkId};
use crate::domain::{ReadyBy, ReadyRecord, StoryKey};
use crate::store::{
    Loaded, LostWork, Note, NoteKind, SavedReady, SavedWork, StepLine, Store, StoreError,
};

/// How long to try while another program has locked the database.
const LOCKED_LIMIT: Duration = Duration::from_secs(5);
const PAUSE: Duration = Duration::from_millis(100);

/// The store of a profile, which others may use as well.
#[derive(Clone)]
pub struct StoreBook {
    store: Arc<Mutex<Store>>,
    /// Hears of each saved answer whether a story is ready.
    hears: Option<Hears>,
}

type Hears = Arc<dyn Fn(SavedReady) + Send + Sync>;

impl StoreBook {
    pub fn new(store: Arc<Mutex<Store>>) -> Self {
        Self { store, hears: None }
    }

    #[must_use]
    pub fn telling(self, hears: impl Fn(SavedReady) + Send + Sync + 'static) -> Self {
        Self {
            hears: Some(Arc::new(hears)),
            ..self
        }
    }

    /// What is known about a story of this site.
    pub async fn ready_of(
        &self,
        site: &str,
        story: &StoryKey,
    ) -> Result<Option<ReadyRecord>, StoreError> {
        self.ready(site.into(), story.clone()).await
    }

    /// Saves this answer unless what is saved by now counts more, and returns the one that
    /// counts. `before` is what was known when somebody began to look.
    pub async fn keep_ready(
        &self,
        found: SavedReady,
        before: Option<ReadyRecord>,
    ) -> Result<ReadyRecord, StoreError> {
        let (told, counts) = self
            .call(move |store| {
                let kept = store.ready_record(&found.site, &found.story)?;
                let is_newer =
                    |kept: &ReadyRecord| kept.is_newer_than(&found.record, before.as_ref());
                // The user speaks about the story as it is right now.
                let is_mine = found.record.by == ReadyBy::Me;
                if !is_mine && kept.as_ref().is_some_and(is_newer) {
                    return Ok((None, found.record.clone()));
                }
                let print = &found.record.story;
                let record = found.record.clone().or_kept(kept, print);
                let record = record.unwrap_or_else(|| found.record.clone());
                let saved = SavedReady {
                    record: record.clone(),
                    ..found.clone()
                };
                store.save_ready(&saved)?;
                Ok((Some(saved), record))
            })
            .await?;
        if let Some((hears, told)) = self.hears.as_ref().zip(told) {
            hears(told);
        }
        Ok(counts)
    }

    /// The same answer with another time, unless there is a newer answer by now.
    pub async fn renew_ready(&self, old: SavedReady, new: SavedReady) -> Result<(), StoreError> {
        self.call(move |store| {
            let saved = store.ready_record(&old.site, &old.story)?;
            if saved.is_some_and(|saved| saved == old.record) {
                store.save_ready(&new)?;
            }
            Ok(())
        })
        .await
    }

    async fn call<T: Send + 'static>(
        &self,
        call: impl Fn(&mut Store) -> Result<T, StoreError> + Send + Sync + 'static,
    ) -> Result<T, StoreError> {
        let began = Instant::now();
        let call = Arc::new(call);
        loop {
            let (store, once) = (self.store.clone(), call.clone());
            let result = spawn_blocking(move || {
                // A panic leaves the database as it was before or after a write.
                once(&mut store.lock().unwrap_or_else(PoisonError::into_inner))
            });
            match result.await.unwrap_or(Err(StoreError::Interrupted)) {
                Err(error) if error.is_locked() && began.elapsed() < LOCKED_LIMIT => {
                    sleep(PAUSE).await;
                }
                result => return result,
            }
        }
    }
}

#[async_trait]
impl Book for StoreBook {
    async fn works(&self) -> Result<Loaded<SavedWork>, StoreError> {
        self.call(|store| store.works()).await
    }

    async fn lost(&self) -> Result<Vec<LostWork>, StoreError> {
        self.call(|store| store.lost_works()).await
    }

    async fn queue(&self) -> Result<Loaded<WorkId>, StoreError> {
        self.call(|store| store.queue()).await
    }

    async fn steps(&self, work: WorkId) -> Result<Loaded<StepLine>, StoreError> {
        self.call(move |store| store.work_steps(work)).await
    }

    async fn notes(&self, kind: NoteKind, work: WorkId) -> Result<Loaded<Note>, StoreError> {
        self.call(move |store| store.notes(kind, work)).await
    }

    async fn accepted(&self, work: WorkId) -> Result<Vec<(WeakId, Agreed)>, StoreError> {
        let notes = self.notes(NoteKind::Accepted, work);
        // What can't be read is asked about once more.
        let notes = notes.await?.items.into_iter();
        let notes = notes.filter(|note| note.version == ACCEPTED);
        let agreed = notes.filter_map(|note| {
            let agreed = serde_json::from_value(note.json).ok()?;
            Some((WeakId(note.id), agreed))
        });
        Ok(agreed.collect())
    }

    async fn ready(
        &self,
        site: String,
        story: StoryKey,
    ) -> Result<Option<ReadyRecord>, StoreError> {
        self.call(move |store| store.ready_record(&site, &story))
            .await
    }

    async fn save_ready(&self, ready: SavedReady) -> Result<(), StoreError> {
        let told = ready.clone();
        self.call(move |store| store.save_ready(&ready)).await?;
        if let Some(hears) = &self.hears {
            hears(told);
        }
        Ok(())
    }

    async fn save(&self, page: Page) -> Result<(), StoreError> {
        let save =
            move |store: &mut Store| store.save_work_with(&page.saved, &page.lines, &page.notes);
        self.call(save).await
    }

    async fn forget(&self, work: WorkId) -> Result<(), StoreError> {
        self.call(move |store| store.forget_work(work)).await
    }

    async fn save_queue(&self, queue: Vec<WorkId>) -> Result<(), StoreError> {
        self.call(move |store| store.save_queue(&queue)).await
    }
}
