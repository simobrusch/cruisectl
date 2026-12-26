//! Takes commits from one Git folder to another as bytes. No path, setting or
//! name comes with them.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::call::{Call, Settings};
use super::entries::check_entries;
use super::error::GitError;
use super::files::on_disk;
use super::layout::{Layout, core};
use super::lost::lines;
use super::repo::Commit;
use super::scratch::Temp;
use super::sizes::Limits;
use super::stand_in::{StandIn, input};
use super::store::Store;

/// Packs what `wanted` names: a line per commit, those after `^` are known.
/// `more` can be an option.
pub(super) async fn pack(
    stand_in: &StandIn<'_>,
    wanted: &str,
    more: Option<&str>,
) -> Result<PathBuf, GitError> {
    pack_with(stand_in, wanted, more, |call| call).await
}

/// `see` can tell Git of more places with objects.
pub(super) async fn pack_with(
    stand_in: &StandIn<'_>,
    wanted: &str,
    more: Option<&str>,
    see: impl Fn(Call) -> Call,
) -> Result<PathBuf, GitError> {
    let words = [
        "pack-objects",
        "--revs",
        "--thin",
        "--stdout",
        "--delta-base-offset",
        // For each thread. The files of an agent can be big.
        "--window-memory=128m",
        "-q",
    ];
    let (path, output) = stand_in.output("output")?;
    let call = more.iter().fold(stand_in.call(words), Call::path);
    let call = call.long().output(output);
    let call = call.input(stand_in.list(wanted.as_bytes())?);
    stand_in.ask(&see(call)).await?;
    Ok(path)
}

/// Adds a pack to the repo that `call` is for.
pub(super) fn unpack(call: impl Fn([&str; 4]) -> Call, pack: &Path) -> Result<Call, GitError> {
    let file = File::open(pack).map_err(|error| GitError::file(pack, &error))?;
    let words = ["index-pack", "--stdin", "--strict", "--fix-thin"];
    Ok(call(words).long().input(file))
}

/// Takes the commits of an agent from a pack into a work folder. They are only
/// files there that Git doesn't need, until something names them.
pub(super) async fn receive(
    store: &Store,
    own: &StandIn<'_>,
    pack: &Path,
    commits: &[Commit],
    known: &str,
) -> Result<(), GitError> {
    let quarantine = Quarantine::new(store, &own.objects())?;
    quarantine.take(pack, commits, known).await?;
    quarantine.release(own.objects()).await?;
    // They were counted before, but where the agent could still change them.
    let wanted = lines(commits) + known;
    check_entries(own, &wanted, Limits::default()).await
}

/// A repo of ours, where the commits of an agent wait until they are checked.
struct Quarantine<'a> {
    store: &'a Store,
    temp: Arc<Temp>,
}

impl<'a> Quarantine<'a> {
    /// `objects` is the folder of those who will get the commits.
    fn new(store: &'a Store, objects: &Path) -> Result<Self, GitError> {
        let temp = Arc::new(store.scratch.folder()?);
        let layout = Layout {
            config: core(true, store.format),
            head: "none",
            borrows_from: Some(objects),
            refs: &[],
        };
        let written = layout.write(&temp.path);
        written.map_err(|error| GitError::file(&temp.path, &error))?;
        Ok(Self { store, temp })
    }

    /// Fails unless the commits are in the pack with everything that they need.
    async fn take(&self, pack: &Path, commits: &[Commit], known: &str) -> Result<(), GitError> {
        let call = unpack(|words| self.call(words), pack)?;
        self.store.git.ask(&call).await?;
        for commit in commits {
            let call = self.call(["cat-file", "-t", commit.as_str()]);
            if self.store.git.ask(&call).await? != b"commit\n" {
                return Err(GitError::NoCommit(commit.to_string()));
            }
        }
        let list = lines(commits) + known;
        let words = ["rev-list", "--objects", "--quiet", "--stdin"];
        let call = self.call(words).long();
        let call = call.input(input(&self.temp.path, list.as_bytes())?);
        self.store.git.ask(&call).await.map(drop)
    }

    /// Moves the objects to `objects`. Nothing there changes for Git until the
    /// index of a pack is there, so that comes last.
    async fn release(self, objects: PathBuf) -> Result<(), GitError> {
        on_disk(move || {
            let from = self.temp.path.join("objects/pack");
            let to = objects.join("pack");
            let failed = |error: &std::io::Error| GitError::file(&to, error);
            fs::create_dir_all(&to).map_err(|error| failed(&error))?;
            let entries = fs::read_dir(&from).map_err(|error| failed(&error))?;
            let mut names: Vec<_> = entries.flatten().map(|entry| entry.file_name()).collect();
            names.sort_by_key(|name| Path::new(name).extension().is_some_and(|x| x == "idx"));
            for name in names {
                fs::rename(from.join(&name), to.join(&name)).map_err(|error| failed(&error))?;
            }
            Ok(())
        })
        .await
    }

    fn call<const N: usize>(&self, words: [&str; N]) -> Call {
        Call::new(Settings::Ours, words)
            .with("GIT_DIR", &self.temp.path)
            .keep(&self.temp)
    }
}
