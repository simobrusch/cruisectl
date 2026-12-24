//! The files that were moved out of the way while others were written.
//!
//! Someone can still have one open and write to it. So one is deleted only here,
//! and only if Git has its bytes, or writes the same ones by itself.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, ErrorKind, Read};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use uuid::Uuid;

use super::blobs::sizes_of;
use super::error::GitError;
use super::files::on_disk;
use super::forms::is_as_written;
use super::fresh::raw_ids;
use super::stand_in::StandIn;
use super::walk::{Place, Stamp, delete};
use super::work_folder::WorkFolder;

/// In the Git folder, so that a file can move there and back in one step.
const ASIDE: &str = "cruisectl-files";
/// No file is written to so often while it is replaced.
const MOST_NAMES: usize = 100;
/// Before the number at the end of the name of a rescued file.
const ENDING: &str = ".cruisectl-";

/// Three folders: the old files, the new ones that wait, and the old ones as Git
/// writes them.
#[derive(Clone, Debug)]
pub(super) struct Aside {
    folder: PathBuf,
    aside: PathBuf,
}

/// An old file that is not as Git writes it.
struct Open {
    path: PathBuf,
    stamp: Stamp,
    /// A file with its bytes. `None` if nobody can read them.
    bytes: Option<PathBuf>,
}

impl Aside {
    pub fn of(folder: &WorkFolder) -> Self {
        Self {
            folder: folder.path.clone(),
            aside: folder.data().join(ASIDE),
        }
    }

    pub fn old(&self) -> PathBuf {
        self.aside.join("old")
    }

    pub fn new_files(&self) -> PathBuf {
        self.aside.join("new")
    }

    pub fn forms(&self) -> PathBuf {
        self.aside.join("forms")
    }

