//! The folder in which the program of an agent keeps its login.
//!
//! All agents of a program share one login, and a program renews it by putting
//! a new file in the place of the old one. A single file in a sandbox can't be
//! replaced like that, so the whole folder is there, and the agent can change
//! it. What must not go from one agent to the next lies on top of it.

use std::fs::File;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use super::places::{keep_apart, keep_plain, open, real};

/// What a program finds in the place of its own home. Nothing of the user's is
/// in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentHome {
    /// With the login. Shown at the same path. A folder with a pipe, socket or
    /// device in it is refused.
    pub folder: PathBuf,
    /// Files and folders of this agent alone, each shown under this name in
    /// the folder.
    pub own: Vec<(&'static str, PathBuf)>,
    /// Folders in it that are shown empty and can't be changed.
    pub empty: Vec<&'static str>,
    /// Files of ours, each shown under this name in the folder. They can't be
    /// changed.
    pub fixed: Vec<(&'static str, PathBuf)>,
    /// What else the program can read, at the same path. Those that don't exist
    /// are left out.
    pub reads: Vec<PathBuf>,
    /// The program gets these whatever they are called. None may be secret.
    pub variables: Vec<(String, String)>,
    /// As long as somebody has it, nobody tidies up the folder.
    pub lock: Option<HomeLock>,
}

/// An open file that is locked.
#[derive(Clone, Debug)]
pub struct HomeLock(Arc<File>);

impl HomeLock {
    pub fn new(file: File) -> Self {
        Self(Arc::new(file))
    }
}

/// Another one of the same file is another lock.
impl PartialEq for HomeLock {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for HomeLock {}

impl AgentHome {
    /// Only a folder with a login.
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            own: Vec::new(),
            empty: Vec::new(),
            fixed: Vec::new(),
            reads: Vec::new(),
            variables: Vec::new(),
            lock: None,
        }
    }

    /// The same with only what is there. `homes` are the home folders of the
    /// user, and `written` is what the agent can change besides.
    pub(super) fn check(&self, homes: &[PathBuf], written: &[&PathBuf]) -> Result<Self, String> {
        let folder = open(&self.folder, homes)?;
        keep_apart(&folder, written)?;
        keep_plain(&folder)?;
        let mut others = written.to_vec();
        others.push(&folder);
        let check = |name: &str, path: &Path| {
            let path = real(path, homes)?;
            keep_apart(&path, &others)?;
            keep_plain(&path)?;
            self.check_place(name, path.is_dir())
        };
        for (name, path) in &self.own {
            // No other agent has these, so another one can still start.
            let help = |why| format!("{why} Only a new conversation helps.");
            check(name, path).map_err(help)?;
        }
        for (name, path) in &self.fixed {
            check(name, path)?;
        }
        for name in &self.empty {
            self.check_place(name, true)?;
        }
        let mut reads = self.reads.clone();
        reads.retain(|path| path.exists());
        for path in &reads {
            let path = path.canonicalize();
            let path = path.map_err(|error| format!("a file can't be read: {}.", error.kind()))?;
            keep_apart(&path, &others)?;
            keep_plain(&path)?;
        }
        Ok(Self {
            reads,
            ..self.clone()
        })
    }

    /// `bwrap` would follow a link in the place where it mounts something.
    fn check_place(&self, name: &str, is_folder: bool) -> Result<(), String> {
        let mut parts = Path::new(name).components();
        let is_name = matches!(
            (parts.next(), parts.next()),
            (Some(Component::Normal(_)), None)
        );
        let place = self.folder.join(name);
        let data = place.symlink_metadata();
        let is_right = data.is_ok_and(|data| {
            let kind = data.file_type();
            if is_folder {
                kind.is_dir()
            } else {
                kind.is_file()
            }
        });
        if is_name && is_right {
            return Ok(());
        }
        Err(format!("nothing can be shown at {}.", place.display()))
    }

    /// All that the agent can change.
    pub(super) fn written(&self) -> impl Iterator<Item = &PathBuf> {
        let own = self.own.iter().map(|(_, path)| path);
        std::iter::once(&self.folder).chain(own)
    }
}
