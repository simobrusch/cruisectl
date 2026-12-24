//! Finds out which changes of main the solution of a merge lacks.
//!
//! There are two questions. The changes of main that were in no conflict have to
//! be there as they are, so Git merges them into the solution once more, and
//! whatever that adds is missing. For the conflicts, Git can't tell: there the
//! lines are compared, see `solution` and `place`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use super::blobs::{Blob, Most, one_line, read_blobs};
use super::compare::parted;
use super::create_commit::{Author, NewCommit};
use super::differ::{Change, NOTHING, differ, line_for_index};
use super::error::GitError;
use super::files::on_disk;
use super::half_merge::HalfMerge;
use super::hunks::{has_conflict, parts, with_side};
use super::listing::{Entry, Listing};
use super::merge::merged_for_parts;
use super::missing::MissingChange;
use super::repo::Commit;
use super::solution::Solution;
use super::stand_in::StandIn;
use super::tree::Tree;

const MB: u64 = 1024 * 1024;
/// Bigger files are only compared as a whole.
const READ: Most = Most {
    each: 16 * MB,
    together: 512 * MB,
};
const WITH_NAMES: [&str; 2] = ["-M", "-l1000"];

pub(super) type Entries = HashMap<PathBuf, Entry>;
/// By their IDs.
pub(super) type Texts = HashMap<String, Content>;

pub(super) enum Content {
    Text(Vec<u8>),
    /// It has a zero in it.
    NoText,
    TooBig,
}

impl Content {
    pub fn text(&self) -> Option<&[u8]> {
        match self {
            Self::Text(text) => Some(text),
            Self::NoText | Self::TooBig => None,
        }
    }
}

/// What `now` lacks of all that main has changed. Whatever nobody can tell for
/// sure is in it too.
pub(super) async fn lacking(
    own: &StandIn<'_>,
    half: &HalfMerge,
    now: &Tree,
) -> Result<Vec<MissingChange>, GitError> {
    let (merged, conflicts) = merged_for_parts(own, &half.ours, &half.main).await?;
    let files = half.files.iter().cloned().chain(conflicts);
    let conflicts: BTreeSet<PathBuf> = files.collect();
    let lists = Lists {
        ours: Listing::read(own, half.ours.as_str()).await?,
        main: Listing::read(own, half.main.as_str()).await?,
        merged: Listing::read(own, merged.as_str()).await?,
        now: Listing::read(own, now.as_str()).await?,
    };
    let clean = lists.without_conflicts(own, &conflicts).await?;
    let clean_tree = with_entries(own, &merged, &clean).await?;
    let (all, again) = merged_again(own, &half.ours, now, &clean_tree).await?;
    let missing = differ(own, now.as_str(), all.as_str(), &[]).await?;
    let edits = differ(own, clean_tree.as_str(), now.as_str(), &WITH_NAMES).await?;
    let by_main = differ(own, half.ours.as_str(), clean_tree.as_str(), &WITH_NAMES);
    let by_main = by_main.await?;
    let since_base = since_base(own, half, &conflicts).await?;

    let changes = [&missing, &edits, &by_main];
    let changes = changes.into_iter().flatten();
    let paths = changes.flat_map(|change| [Some(&change.path), change.old_path.as_ref()]);
    let paths = paths.flatten().chain(&conflicts).chain(&again).cloned();
    let paths: HashSet<PathBuf> = paths.collect();
    let mut solution = Solution {
        ours: lists.ours.pick(&paths),
        main: lists.main.pick(&paths),
        merged: lists.merged.pick(&paths),
        now: lists.now.pick(&paths),
        clean: lists.merged.pick(&paths),
        conflicts,
        again: again.into_iter().collect(),
        missing,
        edits,
        by_main,
        since_base,
        texts: Texts::new(),
        all_ours: lists.ours,
    };
    for (path, entry) in clean {
        match entry {
            Some(entry) => solution.clean.insert(path, entry),
            None => solution.clean.remove(&path),
        };
    }
    solution.texts = texts(own, solution.ids()).await?;
    on_disk(move || Ok(solution.lacks())).await
}

/// The solution with main's other changes in it, as if it was made from `ours`
/// alone, and the files that are in conflict by that.
async fn merged_again(
    own: &StandIn<'_>,
    ours: &Commit,
    now: &Tree,
    clean: &Tree,
) -> Result<(Tree, Vec<PathBuf>), GitError> {
    let who = Author::program();
    let after = async |tree: &Tree| {
        let new = NewCommit {
            tree,
            parents: &[ours],
            message: "Compare\n",
        };
        new.write(own, &who).await
    };
    merged_for_parts(own, &after(now).await?, &after(clean).await?).await
}

