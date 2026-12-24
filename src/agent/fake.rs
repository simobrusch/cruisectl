//! A runner that follows a script and starts nothing, for tests.

use std::collections::VecDeque;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::{fs, io};

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::{AgentEnd, AgentPlace, StepJob, StepRunner};
use crate::domain::work::{Spent, StepEnd, WorkId, Yield};

/// What the agent does in one step.
#[derive(Clone)]
pub struct Act {
    /// Files in the folder of the work and what is in them then. `None` removes
    /// the file.
    pub files: Vec<(PathBuf, Option<String>)>,
    pub end: AgentEnd,
    /// Changes the files, but then goes on until it is stopped.
    pub is_endless: bool,
}

impl Act {
    /// Ends in this way, without a word.
    pub fn ending(end: StepEnd) -> Self {
        let end = AgentEnd {
            end,
            answer: None,
            words: String::new(),
            refused: Vec::new(),
            spent: Spent::default(),
            conversation_micro_dollars: None,
            is_total_saved: false,
        };
        Self {
            files: Vec::new(),
            end,
            is_endless: false,
        }
    }

    pub fn done() -> Self {
        Self::ending(StepEnd::Done(Yield::Nothing))
    }

    #[must_use]
    pub fn writing(mut self, file: &str, text: &str) -> Self {
        self.files.push((file.into(), Some(text.into())));
        self
    }
}

/// Does one act after the other, whatever the job says.
#[derive(Default)]
pub struct FakeRunner {
    acts: Mutex<VecDeque<Act>>,
    jobs: Mutex<Vec<(WorkId, StepJob)>>,
}

impl FakeRunner {
    pub fn new(acts: impl IntoIterator<Item = Act>) -> Self {
        Self {
            acts: Mutex::new(acts.into_iter().collect()),
            jobs: Mutex::default(),
        }
    }

    /// The jobs so far.
    pub fn jobs(&self) -> Vec<(WorkId, StepJob)> {
        locked(&self.jobs).clone()
    }
}

#[async_trait]
impl StepRunner for FakeRunner {
    async fn run(
        &self,
        work: &WorkId,
        place: &AgentPlace,
        job: StepJob,
        stop: CancellationToken,
    ) -> AgentEnd {
        if stop.is_cancelled() {
            return Act::ending(StepEnd::Stopped).end;
        }
        locked(&self.jobs).push((*work, job));
        let Some(act) = locked(&self.acts).pop_front() else {
            return failed("The script has no more acts.".into());
        };
        for (file, text) in &act.files {
            if let Err(error) = change(&place.folder, file, text.as_deref()) {
                return failed(format!("Could not change {}: {error}", file.display()));
            }
        }
        if act.is_endless {
            stop.cancelled().await;
            return Act::ending(StepEnd::Stopped).end;
        }
        act.end
    }
}

fn failed(why: String) -> AgentEnd {
    Act::ending(StepEnd::Failed { why, again: false }).end
}

fn change(folder: &Path, file: &Path, text: Option<&str>) -> io::Result<()> {
    if !file
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(io::Error::other("it isn't in the folder of the work"));
    }
    let file = folder.join(file);
    let Some(text) = text else {
        return fs::remove_file(file);
    };
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(file, text)
}

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