    /// Where an old file is, seen from the work folder.
    pub fn name(&self, path: &Path) -> PathBuf {
        let old = self.old();
        old.strip_prefix(&self.folder).unwrap_or(&old).join(path)
    }

    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Self) -> io::Result<T> + Send + 'static,
    ) -> Result<T, GitError> {
        let aside = self.clone();
        on_disk(move || work(&aside).map_err(|error| GitError::file(&aside.aside, &error))).await
    }

    /// The old files that are still here.
    pub async fn left(&self) -> Result<HashSet<PathBuf>, GitError> {
        self.run(|aside| Ok(aside.old_files()?.into_iter().collect()))
            .await
    }

    /// Deletes everything but old files.
    pub async fn tidy(&self) -> Result<(), GitError> {
        self.run(|aside| {
            if aside.old_files()?.is_empty() {
                return delete(&aside.aside);
            }
            delete(&aside.new_files()).and_then(|()| delete(&aside.forms()))
        })
        .await
    }

    /// Puts old files back where nothing is by now, either all of them or those
    /// in `wanted`. They stay here too, until [`Aside::rescue`].
    pub async fn put_back(&self, wanted: Option<HashSet<PathBuf>>) -> Result<(), GitError> {
        self.run(move |aside| {
            let files = aside.old_files()?;
            let is_wanted = |path: &PathBuf| wanted.as_ref().is_none_or(|all| all.contains(path));
            for path in files.iter().filter(|path| is_wanted(path)) {
                let (here, old) = aside.open()?;
                if here.has(path) {
                    continue;
                }
                match here.give(path, &old) {
                    // A file is where its folder was.
                    Err(error) if error.kind() == ErrorKind::NotADirectory => {}
                    given => given?,
                }
            }
            Ok(())
        })
        .await
    }

    /// Empties the folder of the old files. One that has work in it that Git
    /// doesn't have goes next to the file in the work folder, under a free name.
    ///
    /// Returns where these are, seen from the work folder. One that couldn't be
    /// put there stays here.
    pub async fn rescue(&self, own: &StandIn<'_>) -> Result<Vec<PathBuf>, GitError> {
        let links = own.name(&Uuid::new_v4().to_string());
        let open = self.run(move |aside| aside.drop_written(&links)).await?;
        if open.is_empty() {
            return Ok(Vec::new());
        }
        let bytes: Vec<PathBuf> = open.iter().filter_map(|file| file.bytes.clone()).collect();
        let ids = raw_ids(own, &bytes).await?;
        let sizes = sizes_of(own, &ids).await?;
        let known = bytes.into_iter().zip(sizes);
        let known = known.filter_map(|(file, size)| size.map(|_| file));
        let known: HashSet<PathBuf> = known.collect();
        self.run(move |aside| aside.settle(open, &known)).await
    }

    fn old_files(&self) -> io::Result<Vec<PathBuf>> {
        let place = match Place::open(&self.old()) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            place => place?,
        };
        let mut files = Vec::new();
        place.walk(&mut |entry| {
            if !entry.is_folder {
                files.push(entry.path.clone());
            }
        })?;
        files.sort();
        Ok(files)
    }

    fn open(&self) -> io::Result<(Place, Place)> {
        Ok((Place::open(&self.folder)?, Place::open(&self.old())?))
    }

    /// Deletes the old files that Git can write again, and those that are in the
    /// work folder too. `links` is a free name for a folder.
    fn drop_written(&self, links: &Path) -> io::Result<Vec<Open>> {
        let files = self.old_files()?;
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let (here, old) = self.open()?;
        let forms = Place::open(&self.forms()).ok();
        fs::create_dir_all(links)?;
        let mut open = Vec::new();
        for path in files {
            let stamp = old.stamp(&path)?;
            let is_here = here.stamp(&path).is_ok_and(|here| here == stamp);
            let is_written = || {
                let forms = forms.as_ref();
                forms.is_some_and(|forms| is_as_written(&old, forms, &path))
            };
            if (is_here || is_written()) && drop_old(&old, &path, stamp) {
                continue;
            }
            open.push(Open {
                bytes: self.bytes_of(&old, &path, links),
                path,
                stamp,
            });
        }
        Ok(open)
    }

    /// Git would follow a link, so where it leads to gets a file of its own.
    fn bytes_of(&self, old: &Place, path: &Path, links: &Path) -> Option<PathBuf> {
        let entry = old.entry(path).ok()?;
        if !entry.is_file && !entry.is_link {
            return None;
        }
        let mut content = old.content(path).ok()?;
        if entry.is_file {
            return Some(self.old().join(path));
        }
        let (mut target, file) = (Vec::new(), links.join(Uuid::new_v4().to_string()));
        content.read_to_end(&mut target).ok()?;
        fs::write(&file, target).ok()?;
        Some(file)
    }

    /// `known` are the files whose bytes Git has.
    fn settle(&self, open: Vec<Open>, known: &HashSet<PathBuf>) -> io::Result<Vec<PathBuf>> {
        let (here, old) = self.open()?;
        let mut rescued = Vec::new();
        for file in open {
            let is_known = file.bytes.is_some_and(|bytes| known.contains(&bytes));
            if is_known && drop_old(&old, &file.path, file.stamp) {
                continue;
            }
            rescued.push(match put_next_to(&here, &old, &file.path) {
                Some(name) => {
                    old.drop_file(&file.path)?;
                    name
                }
                None => self.name(&file.path),
            });
        }
        Ok(rescued)
    }
}

/// Whether the file is named as [`Aside::rescue`] does it. Whoever named it so:
/// after a crash, nothing else tells that nobody has seen the file.
pub(super) fn is_rescued(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default();
    original(name) != name
}

/// The name that a rescued file had before. It can have been rescued more than
/// once.
pub(super) fn original(name: &OsStr) -> &OsStr {
    let mut left = name.as_bytes();
    loop {
        let digits = left.iter().rev().take_while(|byte| byte.is_ascii_digit());
        let (start, number) = left.split_at(left.len() - digits.count());
        match start.strip_suffix(ENDING.as_bytes()) {
            Some(before) if !number.is_empty() && !before.is_empty() => left = before,
            _ => return OsStr::from_bytes(left),
        }
    }
}

/// `false` if someone has written to it since it had this stamp.
fn drop_old(old: &Place, path: &Path, stamp: Stamp) -> bool {
    old.stamp(path).is_ok_and(|now| now == stamp) && old.drop_file(path).is_ok()
}

/// Returns the name that the file has now, or `None` if there is no place.
fn put_next_to(here: &Place, old: &Place, path: &Path) -> Option<PathBuf> {
    let (name, stamp) = (path.file_name()?, old.stamp(path).ok()?);
    for number in 1..=MOST_NAMES {
        let end = format!("{ENDING}{number}");
        let name = [name.as_bytes(), end.as_bytes()].concat();
        let free = path.with_file_name(OsStr::from_bytes(&name));
        // It got there right before a crash.
        if here.stamp(&free).is_ok_and(|here| here == stamp) {
            return Some(free);
        }
        match here.give_as(&free, old, path) {
            Ok(()) => return Some(free),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
    }
    None
}
