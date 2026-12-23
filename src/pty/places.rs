//! Checks the folders that a program in the sandbox gets, before anything is
//! opened to it.

use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

/// A path as the caller named it, and where it really is.
pub(super) struct Place {
    pub named: PathBuf,
    pub real: PathBuf,
}

/// All but the logins are real paths, without links.
pub(super) struct Places {
    pub home: Option<PathBuf>,
    pub folder: PathBuf,
    /// What is shown as `.git` in the folder.
    pub git: Option<PathBuf>,
    pub temp: Option<PathBuf>,
    /// What can be read, but not changed.
    pub reads: Vec<PathBuf>,
    pub logins: Vec<Place>,
}

/// What the caller asks for.
#[derive(Clone, Copy)]
pub(super) struct Wanted<'a> {
    pub home: Option<&'a str>,
    pub folder: &'a Path,
    pub git: Option<&'a Path>,
    pub temp: Option<&'a Path>,
    pub reads: &'a [PathBuf],
    pub logins: &'a [PathBuf],
}

impl Places {
    pub fn check(wanted: Wanted<'_>) -> Result<Self, String> {
        let home = wanted.home.map(home).transpose()?;
        // The real one counts as well, also if the program doesn't get it.
        let known = home.iter().cloned().chain(std::env::home_dir());
        let homes = known.flat_map(|home| [home.canonicalize().unwrap_or(home.clone()), home]);
        let homes: Vec<_> = homes.collect();
        let open = |path: &Path| open(path, &homes);
        let folder = open(wanted.folder)?;
        let git = wanted.git.map(open).transpose()?;
        let temp = wanted.temp.map(open).transpose()?;
        let mut written = vec![&folder];
        for one in [&git, &temp].into_iter().flatten() {
            keep_apart(one, &written)?;
            written.push(one);
        }
        check_place_for_git(&folder, git.is_some())?;
        let mut reads = Vec::new();
        for path in wanted.reads {
            let place = place(path, &homes)?;
            let place = place.ok_or_else(|| format!("{} doesn't exist.", path.display()))?;
            keep_real(&place)?;
            keep_apart(&place.real, &written)?;
            reads.push(place.real);
        }
        let mut logins = Vec::new();
        for path in wanted.logins {
            // There is nothing yet before the first login.
            if let Some(place) = place(path, &homes)? {
                keep_apart(&place.named, &written)?;
                keep_apart(&place.real, &written)?;
                keep_plain(&place.real)?;
                logins.push(place);
            }
        }
        Ok(Self {
            home,
            folder,
            git,
            temp,
            reads,
            logins,
        })
    }
}

fn home(path: &str) -> Result<PathBuf, String> {
    let home = plain(Path::new(path))?;
    let system = ["/usr", "/etc", "/dev", "/proc"].map(Path::new);
    if system.iter().any(|folder| folder.starts_with(&home)) {
        return Err(format!("{path} can't be a home folder."));
    }
    Ok(home)
}

/// The Git folder of the user is never shown. The one of the agent lies on top
/// of it, so there has to be a folder.
fn check_place_for_git(folder: &Path, has_own: bool) -> Result<(), String> {
    let data = folder.join(".git").symlink_metadata();
    let folder = folder.display();
    let none = format!("{folder} has no .git folder of its own.");
    match data {
        Ok(data) if has_own => data.is_dir().then_some(()).ok_or(none),
        Ok(_) => Err(format!(
            "{folder} has a .git that the program may not see, and nothing to put in its place."
        )),
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(format!("{folder}/.git can't be read: {}.", error.kind()))
        }
        Err(_) if has_own => Err(none),
        Err(_) => Ok(()),
    }
}

/// A full path without `..`, which could lead anywhere after a link.
fn plain(path: &Path) -> Result<PathBuf, String> {
    let is_plain = |part| matches!(part, Component::RootDir | Component::Normal(_));
    if path.is_absolute() && path.components().all(is_plain) {
        // This also takes out doubled slashes.
        return Ok(path.components().collect());
    }
    Err(format!("{} is not a full path.", path.display()))
}

fn open(path: &Path, homes: &[PathBuf]) -> Result<PathBuf, String> {
    let place = place(path, homes)?;
    let place = place.filter(|place| place.real.is_dir());
    let place = place.ok_or_else(|| format!("the folder {} doesn't exist.", path.display()))?;
    keep_real(&place)?;
    Ok(place.real)
}

/// `None` if there is nothing. This only asks what it is and opens nothing.
fn place(path: &Path, homes: &[PathBuf]) -> Result<Option<Place>, String> {
    let named = plain(path)?;
    let real = match named.canonicalize() {
        Ok(real) => real,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "{} can't be read: {}.",
                path.display(),
                error.kind()
            ));
        }
    };
    for path in [&named, &real] {
        if homes.iter().any(|home| home.starts_with(path)) {
            return Err(format!("{} holds the whole home folder.", path.display()));
        }
    }
    // A socket would be a way to another program, and a pipe could block us.
    if !real.is_dir() && !real.is_file() {
        return Err(format!(
            "{} is neither a file nor a folder.",
            path.display()
        ));
    }
    Ok(Some(Place { named, real }))
}

/// Somebody else may have put a link there, such as an agent in its folder.
fn keep_real(place: &Place) -> Result<(), String> {
    if place.named == place.real {
        return Ok(());
    }
    let (named, real) = (place.named.display(), place.real.display());
    Err(format!("{named} leads through a link to {real}."))
}

/// A pipe or socket can be written to even where files can't, and a device as
/// well. Links are not followed: they lead nowhere in the sandbox.
fn keep_plain(login: &Path) -> Result<(), String> {
    if !login.is_dir() {
        // `place` has looked at it already.
        return Ok(());
    }
    let unread = |path: &Path, error: &io::Error| {
        format!("{} can't be read: {}.", path.display(), error.kind())
    };
    let mut folders = vec![login.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let entries = match folder.read_dir() {
            Ok(entries) => entries,
            // It was removed meanwhile.
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(unread(&folder, &error)),
        };
        for entry in entries {
            let entry = entry.map_err(|error| unread(&folder, &error))?;
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(kind) if kind.is_file() || kind.is_symlink() => {}
                Ok(_) => {
                    let path = path.display();
                    return Err(format!(
                        "the login has {path} in it, which is a pipe, socket or device."
                    ));
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(unread(&path, &error)),
            }
        }
    }
    Ok(())
}

fn keep_apart(one: &Path, others: &[&PathBuf]) -> Result<(), String> {
    for other in others {
        if one.starts_with(other) || other.starts_with(one) {
            let (one, other) = (one.display(), other.display());
            return Err(format!("{one} and {other} are inside each other."));
        }
    }
    Ok(())
}
