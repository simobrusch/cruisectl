//! Profile names, folders and the socket path.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use directories::ProjectDirs;

/// A socket path may not be much longer than this on Linux and macOS.
const SOCKET_LIMIT: usize = 100;
const DEMO: &str = "demo";

/// Keeps the settings, logins and data of one company apart from another's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    #[error("{0:?} is not a valid profile name. Use 1 to 32 of a-z, 0-9 and -.")]
    Name(String),
    #[error("\"demo\" is reserved. To see sample data, run: cruisectl --demo")]
    Reserved,
    #[error("Could not find your home folder. Set HOME and try again.")]
    NoHome,
}

/// Only happens if even the temp folder has a long path.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "The path of the engine's socket is too long: {}. Set XDG_RUNTIME_DIR to a shorter folder.",
    .0.display()
)]
pub struct SocketTooLong(PathBuf);

impl Profile {
    pub fn parse(name: &str) -> Result<Self, PathError> {
        let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if name.is_empty() || name.len() > 32 || !name.chars().all(allowed) {
            return Err(PathError::Name(name.to_string()));
        }
        if name == DEMO {
            return Err(PathError::Reserved);
        }
        Ok(Self(name.to_string()))
    }

    /// The profile of demo mode, which no other profile can be named after.
    pub fn demo() -> Self {
        Self(DEMO.to_string())
    }

    pub fn name(&self) -> &str {
        &self.0
    }

    /// What a command needs to be about this profile, with a space in front.
    pub fn flags(&self) -> String {
        if *self == Self::default() {
            return String::new();
        }
        // Its name is reserved, so no command takes it.
        if *self == Self::demo() {
            return " --demo".into();
        }
        format!(" --profile {}", self.0)
    }
}

impl Default for Profile {
    fn default() -> Self {
        Self("default".to_string())
    }
}

/// The folders that all profiles live in.
#[derive(Debug, Clone)]
pub struct Folders {
    pub config: PathBuf,
    pub data: PathBuf,
    /// Only some systems, such as Linux, have a folder for sockets.
    pub runtime: Option<PathBuf>,
    pub temp: PathBuf,
}

impl Folders {
    fn of_this_user() -> Result<Self, PathError> {
        let dirs = ProjectDirs::from("", "", "cruisectl");
        Self::from_dirs(dirs, std::env::temp_dir())
    }

    /// Settings and data never go to a temp folder instead of the home folder:
    /// another user of this computer could put settings there.
    fn from_dirs(dirs: Option<ProjectDirs>, temp: PathBuf) -> Result<Self, PathError> {
        let dirs = dirs.ok_or(PathError::NoHome)?;
        Ok(Self {
            config: dirs.config_dir().to_path_buf(),
            data: dirs.data_dir().to_path_buf(),
            runtime: dirs.runtime_dir().map(Path::to_path_buf),
            temp,
        })
    }
}

/// Where the files of one profile are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub profile: Profile,
    pub config_file: PathBuf,
    pub data_dir: PathBuf,
    pub database: PathBuf,
    /// The engine writes one log file per day in here.
    pub log_dir: PathBuf,
    pub runtime_dir: PathBuf,
    /// Where the engine puts its socket if the runtime folder does not work,
    /// which some systems delete at a logout. The best one is first.
    pub spare_socket_dirs: Vec<PathBuf>,
    /// Where an engine started from here would listen. One that already runs
    /// may have been started from another environment: the lock names its socket.
    pub socket: PathBuf,
    /// Next to the database, since it is what the lock protects.
    pub lock: PathBuf,
}

impl Paths {
    pub fn for_profile(profile: &Profile) -> Result<Paths, PathError> {
        let uid = rustix::process::getuid().as_raw();
        Ok(Self::in_folders(&Folders::of_this_user()?, uid, profile))
    }

