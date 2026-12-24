//! Keeps open work in a commit that no branch has.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use super::blobs::one_line;
use super::create_commit::{Author, NewCommit};
use super::differ::differ;
use super::error::GitError;
use super::fresh::SAVED;
use super::half_merge::HalfMerge;
use super::program::failure;
use super::repo::Commit;
use super::rescue::KEPT;
use super::stand_in::StandIn;
use super::state::leads_to;
use super::switch::check_staged;
use super::tree::{Files, Tree, tree_of};
use super::work_folder::WorkFolder;

/// `known` are trees that need no keeping: if each file is as in one of them,
/// there is nothing to do. Without it, a commit is made in any case.
pub(super) async fn keep(
    own: &StandIn<'_>,
    folder: &WorkFolder,
    tip: &Commit,
    files: &Files,
    known: Option<&[Tree]>,
) -> Result<Option<Commit>, GitError> {
    let is_known = match known {
        Some(known) => is_from(own, &files.tree, known).await?,
        None => false,
    };
    let sources = [tree_of(own, tip).await?, files.tree.clone()];
    let sources = [&sources, known.unwrap_or_default()].concat();
    let staged = staged(own, folder, tip).await?;
    let is_staged_known = is_from(own, &staged, &sources).await?;
    if is_known && is_staged_known {
        return Ok(None);
    }
    let staged = (!is_staged_known).then_some(staged);
    if let Some(commit) = kept_before(own, tip, files, staged.as_ref()).await? {
        return Ok(Some(commit));
    }
    let who = Author::program();
    let message = format!("Open changes in {}\n", folder.branch);
    let index = match &staged {
        Some(tree) => {
            let new = NewCommit {
                tree,
                parents: &[tip],
                message: &message,
            };
            Some(new.write(own, &who).await?)
        }
        None => None,
    };
    let parents: Vec<&Commit> = [tip].into_iter().chain(&index).collect();
    let new = NewCommit {
        tree: &files.tree,
        parents: &parents,
        message: &message,
    };
    let commit = new.write(own, &who).await?;
    name(own, &commit).await?;
    Ok(Some(commit))
}

/// Gives a commit a name, or Git would delete it some day.
async fn name(own: &StandIn<'_>, commit: &Commit) -> Result<(), GitError> {
    let name = format!("{KEPT}{commit}");
    let words = ["update-ref", "--no-deref", &name, commit.as_str()];
    own.ask(&own.words(&[&SAVED[..], &words].concat())).await?;
    Ok(())
}

/// Keeps the commit from before a merge if the branch no longer has it. Until
/// now, the note of the merge named it.
pub(super) async fn keep_ours(
    own: &StandIn<'_>,
    half: &HalfMerge,
    tip: &Commit,
) -> Result<Option<Commit>, GitError> {
    if leads_to(own, &half.ours, tip).await? {
        return Ok(None);
    }
    name(own, &half.ours).await?;
    Ok(Some(half.ours.clone()))
}

/// Whether each file of `tree` is as in one of the others. Files that are gone
/// count too.
async fn is_from(own: &StandIn<'_>, tree: &Tree, others: &[Tree]) -> Result<bool, GitError> {
    let mut left: Option<HashSet<PathBuf>> = None;
    for other in others {
        let changes = differ(own, other.as_str(), tree.as_str(), &[]).await?;
        let paths = changes.into_iter().map(|change| change.path);
        left = Some(match left {
            None => paths.collect(),
            Some(left) => paths.filter(|path| left.contains(path)).collect(),
        });
    }
    Ok(left.is_some_and(|left| left.is_empty()))
}

/// The same work, if it was kept before.
async fn kept_before(
    own: &StandIn<'_>,
    tip: &Commit,
    files: &Files,
    staged: Option<&Tree>,
) -> Result<Option<Commit>, GitError> {
    let glob = format!("--glob={KEPT}*");
    let words = ["log", "--no-walk=unsorted", "--format=%H %T %P", &glob];
    let list = own.ask(&own.call(words)).await?;
    for line in String::from_utf8_lossy(&list).lines() {
        let mut ids = line.split(' ');
        let commit = ids.next().and_then(Commit::parse);
        let is_same = ids.next() == Some(files.tree.as_str()) && ids.next() == Some(tip.as_str());
        if !is_same {
            continue;
        }
        let index = match ids.next().and_then(Commit::parse) {
            Some(index) => Some(tree_of(own, &index).await?),
            None => None,
        };
        if index.as_ref() == staged {
            return Ok(commit);
        }
    }
    Ok(None)
}

/// The files as the user has staged them.
async fn staged(own: &StandIn<'_>, folder: &WorkFolder, tip: &Commit) -> Result<Tree, GitError> {
    // Git would write to the one in the work folder.
    let copy = own.name(&uuid::Uuid::new_v4().to_string());
    let index = folder.data().join("index");
    let copied = fs::copy(&index, &copy);
    copied.map_err(|error| GitError::file(&index, &error))?;
    let call = own.call(["write-tree"]).with("GIT_INDEX_FILE", &copy);
    let answer = own.answer(&call.long()).await?;
    if let Some(tree) = Tree::parse(&one_line(&answer.text)) {
        return Ok(tree);
    }
    // Some files are in conflict there, which only the user can solve.
    check_staged(own, tip, &copy).await?;
    Err(failure(&answer))
}
