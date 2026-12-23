//! Submodules of a work folder.
//!
//! Git goes into submodules when it is asked for the state of a repo, and there
//! it obeys settings that an agent may have written. Three things keep it out:
//! settings of the clone (see `create`), a mark in the index, and an empty
//! folder that the sandbox of an agent shows in the place of each submodule.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use super::call::Call;
use super::error::GitError;
use super::files::{on_disk, stream};
use super::nested::with_ends;
use super::repo::Commit;
use super::stand_in::StandIn;
use super::status::Index;

const SUBMODULE: &str = "160000";
const LIST: [&str; 4] = ["ls-files", "-z", "-v", "--stage"];

pub(super) async fn index(own: &StandIn<'_>) -> Result<Index, GitError> {
    read_index(own, |call| call).await
}

/// `change` can name another index.
pub(super) async fn read_index(
    own: &StandIn<'_>,
    change: impl Fn(Call) -> Call,
) -> Result<Index, GitError> {
    let list = own.ask_about_files(change(own.call(LIST))).await?;
    on_disk(move || {
        let index = Index::parse(stream(&list)?)?;
        Ok(Index { list, ..index })
    })
    .await
}

/// Marks all submodules that aren't marked yet. Git loses the mark when a
/// submodule gets another commit, and with a sparse checkout.
/// `change` can say more about how that is done.
pub(super) async fn hide(
    own: &StandIn<'_>,
    index: &Index,
    change: impl Fn(Call) -> Call,
) -> Result<(), GitError> {
    if index.shown.is_empty() {
        return Ok(());
    }
    let call = own.call(["update-index", "--skip-worktree", "-z", "--stdin"]);
    let list = own.list(&with_ends(&index.shown))?;
    own.ask(&change(call.input(list))).await.map(drop)
}

/// The submodules that new commits add or set to another commit. For a merge
/// only those that are as on neither side.
pub(super) async fn changed_submodules(
    own: &StandIn<'_>,
    commit: &Commit,
    known: &str,
) -> Result<Vec<PathBuf>, GitError> {
    let words = [
        "log",
        "--stdin",
        "-c",
        "--root",
        "--raw",
        "--no-abbrev",
        "--no-renames",
        "--no-ext-diff",
        "--ignore-submodules=none",
        "--format=",
        "-z",
    ];
    let list = own.list(format!("{commit}\n{known}").as_bytes())?;
    let text = own.ask(&own.call(words).long().input(list)).await?;
    let mut found = submodules_in(&text);
    found.sort();
    found.dedup();
    Ok(found)
}

/// Reads entries such as `:100644 160000 <old> <new> M<nul>path<nul>`. With two
/// parents there are two colons, and one more mode and ID.
fn submodules_in(text: &[u8]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut parts = text.split(|byte| *byte == 0);
    while let Some(part) = parts.next() {
        let facts = String::from_utf8_lossy(part);
        let facts = facts.trim_start();
        let parents = facts.bytes().take_while(|byte| *byte == b':').count();
        if parents == 0 {
            continue;
        }
        let new = facts[parents..].split(' ').nth(parents);
        if let Some(path) = parts.next()
            && new == Some(SUBMODULE)
        {
            found.push(PathBuf::from(OsStr::from_bytes(path)));
        }
    }
    found
}
