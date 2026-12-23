//! Looks at the files of a work folder without following a single link.
//!
//! An agent can change them at the same time. So each folder is opened from the
//! one above it, and never by a path that could lead elsewhere by now.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use jiff::Timestamp;
use rustix::fs::{
    AtFlags, CWD, Dir, FileType, Mode, OFlags, Stat, chmodat, fchmod, openat, renameat, statat,
    unlinkat,
};
use rustix::io::Errno;
use uuid::Uuid;

/// Far deeper than any real folder, and fewer than the files one may open.
const DEEPEST: usize = 200;

/// Git itself can't use longer paths.
const LONGEST: usize = 3000;

/// Folders that a walk didn't go into.
#[derive(Debug, Default)]
pub(super) struct Unseen {
    /// The user has no right to read them.
    pub closed: Vec<PathBuf>,
    pub too_deep: Vec<PathBuf>,
}

type Visit<'a> = &'a mut dyn FnMut(&Path, &[(OsString, FileType)]) -> bool;

/// An open folder.
pub(super) struct Place(OwnedFd);

/// One entry, relative to where the walk began.
pub(super) struct Entry {
    pub path: PathBuf,
    pub is_folder: bool,
    /// Neither a link nor something else.
    pub is_file: bool,
    pub is_link: bool,
    /// When it was last changed in any way. Unlike the usual time, nobody can
    /// set this one.
    pub changed: Option<Timestamp>,
}

