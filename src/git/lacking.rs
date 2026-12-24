//! Finds out which changes of main a solved merge leaves out.
//!
//! The question goes to Git: main's changes are merged into the solution once
//! more. If that adds anything, the solution lacks it.

use std::collections::HashSet;
use std::path::PathBuf;

use super::blobs::{ALL, Blob, one_line, read_blobs};
use super::create_commit::{Author, NewCommit};
use super::differ::{Change, LINK, NOTHING, SUBMODULE, differ, find};
use super::error::GitError;
use super::half_merge::HalfMerge;
use super::merge::merged;
use super::repo::Commit;
use super::sides::{Side, side_of};
use super::stand_in::StandIn;
use super::status::paths_in;
use super::tree::{Tree, sorted};

/// Files in which `now` lacks something that main has changed, as far as Git can
/// tell. A part that was in conflict counts only if it is as before the merge:
/// anything else can be the right solution. In the other parts and files, main's
/// change has to be there as it is.
pub(super) async fn lacking(
    own: &StandIn<'_>,
    half: &HalfMerge,
    now: &Tree,
) -> Result<Vec<PathBuf>, GitError> {
    let who = Author::program();
    let after = async |tree: &Tree| {
        let new = NewCommit {
            tree,
            parents: &[&half.ours],
            message: "Compare\n",
        };
        new.write(own, &who).await
    };
    let main = after(&as_main_has_it(own, half).await?).await?;
    let now_commit = after(now).await?;
    let (both, conflicts) = merged(own, &now_commit, &main).await?;
    let added = differ(own, now.as_str(), both.as_str(), &[]).await?;
    let was_solved = |path: &PathBuf| half.files.contains(path);
    let (solved, others): (Vec<_>, Vec<_>) = added
        .into_iter()
        .partition(|change| was_solved(&change.path));
    let others = others.into_iter().map(|change| change.path);
    let conflicts = conflicts.into_iter().filter(|path| !was_solved(path));
    let mut found: Vec<PathBuf> = others.chain(conflicts).collect();
    found.extend(incomplete(own, solved, [&now_commit, &main]).await?);
    found.extend(undecided(own, half, now).await?);
    Ok(sorted(found))
}

/// The files as they were merged, but with main's side of each conflict.
async fn as_main_has_it(own: &StandIn<'_>, half: &HalfMerge) -> Result<Tree, GitError> {
    let by_main = differ(own, half.ours.as_str(), half.tree.as_str(), &[]).await?;
    let files = by_main.into_iter();
    let files = files.filter(|change| half.files.contains(&change.path) && has_text(&change.kind));
    let files: Vec<Change> = files.collect();
    let ids = files.iter().map(|change| change.id.clone()).collect();
    let commits = [&half.ours, &half.main].map(ToString::to_string);
    let texts = read_blobs(own, ids, ALL, move |_, blob| match blob {
        Blob::Whole(text) => {
            let sides = [commits[0].as_str(), commits[1].as_str()];
            let taken = side_of(&text, sides, Side::Second);
            (taken != text).then_some(taken)
        }
        Blob::NotRead(_) => None,
    });
    let mut lines = Vec::new();
    for (change, text) in files.into_iter().zip(texts.await?) {
        let Some(text) = text else { continue };
        let call = own.call(["hash-object", "-w", "--stdin"]);
        let id = one_line(&own.ask(&call.input(own.list(&text)?)).await?);
        lines.extend(Change { id, ..change }.for_index());
    }
    let index = own.name(&uuid::Uuid::new_v4().to_string());
    let read = own.call(["read-tree", half.tree.as_str()]).long();
    own.ask(&read.with("GIT_INDEX_FILE", &index)).await?;
    let add = own.call(["update-index", "-z", "--index-info"]);
    let add = add.input(own.list(&lines)?).with("GIT_INDEX_FILE", &index);
    own.ask(&add).await?;
    let write = own.call(["write-tree"]).long();
    let id = own.ask(&write.with("GIT_INDEX_FILE", &index)).await?;
    let tree = Tree::parse(&one_line(&id));
    tree.ok_or_else(|| GitError::Failed("it gave no tree".to_string()))
}

fn has_text(kind: &str) -> bool {
    ![NOTHING, LINK, SUBMODULE].contains(&kind)
}

/// Those of these files that main adds something to, apart from the parts that
/// are in conflict again.
async fn incomplete(
    own: &StandIn<'_>,
    files: Vec<Change>,
    commits: [&Commit; 2],
) -> Result<Vec<PathBuf>, GitError> {
    let is_text = |change: &Change| has_text(&change.kind) && change.kind == change.old_kind;
    let (texts, others): (Vec<_>, Vec<_>) = files.into_iter().partition(is_text);
    let ids = texts.iter().flat_map(|change| [&change.old_id, &change.id]);
    let ids = ids.cloned().collect();
    let commits = commits.map(ToString::to_string);
    let read = read_blobs(own, ids, ALL, move |at, blob| {
        let Blob::Whole(text) = blob else {
            return Vec::new();
        };
        let text = if at % 2 == 0 {
            text
        } else {
            side_of(&text, [&commits[0], &commits[1]], Side::First)
        };
        // Git ends the last line, or a mark couldn't come after it.
        let end = text.strip_suffix(b"\n").unwrap_or(&text);
        end.strip_suffix(b"\r").unwrap_or(end).to_vec()
    });
    let read = read.await?;
    let pairs = texts.into_iter().zip(read.chunks(2));
    let more = pairs.filter(|(_, pair)| pair.first() != pair.last());
    let more = more.map(|(change, _)| change);
    Ok(others.into_iter().chain(more).map(|x| x.path).collect())
}

/// Files in conflict that are still as the merge has left them. Some, such as
/// pictures and deleted files, have no marks that would show it.
async fn undecided(
    own: &StandIn<'_>,
    half: &HalfMerge,
    now: &Tree,
) -> Result<Vec<PathBuf>, GitError> {
    let after = differ(own, half.tree.as_str(), now.as_str(), &[]).await?;
    let there = own.call(["ls-tree", "-r", "-z", "--name-only", half.tree.as_str()]);
    let there = own.ask(&there.long()).await?;
    let there: HashSet<PathBuf> = paths_in(&there).collect();
    let files = half.files.iter().filter(|path| there.contains(*path));
    let files = files.filter(|path| find(&after, path).is_none());
    Ok(files.cloned().collect())
}
