//! Checks the folders that a program in the sandbox gets, before anything is
//! opened to it.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

use super::AgentHome;

/// A path as the caller named it, and where it really is.
struct Place {
    named: PathBuf,
    real: PathBuf,
}

/// All of these are real paths, without links.
pub(super) struct Places {
    /// The home folder of the user, which is hidden.
    pub home: Option<PathBuf>,
    pub folder: PathBuf,
    /// What is shown as `.git` in the folder.
    pub git: Option<PathBuf>,
    pub temp: Option<PathBuf>,
    /// What is shown as an empty folder. None of them is in another one.
    pub covered: Vec<PathBuf>,
    /// What can be read, but not changed.
    pub reads: Vec<PathBuf>,
    pub agent_home: Option<AgentHome>,
}

/// What the caller asks for.
#[derive(Clone, Copy)]
pub(super) struct Wanted<'a> {
    pub home: Option<&'a str>,
    pub folder: &'a Path,
    pub git: Option<&'a Path>,
    pub temp: Option<&'a Path>,
    pub covered: &'a [PathBuf],
    pub reads: &'a [PathBuf],
    pub agent_home: Option<&'a AgentHome>,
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
        let covered = wanted.covered.iter().map(|path| cover(path, &folder));
        let covered = outermost(covered.collect::<Result<_, _>>()?);
        let agent_home = wanted.agent_home.map(|agent| agent.check(&homes, &written));
        let agent_home = agent_home.transpose()?;
        written.extend(agent_home.iter().flat_map(AgentHome::written));
        let mut reads = Vec::new();
        for path in wanted.reads {
            let real = real(path, &homes)?;
            keep_apart(&real, &written)?;
            reads.push(real);
        }
        Ok(Self {
            home,
            folder,
            git,
            temp,
            covered,
            reads,
            agent_home,
        })
    }

    /// Makes the covered folders that are missing. Those above have to be there
    /// before the sandbox is set up.
    pub fn make_covered(&self) -> io::Result<()> {
        self.covered.iter().try_for_each(fs::create_dir_all)
    }

    /// All folders between the work folder and the covered ones, each before
    /// those that are in it.
    pub fn above_covered(&self) -> BTreeSet<&Path> {
        let is_inside = |path: &&Path| *path != self.folder;
        let above = |path| Path::ancestors(path).skip(1).take_while(is_inside);
        self.covered.iter().flat_map(|path| above(path)).collect()
    }
}

/// The others are hidden with them, and there would be no place to cover.
fn outermost(mut paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.sort();
    paths.dedup_by(|inner, outer| inner.starts_with(outer));
    paths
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

/// A place in the folder that nothing leads away from.
fn cover(path: &Path, folder: &Path) -> Result<PathBuf, String> {
    let path = plain(path)?;
    let name = path.display();
    let inside = path.strip_prefix(folder);
    let first = inside.ok().and_then(|inside| inside.components().next());
    if first.is_none_or(|first| first.as_os_str() == ".git") {
        return Err(format!("{name} can't be covered."));
    }
    for part in path.ancestors().take_while(|part| *part != folder) {
        match part.symlink_metadata() {
            Ok(data) if data.is_dir() => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Ok(_) => return Err(format!("{} is no folder.", part.display())),
            Err(error) => {
                let part = part.display();
                return Err(format!("{part} can't be read: {}.", error.kind()));
            }
        }
    }
    Ok(path)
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

/// A file or folder that has to be there.
pub(super) fn real(path: &Path, homes: &[PathBuf]) -> Result<PathBuf, String> {
    let place = place(path, homes)?;
    let place = place.ok_or_else(|| format!("{} doesn't exist.", path.display()))?;
    keep_real(&place)?;
    Ok(place.real)
}

pub(super) fn open(path: &Path, homes: &[PathBuf]) -> Result<PathBuf, String> {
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
pub(super) fn keep_plain(login: &Path) -> Result<(), String> {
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
                        "the home of the agent has {path} in it, which is a pipe, socket or device."
                    ));
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(unread(&path, &error)),
            }
        }
    }
    Ok(())
}

pub(super) fn keep_apart(one: &Path, others: &[&PathBuf]) -> Result<(), String> {
    for other in others {
        if one.starts_with(other) || other.starts_with(one) {
            let (one, other) = (one.display(), other.display());
            return Err(format!("{one} and {other} are inside each other."));
        }
    }
    Ok(())
}
