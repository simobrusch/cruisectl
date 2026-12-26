//! The folders that agents and tests get for their own files. Each step has another one,
//! so that a slow deletion from before never hits it.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use uuid::Uuid;

use super::quiet::is_quiet;
use super::without_stop;
use crate::engine::create::on_disk;
use crate::engine::works::Failure;
use crate::git::delete_folder;
use crate::paths::create_private_dir;

const TEMP: &str = "agent-temp";
/// Between the engine and the step in a name.
const BETWEEN: char = '~';
/// How long each of the two is. A test can make a socket in the folder, and the whole path
/// of one can only have 107 characters.
const NAME: usize = 8;

pub(super) struct Temps {
    root: PathBuf,
    /// This start of the engine. The folders of others belong to nobody any more.
    engine: String,
}

impl Temps {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            root: data_dir.join(TEMP),
            engine: name(),
        }
    }

    /// Where all of them are.
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub async fn create(&self) -> Result<PathBuf, Failure> {
        let root = self.root.clone();
        let name = format!("{}{BETWEEN}{}", self.engine, name());
        let made = on_disk(move || {
            create_private_dir(&root)?;
            // The system shows it at this path to the programs in it.
            let folder = root.canonicalize()?.join(name);
            // Two steps never get the same one.
            DirBuilder::new().mode(0o700).create(&folder)?;
            Ok(folder)
        });
        let made = made.await.map_err(|why| Failure {
            why: without_stop(&why),
            again: true,
        })?;
        made.map_err(|error: io::Error| Failure {
            why: format!("The folder for temporary files can't be used: {error}"),
            again: true,
        })
    }

    /// As many as this. If one can't be made, there is none.
    pub async fn several<const N: usize>(&self) -> Result<[PathBuf; N], Failure> {
        let mut folders = std::array::from_fn(|_| PathBuf::new());
        for at in 0..N {
            match self.create().await {
                Ok(folder) => folders[at] = folder,
                Err(failure) => {
                    self.delete_all(&folders[..at]).await;
                    return Err(failure);
                }
            }
        }
        Ok(folders)
    }

    pub async fn delete_all(&self, folders: &[PathBuf]) {
        for folder in folders {
            self.delete(folder).await;
        }
    }

    /// Deletes the folder of a step that is over.
    pub async fn delete(&self, folder: &Path) {
        if engine_of(folder) != Some(&self.engine) {
            return;
        }
        let folder = folder.to_path_buf();
        note(on_disk(move || delete_if_quiet(&folder)).await);
    }

    /// Deletes what the steps of earlier engines have left, for example after a crash.
    pub async fn delete_old(&self) {
        let (root, engine) = (self.root.clone(), self.engine.clone());
        let deleted = on_disk(move || {
            let Ok(root) = root.canonicalize() else {
                return Ok(());
            };
            for entry in fs::read_dir(&root)? {
                let entry = entry?;
                let folder = root.join(entry.file_name());
                let is_old = engine_of(&folder).is_some_and(|its| its != engine);
                if is_old
                    && entry.file_type()?.is_dir()
                    && let Err(error) = delete_if_quiet(&folder)
                {
                    warn(&error);
                }
            }
            Ok(())
        });
        note(deleted.await);
    }
}

fn name() -> String {
    let mut name = Uuid::new_v4().simple().to_string();
    name.truncate(NAME);
    name
}

/// `None` if it isn't one of ours.
fn engine_of(folder: &Path) -> Option<&str> {
    let (engine, step) = folder.file_name()?.to_str()?.split_once(BETWEEN)?;
    let is_ours = |name: &str| {
        name.len() == NAME
            && name
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    };
    (is_ours(engine) && is_ours(step)).then_some(engine)
}

/// A program that nobody could end can still use it. Then the next start tries again.
fn delete_if_quiet(folder: &Path) -> io::Result<()> {
    if is_quiet(folder)? {
        delete_folder(folder)?;
    }
    Ok(())
}

fn note(deleted: Result<io::Result<()>, String>) {
    match deleted {
        Ok(Ok(())) => {}
        Ok(Err(error)) => warn(&error),
        Err(why) => tracing::warn!("still deleting temporary files of agents: {why}"),
    }
}

fn warn(error: &io::Error) {
    tracing::warn!(
        "could not delete the temporary files of a step: {}",
        error.kind()
    );
}
