//! Finds the changes of a work that make checks weaker.
//!
//! What the checks use comes from the main branch at the remote, by its commit. An
//! agent could take a script out of its own branch, and choose where it has parted.

use tokio::task::spawn_blocking;

use super::failure::failed;
use crate::domain::weakened::{self, Text, WantedTexts, weakened_from};
use crate::domain::work::WeakId;
use crate::engine::works::Failure;
use crate::git::{self, Commit, FilePair, FileSide, GitError, Store, WorkFolder, WorkFolders};

/// All that `folder` has weakened since `main`, for a repo whose tests are run with
/// this command.
pub(super) async fn weakened(
    folders: &WorkFolders,
    folder: &WorkFolder,
    main: &Commit,
    command: &str,
) -> Result<Vec<WeakId>, Failure> {
    let head = folders.newest(folder).await.map_err(failed)?.commit;
    let changes = folders.changes(folder, main, &head).await;
    let changes: Vec<_> = changes
        .map_err(failed)?
        .into_iter()
        .filter_map(pair)
        .collect();
    if changes.is_empty() {
        return Ok(Vec::new());
    }
    let paths = folders.store().paths_at(main).await.map_err(failed)?;
    let mut wanted = WantedTexts::new(paths, command);
    for path in wanted.wanted() {
        let text = text_at(folders.store(), main, &path).await?;
        wanted.read(&path, &text);
    }
    let used = wanted.done().map_err(|error| Failure {
        why: error.to_string(),
        again: true,
    })?;
    // It can take seconds.
    let judged = spawn_blocking(move || weakened_from(&changes, &used)).await;
    let judged = judged.map_err(|_| Failure {
        why: "The changes couldn't be checked, because something went wrong in cruisectl".into(),
        again: false,
    })?;
    let ids = judged.weakened.into_iter().map(|weak| weak.id);
    Ok(ids.chain(judged.controls.map(|all| all.id)).collect())
}

/// One that nobody can read could name any file, so it counts as too large.
async fn text_at(store: &Store, main: &Commit, path: &str) -> Result<Text, Failure> {
    match store.file_at(main, path).await {
        Ok(Some(text)) => Ok(Text::Whole(text)),
        Ok(None) | Err(GitError::File { .. }) => Ok(Text::TooLarge(String::new())),
        Err(error) => Err(failed(error)),
    }
}

fn pair(FilePair { was, now }: FilePair) -> Option<weakened::FilePair> {
    let name = |side: &FileSide| side.path.to_string_lossy().into_owned();
    let (old, new) = (was.as_ref().map(name), now.as_ref().map(name));
    let path = new.or_else(|| old.clone())?;
    Some(weakened::FilePair {
        old_path: old.filter(|old| *old != path),
        path,
        was: was.map(text),
        now: now.map(text),
    })
}

fn text(side: FileSide) -> Text {
    match side.text {
        git::Text::Whole(text) => Text::Whole(text),
        git::Text::NotText => Text::NotText(side.id),
        git::Text::NotRead => Text::TooLarge(side.id),
    }
}
