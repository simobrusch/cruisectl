//! Changes the files of a work folder from one tree to another, and replaces
//! nothing that nobody has looked at.
//!
//! Git would do it in one command, but replaces files that it ignores without a
//! word, stops at files that have other ends of lines, and leaves a moment in
//! which someone can still write to a file. So Git only writes the new files
//! next to the old ones. Then each old file is moved away, looked at once more,
//! and the new one is put where nothing is any more.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::aside::Aside;
use super::commit::refuse;
use super::differ::{Change, NOTHING, SUBMODULE, differ};
use super::error::GitError;
use super::files::on_disk;
use super::forms::{Looked, Same, Saved, changed_since, check_out, stamps};
use super::refused::Refused;
use super::stand_in::StandIn;
use super::tree::{Files, Tree};
use super::walk::{Place, Stamp};
use super::way::check_way;
use super::work_folder::WorkFolder;

/// What is at a path before or after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Is {
    Nothing,
    /// A file or a link. An old one was looked at, and had this stamp then.
    File(Option<Stamp>),
    Submodule,
}

#[derive(Clone, Debug)]
struct Step {
    path: PathBuf,
    old: Is,
    new: Is,
}

/// All that is ready to be written.
pub(super) struct Put {
    folder: PathBuf,
    aside: Aside,
    steps: Vec<Step>,
    /// Old files that are only like what Git has, by [`Same::Text`]. Their bytes
    /// have to be kept before anything is written.
    pub unlike: Vec<PathBuf>,
}

/// What [`Put::run`] has left in the way.
pub(super) struct Written {
    /// The folders of old submodules, since something is in them.
    pub stay: Vec<PathBuf>,
    /// Where late work is, see [`Aside::rescue`].
    pub rescued: Vec<PathBuf>,
}

impl Put {
    /// Gets everything ready for the files of `new`, and changes none yet.
    /// `files` is what is there now, and `same` how exactly. Those in `stay` are
    /// left alone.
    pub async fn prepare(
        own: &StandIn<'_>,
        folder: &WorkFolder,
        files: &Files,
        new: &Tree,
        stay: &HashSet<PathBuf>,
        same: Same,
    ) -> Result<Self, GitError> {
        let aside = Aside::of(folder);
        aside.tidy().await?;
        let mut changes = differ(own, files.tree.as_str(), new.as_str(), &[]).await?;
        changes.retain(|change| !stay.contains(&change.path));
        let absent = check_way(folder, files, &changes).await?;
        changes.retain(|change| !absent.contains(&change.path));
        // An old file that nobody could rescue would be replaced.
        let left = aside.left().await?;
        let moved = changes.iter().filter(|change| left.contains(&change.path));
        let moved: Vec<PathBuf> = moved.map(|change| aside.name(&change.path)).collect();
        refuse(moved, Refused::InTheWay)?;
        match compare(own, folder, files, new, &changes, &aside, same).await {
            Ok(looked) => Ok(Self {
                folder: folder.path.clone(),
                aside,
                steps: steps(changes, &looked.stamps),
                unlike: looked.unlike,
            }),
            Err(error) => {
                aside.tidy().await?;
                Err(error)
            }
        }
    }

    /// Writes the files, and stops at the first one that someone has written to
    /// since. Then [`Aside::put_back`] helps, and after that a new look at all
    /// files.
    pub async fn run(self, own: &StandIn<'_>) -> Result<Written, GitError> {
        let (folder, aside) = (self.folder, self.aside.clone());
        let places = Arc::new(on_disk(move || Places::open(folder, &aside)).await?);
        let mut stay = Vec::new();
        // First those that go: a folder can take the place of a file, and the
        // other way round.
        let (gone, new): (Vec<_>, Vec<_>) = self
            .steps
            .into_iter()
            .partition(|step| step.new == Is::Nothing);
        for step in gone.into_iter().chain(new) {
            let path = step.path.clone();
            let (places_now, step_now) = (Arc::clone(&places), step.clone());
            on_disk(move || places_now.leave(&step_now)).await?;
            let places = Arc::clone(&places);
            if on_disk(move || places.arrive(&step)).await? {
                stay.push(path);
            }
        }
        let rescued = self.aside.rescue(own).await?;
        self.aside.tidy().await?;
        Ok(Written { stay, rescued })
    }
}

