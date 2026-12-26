//! The files of a work folder as one commit would have them.
//!
//! The answer comes from the files alone, and from the commit that they are
//! built on. What someone has staged makes no difference, and neither does what
//! Git remembers of the last look at a file. So the same files always have the
//! same [`Tree`], and the one of a commit is that of the files it was made of.

use std::collections::HashSet;
use std::fmt;
use std::path::PathBuf;

use super::blobs::one_line;
use super::converted::converted;
use super::differ::{LINK, SUBMODULE};
use super::error::GitError;
use super::files::on_disk;
use super::forms::{Same, Saved, stamps};
use super::fresh::{Fresh, Known};
use super::half_merge::HalfMerge;
use super::nested::other_repos;
use super::repo::Commit;
use super::seen::{Seen, check_sizes, check_together, look_at};
use super::stand_in::StandIn;
use super::state::{check_idle, on_branch, own_tip};
use super::walk::Place;
use super::work_folder::{WorkFolder, WorkFolders};

/// Git's ID of all files that a commit would have.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tree(String);

impl Tree {
    pub fn parse(id: &str) -> Option<Self> {
        Commit::parse(id).map(|id| Self(id.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Tree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl WorkFolders {
    /// The files that [`WorkFolders::commit_all`] would commit now, also new
    /// ones. The files stay as they are. Commits of the agent are taken over
    /// first, if that is possible, since they say which files Git knows.
    ///
    /// It reads every file that Git knows, so in a very large repo it takes a
    /// while. No agent may be running.
    pub async fn tree(&self, folder: &WorkFolder) -> Result<Tree, GitError> {
        let _lock = self.enter(folder).await?;
        check_idle(&folder.data()).await?;
        Ok(self.look(folder).await?.1.tree)
    }

    /// The caller has the lock, and nothing is half done.
    pub(super) async fn look(&self, folder: &WorkFolder) -> Result<(StandIn<'_>, Files), GitError> {
        self.take_over(folder).await?;
        let own = StandIn::of_folder(&self.store, &folder.path).await?;
        if !on_branch(&own, &folder.branch).await? {
            return Err(GitError::OtherHead);
        }
        let half = self.read_half(&own, folder).await?;
        let files = self.files_now(&own, folder, half.as_ref(), &Purpose::Look);
        let files = files.await?;
        Ok((own, files))
    }

    /// Takes over the commits of the agent, if that is possible.
    pub(super) async fn take_over(&self, folder: &WorkFolder) -> Result<(), GitError> {
        let deadline = self.deadline(folder);
        match self.import_locked(folder, &[], &deadline).await {
            // The commit will be refused for it, but the files are what they are.
            Err(GitError::Staged(_) | GitError::TooBig(_)) => Ok(()),
            imported => imported.map(drop),
        }
    }

    /// During a half merge of main, Git knows the files of main too.
    pub(super) async fn files_now(
        &self,
        own: &StandIn<'_>,
        folder: &WorkFolder,
        half: Option<&HalfMerge>,
        purpose: &Purpose,
    ) -> Result<Files, GitError> {
        let half = half.map(|half| half.tree.to_string());
        let tip = tip_of(own, folder).await?.to_string();
        let bases: Vec<String> = half.into_iter().chain([tip]).collect();
        Files::read(own, folder, &bases, purpose).await
    }
}

pub(super) async fn tip_of(own: &StandIn<'_>, folder: &WorkFolder) -> Result<Commit, GitError> {
    let tip = own_tip(own, &folder.branch).await?;
    tip.ok_or_else(|| GitError::NoCommit(format!("on {}", folder.branch)))
}

pub(super) async fn tree_of(own: &StandIn<'_>, commit: &Commit) -> Result<Tree, GitError> {
    let name = format!("{commit}^{{tree}}");
    let call = own.call(["rev-parse", "--verify", "--quiet", &name]);
    let id = own.answer(&call).await?.text;
    let id = Tree::parse(&one_line(&id));
    id.ok_or_else(|| GitError::NoCommit(commit.to_string()))
}

/// What the files are read for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
    Look,
    /// For a commit, as Git makes it.
    Commit,
    /// To keep them byte for byte. The files at these paths will be replaced or
    /// deleted then, so more is kept than what Git takes as a change.
    Keep(Vec<PathBuf>),
    /// To keep only what is open byte for byte, and to name the files that Git
    /// has in another form.
    KeepOpen,
}

/// All files of a work folder at one moment.
#[derive(Debug)]
pub(super) struct Files {
    pub tree: Tree,
    /// An index of our own with these files. Git can compare it with the folder.
    pub index: PathBuf,
    /// Where the content of new files is, if it is only there for a look.
    pub objects: Option<PathBuf>,
    /// Files that were not in Git before, with their size.
    pub new: Vec<(PathBuf, u64)>,
    /// Those that are new or different.
    pub taken: Vec<PathBuf>,
    /// Files that no commit takes, because they look like a key or a login, or
    /// because Git can't have them. Also the folders of other repos.
    pub left_out: Vec<PathBuf>,
    /// Files that the user told Git not to look at. Some may not be there.
    pub hidden: Vec<PathBuf>,
    /// Submodules that have something in their folder.
    pub submodules: Vec<PathBuf>,
    /// Files that Git knew and that look like a key now, with the ID that they
    /// had before.
    pub private: Vec<(PathBuf, String)>,
    /// Files that are not what Git has saved for them. For a commit, that is
    /// apart from the ends of lines.
    pub converted: Vec<PathBuf>,
}

impl Files {
    async fn read(
        own: &StandIn<'_>,
        folder: &WorkFolder,
        bases: &[String],
        purpose: &Purpose,
    ) -> Result<Self, GitError> {
        let index = Fresh::new(own, *purpose != Purpose::Look)?;
        let known = index.fill(bases).await?;
        let hidden = index.take_marks(&known).await?;
        check_sizes(own, folder, &known).await?;
        let mut changed = index.changed(folder, &known).await?;
        if let Purpose::Keep(paths) = purpose {
            let more = unnoticed(own, folder, &index, &known, &hidden, &changed, paths).await?;
            // Or Git would leave them as they are in the index.
            index.update(&["--force-remove"], &more).await?;
            changed.extend(look_at(folder, more).await?);
        }
        let mut others = index.others().await?;
        others.retain(|path| !known.contains_key(path));
        let new = look_at(folder, others).await?;
        let new = new.into_iter().filter(|(_, seen)| !seen.is_private());
        let new = with_sizes(&new.collect::<Vec<_>>());
        let taken = [with_sizes(&changed), new.clone()].concat();
        check_together(&taken)?;

        let gone = changed.iter().filter(|(_, seen)| *seen == Seen::Gone);
        let gone: Vec<PathBuf> = gone.map(|(path, _)| path.clone()).collect();
        index.update(&["--force-remove"], &gone).await?;
        let taken: Vec<PathBuf> = taken.into_iter().map(|(path, _)| path).collect();
        let how = ["--add", "--replace", "--remove"];
        if matches!(purpose, Purpose::Keep(_) | Purpose::KeepOpen) {
            index.add_as_they_are(&how, &taken).await?;
        } else {
            index.update(&how, &taken).await?;
        }
        // Those that Git refuses are still among them.
        let left_out = index.others().await?;
        let refused: HashSet<&PathBuf> = left_out.iter().collect();
        let new = new.into_iter().filter(|(path, _)| !refused.contains(path));
        let private = changed.iter().filter(|(_, seen)| seen.is_private());
        let private = private.filter_map(|(path, _)| {
            let (_, id) = known.get(path)?;
            Some((path.clone(), id.clone()))
        });
        let converted = match purpose {
            Purpose::Commit => converted(own, folder, &index, &taken).await?,
            Purpose::KeepOpen => {
                other_forms(own, folder, &index, &known, &hidden, &changed).await?
            }
            Purpose::Look | Purpose::Keep(_) => Vec::new(),
        };
        let (submodules, repos) = repos_inside(folder, &known).await?;
        Ok(Self {
            tree: index.tree().await?,
            new: new.collect(),
            private: private.collect(),
            submodules,
            taken,
            converted,
            left_out: sorted([left_out, repos].concat()),
            hidden,
            index: index.file,
            objects: index.objects,
        })
    }
}

/// Those of `paths` that Git takes as unchanged, although a part of their text
/// is neither in Git nor made by Git.
async fn unnoticed(
    own: &StandIn<'_>,
    folder: &WorkFolder,
    index: &Fresh<'_>,
    known: &Known,
    hidden: &[PathBuf],
    changed: &[(PathBuf, Seen)],
    paths: &[PathBuf],
) -> Result<Vec<PathBuf>, GitError> {
    let changed = changed.iter().map(|(path, _)| path);
    let others: HashSet<&PathBuf> = changed.chain(hidden).collect();
    let files = paths.iter().filter(|path| !others.contains(path));
    let files = files.filter_map(|path| {
        let (kind, id) = known.get(path).filter(|(kind, _)| kind != SUBMODULE)?;
        Some(Saved {
            path: path.clone(),
            kind: kind.clone(),
            id: id.clone(),
        })
    });
    let aside = own.name(&uuid::Uuid::new_v4().to_string());
    let none = HashSet::new();
    let (index, files) = (&index.file, files.collect());
    let looked = stamps(own, folder, index, files, &none, &aside, Same::Bytes).await?;
    let found = looked
        .stamps
        .into_iter()
        .filter(|(_, stamp)| stamp.is_none());
    Ok(sorted(found.map(|(path, _)| path).collect()))
}

/// All files that Git takes as unchanged and has in another form.
async fn other_forms(
    own: &StandIn<'_>,
    folder: &WorkFolder,
    index: &Fresh<'_>,
    known: &Known,
    hidden: &[PathBuf],
    changed: &[(PathBuf, Seen)],
) -> Result<Vec<PathBuf>, GitError> {
    let others: HashSet<&PathBuf> = changed.iter().map(|(path, _)| path).chain(hidden).collect();
    let files = known
        .iter()
        .filter(|(path, (kind, _))| !others.contains(path) && kind != SUBMODULE && kind != LINK);
    let files: Vec<PathBuf> = files.map(|(path, _)| path.clone()).collect();
    // Most files are as in Git, and these need no closer look.
    let ids = index.raw_ids(folder, &files).await?;
    let other = files.into_iter().zip(ids);
    let other = other.filter(|(path, id)| known[path].1 != *id);
    let other: Vec<PathBuf> = other.map(|(path, _)| path).collect();
    unnoticed(own, folder, index, known, hidden, changed, &other).await
}

pub(super) fn sorted(mut paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.sort();
    paths.dedup();
    paths
}

/// The submodules with something in their folder, and the folders of all other
/// repos.
async fn repos_inside(
    folder: &WorkFolder,
    known: &Known,
) -> Result<(Vec<PathBuf>, Vec<PathBuf>), GitError> {
    let modules = known.iter().filter(|(_, (kind, _))| kind == SUBMODULE);
    let mut modules: Vec<PathBuf> = modules.map(|(path, _)| path.clone()).collect();
    modules.sort();
    let root = folder.path.clone();
    on_disk(move || {
        let failed = |error| GitError::file(&root, &error);
        let place = Place::open(&root).map_err(failed)?;
        let others = other_repos(&root, &place, &modules).map_err(failed)?;
        modules.retain(|path| {
            let names = place.below(path).and_then(|folder| folder.names());
            match names {
                Ok(names) => !names.is_empty(),
                // Nobody can tell, if it is there.
                Err(_) => place.has(path),
            }
        });
        Ok((modules, others))
    })
    .await
}

/// Those of them that are files.
fn with_sizes(files: &[(PathBuf, Seen)]) -> Vec<(PathBuf, u64)> {
    let sizes = files.iter().filter_map(|(path, seen)| {
        let size = seen.size()?;
        Some((path.clone(), size))
    });
    sizes.collect()
}
