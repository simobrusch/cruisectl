//! Work folders whose calls run on a thread of their own. Git and the tests of a large
//! repo keep a thread busy for a while, and the one of the engine also answers the windows.

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;
use tokio_util::task::AbortOnDropHandle;

use crate::agent::AgentPlace;
use crate::domain::Sha;
use crate::domain::pr_text::Places;
use crate::domain::weakened::WeakChange;
use crate::domain::work::{Merged, Tree, WorkPlace};
use crate::engine::own_thread::OwnThread;
use crate::engine::works::{
    Changed, Cut, Failure, Folders, Guide, Newest, RepoTemplate, Start, Tested,
};

pub struct Beside<F> {
    inner: Arc<F>,
    /// Started by the first call, and ends with this.
    thread: Mutex<Option<OwnThread>>,
}

impl<F: Folders + 'static> Beside<F> {
    pub fn new(inner: F) -> Self {
        Self {
            inner: Arc::new(inner),
            thread: Mutex::default(),
        }
    }

    fn handle(&self) -> Result<Handle, Failure> {
        let mut thread = self.thread.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(thread) = &*thread {
            return Ok(thread.handle().clone());
        }
        let started = OwnThread::start("work folders").map_err(|error| Failure {
            why: format!("Could not start to work in the folders: {}", error.kind()),
            again: true,
        })?;
        Ok(thread.insert(started).handle().clone())
    }

    /// Ends with the caller, as if it ran there.
    pub(super) async fn run<T, W>(
        &self,
        work: impl FnOnce(Arc<F>) -> W + Send,
    ) -> Result<T, Failure>
    where
        T: Send + 'static,
        W: Future<Output = Result<T, Failure>> + Send + 'static,
    {
        let running = self.handle()?.spawn(work(self.inner.clone()));
        let done = AbortOnDropHandle::new(running).await;
        done.unwrap_or_else(|_| {
            Err(Failure {
                why: "Something went wrong in cruisectl. Please report this".into(),
                again: false,
            })
        })
    }
}

#[async_trait]
impl<F: Folders + 'static> Folders for Beside<F> {
    async fn make(&self, work: &WorkPlace) -> Result<Start, Failure> {
        let work = work.clone();
        self.run(|inner| async move { inner.make(&work).await })
            .await
    }

    async fn find(&self, work: &WorkPlace) -> Result<Option<Start>, Failure> {
        let work = work.clone();
        self.run(|inner| async move { inner.find(&work).await })
            .await
    }

    async fn is_quiet(&self, work: &WorkPlace) -> Result<bool, Failure> {
        let work = work.clone();
        self.run(|inner| async move { inner.is_quiet(&work).await })
            .await
    }

    async fn tree(&self, work: &WorkPlace) -> Result<Tree, Failure> {
        let work = work.clone();
        self.run(|inner| async move { inner.tree(&work).await })
            .await
    }

    async fn agent_place(&self, work: &WorkPlace) -> Result<AgentPlace, Failure> {
        let work = work.clone();
        self.run(|inner| async move { inner.agent_place(&work).await })
            .await
    }

    async fn review_place(&self, work: &WorkPlace, commit: &Sha) -> Result<AgentPlace, Failure> {
        let (work, commit) = (work.clone(), commit.clone());
        self.run(|inner| async move { inner.review_place(&work, &commit).await })
            .await
    }

    async fn changed(&self, work: &WorkPlace, commit: &Sha) -> Result<Changed, Failure> {
        let (work, commit) = (work.clone(), commit.clone());
        self.run(|inner| async move { inner.changed(&work, &commit).await })
            .await
    }

    async fn leave_place(&self, place: &AgentPlace) {
        let place = place.clone();
        let left = self.run(|inner| async move {
            inner.leave_place(&place).await;
            Ok(())
        });
        note(left.await);
    }

    async fn clean_up(&self) {
        let cleaned = self.run(|inner| async move {
            inner.clean_up().await;
            Ok(())
        });
        note(cleaned.await);
    }

    async fn test(
        &self,
        work: &WorkPlace,
        stop: CancellationToken,
    ) -> Result<Cut<Tested>, Failure> {
        let work = work.clone();
        self.run(|inner| async move { inner.test(&work, stop).await })
            .await
    }

    async fn guide(&self, work: &WorkPlace) -> Result<Guide, Failure> {
        let work = work.clone();
        self.run(|inner| async move { inner.guide(&work).await })
            .await
    }

    async fn template(
        &self,
        work: &WorkPlace,
        wanted: Option<&str>,
    ) -> Result<RepoTemplate, Failure> {
        let (work, wanted) = (work.clone(), wanted.map(String::from));
        self.run(|inner| async move { inner.template(&work, wanted.as_deref()).await })
            .await
    }

    async fn places(&self, work: &WorkPlace) -> Result<Places, Failure> {
        let work = work.clone();
        self.run(|inner| async move { inner.places(&work).await })
            .await
    }

    async fn newest(&self, work: &WorkPlace) -> Result<Newest, Failure> {
        let work = work.clone();
        self.run(|inner| async move { inner.newest(&work).await })
            .await
    }

    async fn commit(
        &self,
        work: &WorkPlace,
        since: &Sha,
        files: &Tree,
        message: &str,
    ) -> Result<Option<Sha>, Failure> {
        let (work, since, files) = (work.clone(), since.clone(), files.clone());
        let message = message.to_string();
        self.run(|inner| async move { inner.commit(&work, &since, &files, &message).await })
            .await
    }

    async fn inspect(&self, work: &WorkPlace) -> Result<Vec<WeakChange>, Failure> {
        let work = work.clone();
        self.run(|inner| async move { inner.inspect(&work).await })
            .await
    }

    async fn push(&self, work: &WorkPlace, commit: &Sha) -> Result<(), Failure> {
        let (work, commit) = (work.clone(), commit.clone());
        self.run(|inner| async move { inner.push(&work, &commit).await })
            .await
    }

    async fn remote(&self, work: &WorkPlace) -> Result<Option<Sha>, Failure> {
        let work = work.clone();
        self.run(|inner| async move { inner.remote(&work).await })
            .await
    }

    async fn merge_main(&self, work: &WorkPlace, since: &Sha) -> Result<Merged, Failure> {
        let (work, since) = (work.clone(), since.clone());
        self.run(|inner| async move { inner.merge_main(&work, &since).await })
            .await
    }

    async fn leave_merge(&self, work: &WorkPlace, head: Option<&Sha>) -> Result<(), Failure> {
        let (work, head) = (work.clone(), head.cloned());
        self.run(|inner| async move { inner.leave_merge(&work, head.as_ref()).await })
            .await
    }
}

fn note(cleaned: Result<(), Failure>) {
    if let Err(failure) = cleaned {
        tracing::warn!("could not clean up: {}", failure.why);
    }
}
