//! Talks to the remote at the linked address, with the login of the user.

use std::ffi::OsString;
use std::fmt::Debug;
use std::sync::Arc;
use std::time::Duration;

use super::call::{Call, Settings};
use super::error::GitError;
use super::program::failure;
use super::repo::{Commit, shared_folder};
use super::store::Store;
use super::user::UserSettings;

/// What the remote says about itself and one branch.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Remote {
    /// The newest commit of the branch.
    pub tip: Option<Commit>,
    pub default_branch: Option<String>,
}

impl Store {
    /// Keeps `kept` until Git has ended.
    ///
    /// `time` counts for Git alone, so that nothing changes after this returns.
    pub(super) async fn fetch_all(
        &self,
        kept: &Arc<impl Debug + Send + Sync + 'static>,
        time: Duration,
    ) -> Result<(), GitError> {
        let words = [
            "fetch",
            "--quiet",
            "--prune",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-auto-maintenance",
            "--no-recurse-submodules",
            "--upload-pack=git-upload-pack",
            "--",
            self.repo.address.as_str(),
            "+refs/heads/*:refs/heads/*",
            "+refs/tags/*:refs/tags/*",
        ];
        let call = self.call_remote(words).await?;
        let call = call.with("GIT_DIR", self.path());
        let answer = self.git.ask(&call.keep(kept).within(time)).await;
        answer.map(drop).map_err(too_slow)
    }

    /// A call that may use the login of the user. Needs a `GIT_DIR` of ours.
    pub(super) async fn call_remote<T: Into<OsString>>(
        &self,
        words: impl IntoIterator<Item = T>,
    ) -> Result<Call, GitError> {
        let settings = self.user_settings().await?;
        let call = Call::new(Settings::Login, words);
        Ok(settings.add_to(call, self.git.has_own_ssh()).long())
    }

    pub(super) async fn user_settings(&self) -> Result<UserSettings, GitError> {
        // The user may have deleted it since.
        let user = shared_folder(&self.repo.path).await;
        let user = user.unwrap_or_else(|_| self.path().to_path_buf());
        UserSettings::read(&self.git, &user, self.path()).await
    }

    /// Asks the remote right now, and leaves the store as it is.
    pub(super) async fn ask_remote(&self, branch: &str) -> Result<Remote, GitError> {
        let name = format!("refs/heads/{branch}");
        let words = [
            "ls-remote",
            "--symref",
            "--upload-pack=git-upload-pack",
            "--",
            self.repo.address.as_str(),
            "HEAD",
            &name,
        ];
        let call = self.call_remote(words).await?;
        let call = call.with("GIT_DIR", self.path());
        let answer = self.git.answer(&call.within(self.git.times.remote)).await;
        let answer = answer.map_err(too_slow)?;
        if answer.code != Some(0) {
            return Err(failure(&answer));
        }
        Ok(read_answer(&String::from_utf8_lossy(&answer.text), &name))
    }
}

fn too_slow(error: GitError) -> GitError {
    match error {
        GitError::TimedOut => GitError::RemoteTooSlow,
        error => error,
    }
}

/// Other branches can be in it, since Git also compares the ends of names.
fn read_answer(text: &str, name: &str) -> Remote {
    let entries: Vec<(&str, &str)> = text.lines().filter_map(|x| x.split_once('\t')).collect();
    let tip = entries.iter().find(|(_, known)| *known == name);
    let mut heads = entries.iter().filter(|(_, known)| *known == "HEAD");
    let default = heads.find_map(|(target, _)| target.strip_prefix("ref: refs/heads/"));
    Remote {
        tip: tip.and_then(|(commit, _)| Commit::parse(commit)),
        default_branch: default.map(str::to_string),
    }
}