/// What main has changed in the files that are in conflict, since the two parted.
async fn since_base(
    own: &StandIn<'_>,
    half: &HalfMerge,
    conflicts: &BTreeSet<PathBuf>,
) -> Result<Vec<Change>, GitError> {
    let Some(base) = parted(own, &half.ours, &half.main).await? else {
        return Ok(Vec::new());
    };
    let changes = differ(own, base.as_str(), half.main.as_str(), &WITH_NAMES);
    let changes = changes.await?.into_iter();
    Ok(changes
        .filter(|change| conflicts.contains(&change.path))
        .collect())
}

struct Lists {
    ours: Listing,
    main: Listing,
    merged: Listing,
    now: Listing,
}

impl Lists {
    /// The files in conflict, but with our side of each: what is left of main
    /// there was in no conflict. `None` for those that we don't have.
    async fn without_conflicts(
        &self,
        own: &StandIn<'_>,
        conflicts: &BTreeSet<PathBuf>,
    ) -> Result<Vec<(PathBuf, Option<Entry>)>, GitError> {
        let paths = conflicts.iter().cloned().collect();
        let ours = self.ours.pick(&paths);
        let main = self.main.pick(&paths);
        let merged = self.merged.pick(&paths);
        let entries = ours.values().chain(merged.values());
        let ids = entries.filter(|entry| entry.is_file());
        let ids = ids.map(|entry| entry.id.clone()).collect();
        let texts = texts(own, ids).await?;
        let mut clean = Vec::new();
        for path in conflicts {
            let (our, both) = (ours.get(path), merged.get(path));
            let text = both.and_then(|both| texts.get(&both.id)?.text());
            let parts = text.map(parts).unwrap_or_default();
            let entry = if has_conflict(&parts) {
                let mut text = with_side(&parts, |hunk| &hunk.ours).join(&b'\n');
                let before = our.and_then(|our| texts.get(&our.id)?.text());
                if before.is_none_or(|before| before.ends_with(b"\n")) {
                    text.push(b'\n');
                }
                let id = saved(own, &text).await?;
                both.map(|both| Entry { id, ..both.clone() })
            } else if let (Some(our), Some(both), true) = (our, both, main.contains_key(path)) {
                let is_file = our.is_file() && both.is_file();
                let kind = our.kind.clone();
                let id = if is_file { &both.id } else { &our.id };
                Some(Entry {
                    kind,
                    id: id.clone(),
                })
            } else if both.is_none() && self.merged.has_no_place_for(path) {
                None
            } else {
                our.cloned()
            };
            clean.push((path.clone(), entry));
        }
        Ok(clean)
    }
}

async fn saved(own: &StandIn<'_>, text: &[u8]) -> Result<String, GitError> {
    let call = own.call(["hash-object", "-w", "--stdin"]);
    let call = call.input(own.list(text)?);
    Ok(one_line(&own.ask(&call).await?))
}

/// The tree with these files in place of those that it has.
async fn with_entries(
    own: &StandIn<'_>,
    tree: &Tree,
    entries: &[(PathBuf, Option<Entry>)],
) -> Result<Tree, GitError> {
    let zeros = "0".repeat(tree.as_str().len());
    let lines = entries.iter().flat_map(|(path, entry)| {
        let (kind, id) = match entry {
            Some(entry) => (entry.kind.as_str(), &entry.id),
            None => (NOTHING, &zeros),
        };
        line_for_index(kind, id, path)
    });
    let lines: Vec<u8> = lines.collect();
    let index = own.name(&uuid::Uuid::new_v4().to_string());
    let read = own.call(["read-tree", tree.as_str()]).long();
    own.ask(&read.with("GIT_INDEX_FILE", &index)).await?;
    let add = own.call(["update-index", "-z", "--index-info"]);
    let add = add.input(own.list(&lines)?).with("GIT_INDEX_FILE", &index);
    own.ask(&add).await?;
    let write = own.call(["write-tree"]).long();
    let id = own.ask(&write.with("GIT_INDEX_FILE", &index)).await?;
    let tree = Tree::parse(&one_line(&id));
    tree.ok_or_else(|| GitError::Failed("it gave no tree".to_string()))
}

async fn texts(own: &StandIn<'_>, ids: BTreeSet<String>) -> Result<Texts, GitError> {
    let ids: Vec<String> = ids.into_iter().collect();
    let read = read_blobs(own, ids.clone(), READ, |_, blob| match blob {
        Blob::Whole(text) if text.contains(&0) => Content::NoText,
        Blob::Whole(text) => Content::Text(text),
        Blob::NotRead(_) => Content::TooBig,
    });
    Ok(ids.into_iter().zip(read.await?).collect())
}