impl Place {
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::enter(CWD, path.as_os_str())
    }

    fn enter(from: impl std::os::fd::AsFd, name: &OsStr) -> io::Result<Self> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        Ok(Self(openat(from, name, flags, Mode::empty())?))
    }

    /// The folder at this path below. A link on the way is an error.
    pub fn below(&self, path: &Path) -> io::Result<Self> {
        let mut place = Self(self.0.try_clone()?);
        for part in path.components() {
            let Component::Normal(name) = part else {
                return Err(io::ErrorKind::InvalidInput.into());
            };
            place = Self::enter(&place.0, name)?;
        }
        Ok(place)
    }

    fn look_at(&self, name: &OsStr) -> io::Result<Stat> {
        Ok(statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)?)
    }

    pub fn entry(&self, path: &Path) -> io::Result<Entry> {
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let folder = self.below(path.parent().unwrap_or(Path::new("")))?;
        Ok(entry(path.to_path_buf(), &folder.look_at(name)?))
    }

    /// Whether something is there. If that can't be found out, it counts.
    pub fn has(&self, path: &Path) -> bool {
        let is_missing = |error: &io::Error| {
            let kinds = [io::ErrorKind::NotFound, io::ErrorKind::NotADirectory];
            kinds.contains(&error.kind())
        };
        !matches!(self.entry(path), Err(error) if is_missing(&error))
    }

    pub fn names(&self) -> io::Result<Vec<OsString>> {
        let mut names = Vec::new();
        for entry in Dir::read_from(&self.0)? {
            let entry = entry?;
            let name = OsStr::from_bytes(entry.file_name().to_bytes());
            if name != "." && name != ".." {
                names.push(name.to_os_string());
            }
        }
        Ok(names)
    }

    /// Names with their kinds, which most systems tell without a look at each.
    fn kinds(&self) -> io::Result<Vec<(OsString, FileType)>> {
        let mut kinds = Vec::new();
        for entry in Dir::read_from(&self.0)? {
            let entry = entry?;
            let name = OsStr::from_bytes(entry.file_name().to_bytes());
            if name == "." || name == ".." {
                continue;
            }
            let kind = match entry.file_type() {
                FileType::Unknown => FileType::from_raw_mode(self.look_at(name)?.st_mode),
                kind => kind,
            };
            kinds.push((name.to_os_string(), kind));
        }
        Ok(kinds)
    }

    /// Shows each folder with what is in it, this one first with an empty path.
    /// `visit` says whether to go on below. Much faster than `walk`. An agent
    /// may be at work, so a folder that is gone again is no error.
    pub fn walk_folders(&self, visit: Visit<'_>) -> io::Result<Unseen> {
        let mut unseen = Unseen::default();
        self.folders_from(Path::new(""), &self.kinds()?, &mut unseen, visit)?;
        Ok(unseen)
    }

    fn folders_from(
        &self,
        path: &Path,
        kinds: &[(OsString, FileType)],
        unseen: &mut Unseen,
        visit: Visit<'_>,
    ) -> io::Result<()> {
        if !visit(path, kinds) {
            return Ok(());
        }
        for (name, _) in kinds.iter().filter(|(_, kind)| kind.is_dir()) {
            let path = path.join(name);
            if is_too_deep(&path) {
                unseen.too_deep.push(path);
                continue;
            }
            let folder = Self::enter(&self.0, name);
            match folder.and_then(|folder| Ok((folder.kinds()?, folder))) {
                Ok((kinds, folder)) => folder.folders_from(&path, &kinds, unseen, visit)?,
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    unseen.closed.push(path);
                }
                Err(error) if is_gone(&error) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Shows everything below, each folder before what is in it, but nothing in
    /// folders that are too deep.
    pub fn walk(&self, visit: &mut dyn FnMut(&Entry)) -> io::Result<()> {
        self.walk_from(Path::new(""), visit)
    }

    fn walk_from(&self, path: &Path, visit: &mut dyn FnMut(&Entry)) -> io::Result<()> {
        for name in self.names()? {
            let entry = entry(path.join(&name), &self.look_at(&name)?);
            visit(&entry);
            if entry.is_folder && !is_too_deep(&entry.path) {
                Self::enter(&self.0, &name)?.walk_from(&entry.path, visit)?;
            }
        }
        Ok(())
    }

    /// Deletes all that is in here. What is too deep moves up to `root` first,
    /// since only so many folders can be open.
    fn empty(&self, root: &Self, depth: usize) -> io::Result<()> {
        for (name, kind) in self.kinds()? {
            if !kind.is_dir() {
                unlinkat(&self.0, &name, AtFlags::empty())?;
                continue;
            }
            let folder = self.open_up(&name)?;
            if depth >= DEEPEST {
                renameat(&self.0, &name, &root.0, Uuid::new_v4().to_string())?;
                continue;
            }
            folder.empty(root, depth + 1)?;
            unlinkat(&self.0, &name, AtFlags::REMOVEDIR)?;
        }
        Ok(())
    }

    /// Some tools take away the right to change their folders.
    fn open_up(&self, name: &OsStr) -> io::Result<Self> {
        let folder = match Self::enter(&self.0, name) {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                chmodat(&self.0, name, Mode::RWXU, AtFlags::empty())?;
                Self::enter(&self.0, name)?
            }
            folder => folder?,
        };
        fchmod(&folder.0, Mode::RWXU)?;
        Ok(folder)
    }
}

fn is_too_deep(path: &Path) -> bool {
    path.as_os_str().len() > LONGEST || path.components().count() > DEEPEST
}

/// Also if something else, such as a link, is there by now.
fn is_gone(error: &io::Error) -> bool {
    let kinds = [io::ErrorKind::NotFound, io::ErrorKind::NotADirectory];
    kinds.contains(&error.kind()) || error.raw_os_error() == Some(Errno::LOOP.raw_os_error())
}

fn entry(path: PathBuf, metadata: &Stat) -> Entry {
    let part = i32::try_from(metadata.st_ctime_nsec).unwrap_or(0);
    Entry {
        path,
        is_folder: FileType::from_raw_mode(metadata.st_mode).is_dir(),
        is_file: FileType::from_raw_mode(metadata.st_mode).is_file(),
        is_link: FileType::from_raw_mode(metadata.st_mode).is_symlink(),
        changed: Timestamp::new(metadata.st_ctime, part).ok(),
    }
}

/// Deletes a folder and nothing that its links lead to.
pub(super) fn delete(folder: &Path) -> io::Result<()> {
    let place = match Place::open(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        place => place?,
    };
    fchmod(&place.0, Mode::RWXU)?;
    // Folders that came from far below are there after the first round.
    while !place.kinds()?.is_empty() {
        place.empty(&place, 0)?;
    }
    fs::remove_dir(folder)
}