/// Lets Git write the new files, and looks whether the old ones are what Git
/// has.
async fn compare(
    own: &StandIn<'_>,
    folder: &WorkFolder,
    files: &Files,
    new: &Tree,
    changes: &[Change],
    aside: &Aside,
    same: Same,
) -> Result<Looked, GitError> {
    let index = own.name(&uuid::Uuid::new_v4().to_string());
    let read = own.call(["read-tree", new.as_str()]).long();
    own.ask(&read.with("GIT_INDEX_FILE", &index)).await?;
    let written = changes.iter().filter(|change| is_file(&change.kind));
    let written: Vec<PathBuf> = written.map(|change| change.path.clone()).collect();
    check_out(own, &index, &written, &aside.new_files()).await?;
    let old = changes.iter().filter(|change| is_file(&change.old_kind));
    let old = old.map(|change| Saved {
        path: change.path.clone(),
        kind: change.old_kind.clone(),
        id: change.old_id.clone(),
    });
    let raw: HashSet<PathBuf> = files.taken.iter().cloned().collect();
    let forms = aside.forms();
    let looked = stamps(own, folder, &files.index, old.collect(), &raw, &forms, same).await?;
    let touched = looked.stamps.iter().filter(|(_, stamp)| stamp.is_none());
    let mut touched: Vec<PathBuf> = touched.map(|(path, _)| path.clone()).collect();
    touched.sort();
    if touched.is_empty() {
        return Ok(looked);
    }
    if same == Same::Bytes {
        return Err(Refused::Touched(touched).into());
    }
    let changed = changed_since(own, &files.index, &touched).await?;
    Err(if changed.is_empty() {
        // It would be the same the next time.
        Refused::NotAsSaved(touched).into()
    } else {
        Refused::Touched(changed).into()
    })
}

fn is_file(kind: &str) -> bool {
    kind != NOTHING && kind != SUBMODULE
}

fn steps(changes: Vec<Change>, stamps: &HashMap<PathBuf, Option<Stamp>>) -> Vec<Step> {
    let is = |kind: &str, stamp| match kind {
        NOTHING => Is::Nothing,
        SUBMODULE => Is::Submodule,
        _ => Is::File(stamp),
    };
    let steps = changes.into_iter().map(|change| Step {
        old: is(
            &change.old_kind,
            stamps.get(&change.path).copied().flatten(),
        ),
        new: is(&change.kind, None),
        path: change.path,
    });
    steps.collect()
}

fn touched(path: &Path) -> GitError {
    Refused::Touched(vec![path.to_path_buf()]).into()
}

/// The work folder, and the two folders next to it.
struct Places {
    folder: PathBuf,
    here: Place,
    old: Place,
    new: Place,
}

impl Places {
    fn open(folder: PathBuf, aside: &Aside) -> Result<Self, GitError> {
        let open = |path: &Path| {
            let place = fs::create_dir_all(path).and_then(|()| Place::open(path));
            place.map_err(|error| GitError::file(path, &error))
        };
        Ok(Self {
            here: open(&folder)?,
            old: open(&aside.old())?,
            new: open(&aside.new_files())?,
            folder,
        })
    }

    /// Makes room at the path of this step.
    fn leave(&self, step: &Step) -> Result<(), GitError> {
        let path = &step.path;
        match step.old {
            Is::File(stamp) => {
                if self.here.stamp(path).ok() != stamp {
                    return Err(touched(path));
                }
                let taken = self.here.take(path, &self.old);
                taken.map_err(|error| GitError::file(self.folder.join(path), &error))
            }
            Is::Submodule if step.new != Is::Submodule => {
                self.here.drop_empty(path);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Puts what is new at the path of this step, if nobody has written to the
    /// old file until it was moved away. `true` if a submodule stays there.
    fn arrive(&self, step: &Step) -> Result<bool, GitError> {
        let path = &step.path;
        if let Is::File(stamp) = step.old {
            self.check_moved(path, stamp)?;
        }
        if step.new != Is::Nothing {
            return self.enter(step).map(|()| false);
        }
        if step.old == Is::Submodule {
            return Ok(self.here.has(path));
        }
        self.here.drop_empty(path.parent().unwrap_or(Path::new("")));
        Ok(false)
    }

    fn check_moved(&self, path: &Path, stamp: Option<Stamp>) -> Result<(), GitError> {
        if self.old.stamp(path).ok() == stamp {
            return Ok(());
        }
        // Someone was faster. If they have made a new file here already, this
        // one waits for `Aside::rescue`.
        if !self.here.has(path) {
            let back = self.old.take(path, &self.here);
            back.map_err(|error| GitError::file(self.folder.join(path), &error))?;
        }
        Err(touched(path))
    }

    fn enter(&self, step: &Step) -> Result<(), GitError> {
        let path = &step.path;
        let entered = if step.new == Is::Submodule {
            self.here.make(path).map(drop)
        } else {
            self.here.give(path, &self.new)
        };
        entered.map_err(|error| {
            if error.kind() == ErrorKind::AlreadyExists {
                return Refused::InTheWay(vec![path.clone()]).into();
            }
            GitError::file(self.folder.join(path), &error)
        })
    }
}
