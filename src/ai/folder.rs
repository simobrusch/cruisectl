//! The private folders of a run.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tempfile::TempDir;

use super::RunFile;
use crate::paths::create_private_dir;

const PREFIX: &str = "run-";
/// No run takes this long, so its folder was left behind.
const OLD: Duration = Duration::from_secs(24 * 60 * 60);

/// Everything that belongs to one run, and goes when it ends.
pub(super) struct RunFolder {
    folder: TempDir,
    traces: Vec<PathBuf>,
    /// Keeps other runs away from the traces until they are gone.
    lock: Option<File>,
}

impl RunFolder {
    /// `traces` are files outside of the folder in which the program keeps what
    /// it was told. They go as well.
    pub fn create(parent: &Path, traces: Vec<PathBuf>, lock: Option<File>) -> io::Result<Self> {
        create_private_dir(parent)?;
        remove_old(parent)?;
        remove(&traces)?;
        let folder = tempfile::Builder::new()
            .prefix(PREFIX)
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in(parent)?;
        create_private_dir(&folder.path().join("work"))?;
        Ok(Self {
            folder,
            traces,
            lock,
        })
    }

    pub fn path(&self) -> &Path {
        self.folder.path()
    }

    /// Puts something beside the folder where the program starts.
    pub fn add(&self, name: &str, file: &RunFile) -> io::Result<PathBuf> {
        let path = self.path().join(name);
        match file {
            RunFile::New => {}
            RunFile::EmptyFolder => create_private_dir(&path)?,
            RunFile::Text(text) => {
                let options = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&path);
                options?.write_all(text.as_bytes())?;
            }
        }
        Ok(path)
    }

    /// Where the program starts. It is empty.
    pub fn work(&self) -> PathBuf {
        self.path().join("work")
    }

    /// Where the program writes its number for the guard.
    pub fn pid_file(&self) -> PathBuf {
        self.path().join("pid")
    }

    pub fn traces(&self) -> &[PathBuf] {
        &self.traces
    }

    /// Another handle of the same lock, which holds until all are closed.
    pub fn lock(&self) -> io::Result<Option<File>> {
        self.lock.as_ref().map(File::try_clone).transpose()
    }

    pub fn close(self) {
        let traces = remove(&self.traces);
        if let Err(error) = self.folder.close().and(traces) {
            tracing::warn!("could not remove the files of an AI run: {}", error.kind());
        }
    }
}

fn remove(paths: &[PathBuf]) -> io::Result<()> {
    paths.iter().try_for_each(|path| {
        let result = match fs::symlink_metadata(path) {
            Ok(data) if data.is_dir() => fs::remove_dir_all(path),
            Ok(_) => fs::remove_file(path),
            Err(error) => Err(error),
        };
        result.or_else(|error| match error.kind() {
            io::ErrorKind::NotFound => Ok(()),
            _ => Err(error),
        })
    })
}

/// Removes what a computer that lost its power left behind. A link is never
/// followed, and nothing of others is touched.
fn remove_old(parent: &Path) -> io::Result<()> {
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let is_run = entry.file_name().to_string_lossy().starts_with(PREFIX);
        // This doesn't follow a link either.
        if is_run && entry.metadata().is_ok_and(|data| is_old(&data)) {
            fs::remove_dir_all(entry.path()).unwrap_or_else(|error| {
                tracing::warn!("could not remove an old AI folder: {}", error.kind());
            });
        }
    }
    Ok(())
}

fn is_old(data: &fs::Metadata) -> bool {
    let age = data.modified().ok().and_then(|time| time.elapsed().ok());
    let is_ours = data.uid() == rustix::process::getuid().as_raw();
    data.is_dir() && is_ours && age.is_some_and(|age| age > OLD)
}
