//! A linked repo, and what of it is trusted.

use std::ffi::OsStr;
use std::fmt;
use std::path::{Path, PathBuf};

use super::address::Address;
use super::call::{Call, Settings};
use super::error::GitError;
use super::files::{on_disk, path_in};
use super::program::Git;

/// A repo that the user linked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    pub name: RepoName,
    /// The user's own repo. It is only read.
    pub path: PathBuf,
    /// Where pushes go and where the store gets its commits from.
    pub address: Address,
    pub default_branch: String,
}

/// Such as `shop/pay`. Each linked repo needs its own: it names the folder.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RepoName(String);

impl RepoName {
    pub fn parse(name: &str) -> Result<Self, GitError> {
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        let part_is_fine =
            |part: &str| !["", ".", ".."].contains(&part) && part.chars().all(is_plain);
        let has_two = name.split('/').count() == 2;
        if !has_two || name.len() > 200 || !name.split('/').all(part_is_fine) {
            return Err(GitError::RepoName(name.to_string()));
        }
        Ok(Self(name.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The full ID of a commit.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Commit(String);

impl Commit {
    pub fn parse(id: &str) -> Option<Self> {
        let is_id = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
        let fits = [40, 64].contains(&id.len()) && id.chars().all(is_id);
        fits.then(|| Self(id.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Commit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Git {
    /// Where the repo pushes to, to be asked when the user links it. `None` if
    /// it has no remote `origin`.
    pub async fn address(&self, path: &Path) -> Result<Option<Address>, GitError> {
        let settings = RepoSettings::read(self, &shared_folder(path).await?).await?;
        let written = settings.get("remote.origin.pushurl");
        let written = written.or_else(|| settings.get("remote.origin.url"));
        written.map(Address::parse).transpose()
    }
}

/// The Git folder of a repo, also if `path` is only one of its worktrees.
pub(super) async fn shared_folder(path: &Path) -> Result<PathBuf, GitError> {
    let path = path.to_path_buf();
    on_disk(move || shared_folder_of(&path)).await
}

fn shared_folder_of(path: &Path) -> Result<PathBuf, GitError> {
    let not_a_repo = || GitError::NotARepo(path.to_path_buf());
    let inside = path.join(".git");
    let own = match path_in_folder(&inside)? {
        Some(elsewhere) => elsewhere,
        None if inside.is_dir() => inside,
        None => path.to_path_buf(),
    };
    let shared = path_in(&own.join("commondir"), "")?.unwrap_or(own);
    let shared = shared.canonicalize().map_err(|_| not_a_repo())?;
    if shared.join("HEAD").is_file() && shared.join("objects").is_dir() {
        return Ok(shared);
    }
    Err(not_a_repo())
}

fn path_in_folder(inside: &Path) -> Result<Option<PathBuf>, GitError> {
    if inside.is_file() {
        path_in(inside, "gitdir: ")
    } else {
        Ok(None)
    }
}

/// The settings file of a repo, read as plain data: Git runs nothing for it
/// and opens no other file that it names.
pub(super) struct RepoSettings(Vec<(String, String)>);

impl RepoSettings {
    pub async fn read(git: &Git, shared: &Path) -> Result<Self, GitError> {
        let words = ["config", "--no-includes", "--list", "-z", "--file"].map(OsStr::new);
        let file = shared.join("config");
        let words = words.into_iter().chain([file.as_os_str()]);
        let text = git.ask(&Call::new(Settings::Ours, words)).await?;
        let entries = text.split(|byte| *byte == 0).filter(|x| !x.is_empty());
        let entries = entries.map(|entry| {
            let entry = String::from_utf8_lossy(entry);
            // A name without a value means yes.
            let (name, value) = entry.split_once('\n').unwrap_or((&entry, "true"));
            (name.to_string(), value.to_string())
        });
        Ok(Self(entries.collect()))
    }

    /// The last one counts, as in Git.
    pub fn get(&self, name: &str) -> Option<&str> {
        let mut entries = self.0.iter().rev();
        let entry = entries.find(|(known, _)| known == name);
        entry.map(|(_, value)| value.as_str())
    }

    /// Whether the store with these settings belongs to this address.
    pub fn has_address(&self, repo: &Repo) -> bool {
        self.get("remote.origin.url") == Some(repo.address.as_str())
    }

    /// Whether it fetches files only when they are needed.
    pub fn is_partial(&self) -> bool {
        self.get("extensions.partialclone").is_some()
    }

    /// How objects are named, for the settings of a repo of ours.
    pub fn format(&self) -> &'static str {
        match self.get("extensions.objectformat") {
            Some("sha256") => "[extensions]\n\tobjectFormat = sha256\n",
            _ => "",
        }
    }
}