    pub fn in_folders(folders: &Folders, uid: u32, profile: &Profile) -> Paths {
        let name = profile.name();
        let data_dir = folders.data.join(name);
        let in_data = data_dir.join("run");
        let preferred = match &folders.runtime {
            Some(runtime) => runtime.join("cruisectl").join(name),
            None => in_data.clone(),
        };
        let socket = socket_name(&data_dir);
        let fits = |folder: &PathBuf| folder.join(&socket).as_os_str().len() <= SOCKET_LIMIT;
        let short = |base: &Path| base.join(format!("cruisectl-{uid}")).join(name);
        let (in_temp, last) = (short(&folders.temp), short(Path::new("/tmp")));
        let runtime_dir = [preferred, in_temp.clone()].into_iter().find(fits);
        let runtime_dir = runtime_dir.unwrap_or_else(|| last.clone());
        let mut spare_socket_dirs = vec![in_data, in_temp, last];
        spare_socket_dirs.retain(|folder| fits(folder) && *folder != runtime_dir);
        Paths {
            profile: profile.clone(),
            config_file: folders.config.join(format!("{name}.toml")),
            database: data_dir.join("cruisectl.db"),
            log_dir: data_dir.join("logs"),
            socket: runtime_dir.join(socket),
            lock: data_dir.join("engine.lock"),
            data_dir,
            runtime_dir,
            spare_socket_dirs,
        }
    }

    /// The system refuses longer socket paths with an error nobody understands.
    pub fn check_socket(&self) -> Result<(), SocketTooLong> {
        if self.socket.as_os_str().len() > SOCKET_LIMIT {
            return Err(SocketTooLong(self.socket.clone()));
        }
        Ok(())
    }

    /// Creates the folders for settings, data and logs, readable by this user
    /// only. The engine creates the one for its socket.
    pub fn create_dirs(&self) -> io::Result<()> {
        if let Some(config) = self.config_file.parent() {
            create_private_dir(config)?;
        }
        create_private_dir(&self.data_dir)?;
        create_private_dir(&self.log_dir)
    }

    /// Creates the runtime folder or a spare one.
    pub fn create_socket_dir(&self, folder: &Path) -> io::Result<()> {
        #[cfg(test)]
        refuse_shared(folder);
        // The socket folder may be under a shared temp folder, where another
        // user could have put a link in its place. The data folder is the
        // user's own, and may be a link.
        let parent = folder.parent();
        if let Some(parent) = parent.filter(|parent| *parent != self.data_dir) {
            create_unlinked_dir(parent)?;
        }
        create_unlinked_dir(folder)
    }
}

/// Differs per data folder: two engines with different homes can share a
/// runtime folder, and must not take each other's socket.
fn socket_name(data_dir: &Path) -> String {
    let mut hasher = DefaultHasher::new();
    data_dir.hash(&mut hasher);
    format!("engine-{:016x}.sock", hasher.finish())
}

/// Creates a folder with mode `0700`, or closes it to others if it exists.
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

fn create_unlinked_dir(path: &Path) -> io::Result<()> {
    let mut folder = fs::DirBuilder::new();
    let created = folder.recursive(true).mode(0o700).create(path);
    // The system only says that something exists, not what to do about it.
    if let Ok(there) = fs::symlink_metadata(path)
        && (!there.is_dir() || there.uid() != rustix::process::getuid().as_raw())
    {
        let message = format!(
            "{} is not a folder of yours, so remove it and try again",
            path.display()
        );
        return Err(io::Error::other(message));
    }
    created?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

/// The last folder for a socket belongs to all cruisectls of the user, also to the
/// real one.
#[cfg(test)]
fn refuse_shared(folder: &Path) {
    let above = folder.ancestors().nth(2);
    assert!(
        above != Some(Path::new("/tmp")),
        "A test would use the shared socket folder. Set TMPDIR to a shorter path."
    );
}

/// Commands in messages that depend on the profile.
const COMMANDS: [&str; 3] = [
    "cruisectl setup",
    "cruisectl login jira",
    "cruisectl login github",
];

/// Adds the option of the profile to the commands at the ends of lines. `flags`
/// is empty for the default profile.
pub fn with_profile(message: &str, flags: &str) -> String {
    let lines = message.split('\n').map(|line| {
        let is_command = COMMANDS.iter().any(|command| line.ends_with(command));
        let flags = if is_command { flags } else { "" };
        format!("{line}{flags}")
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests;
