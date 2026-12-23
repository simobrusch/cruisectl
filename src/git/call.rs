//! One call of Git: its words, its environment, and what goes in and out.

use std::ffi::{OsStr, OsString};
use std::fmt::Debug;
use std::fs::File;
use std::io::Seek;
use std::sync::Arc;
use std::time::Duration;

use super::error::GitError;
use super::inside::View;
use super::run::{Kept, Pipes};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Settings {
    /// Only ours. Filters that the user has set up don't run either, since the
    /// repo decides which files they get.
    Ours,
    /// Ours, with the environment that the user's login needs.
    Login,
    /// The user's files too. Only to read what is in them.
    Users,
}

/// One Git command with its own environment.
#[derive(Debug)]
pub(super) struct Call {
    pub settings: Settings,
    pub words: Vec<OsString>,
    pub environment: Vec<(OsString, OsString)>,
    pub is_long: bool,
    /// In place of the usual limit.
    pub time: Option<Duration>,
    /// Its answer is about all files of a repo.
    pub is_wide: bool,
    /// Doesn't wait for a lock of another Git command.
    pub is_hasty: bool,
    pub view: Option<View>,
    input: Option<File>,
    pub output: Option<File>,
    keep: Vec<Kept>,
}

impl Call {
    pub fn new<T: Into<OsString>>(settings: Settings, words: impl IntoIterator<Item = T>) -> Self {
        Self {
            settings,
            words: words.into_iter().map(Into::into).collect(),
            environment: Vec::new(),
            is_long: false,
            time: None,
            is_wide: false,
            is_hasty: false,
            view: None,
            input: None,
            output: None,
            keep: Vec::new(),
        }
    }

    pub fn with(mut self, name: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.environment.push((name.into(), value.into()));
        self
    }

    pub fn path(mut self, path: impl AsRef<OsStr>) -> Self {
        self.words.push(path.as_ref().to_os_string());
        self
    }

    pub fn long(mut self) -> Self {
        self.is_long = true;
        self
    }

    pub fn within(mut self, time: Duration) -> Self {
        self.time = Some(time);
        self
    }

    pub fn wide(mut self) -> Self {
        self.is_wide = true;
        self
    }

    pub fn hasty(mut self) -> Self {
        self.is_hasty = true;
        self
    }

    /// Runs in the sandbox, or not at all.
    pub fn inside(mut self, view: View) -> Self {
        self.view = Some(view);
        self
    }

    pub fn input(mut self, input: File) -> Self {
        self.input = Some(input);
        self
    }

    pub fn output(mut self, output: File) -> Self {
        self.output = Some(output);
        self
    }

    /// Stays until the command has ended, even if nobody waits for that.
    pub fn keep(mut self, kept: &Arc<impl Debug + Send + Sync + 'static>) -> Self {
        let kept = Arc::clone(kept);
        self.keep.push(kept);
        self
    }

    /// A second try begins with the files as the first one did.
    pub fn pipes(&self) -> Result<Pipes, GitError> {
        let again = |file: &Option<File>| {
            let file = file.as_ref().map(|mut file| {
                file.rewind()?;
                file.try_clone()
            });
            file.transpose()
                .map_err(|error| GitError::Failed(error.kind().to_string()))
        };
        if let Some(output) = &self.output {
            let emptied = output.set_len(0);
            emptied.map_err(|error| GitError::Failed(error.kind().to_string()))?;
        }
        Ok(Pipes {
            input: again(&self.input)?,
            output: again(&self.output)?,
            keep: self.keep.clone(),
        })
    }
}
