//! Files that only their owner can read, and that are never there in half.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use uuid::Uuid;

/// Whether there is surely no such file.
pub fn is_missing(file: &Path) -> bool {
    matches!(file.symlink_metadata(), Err(error) if error.kind() == ErrorKind::NotFound)
}

/// Fails if there is one already.
pub fn create(file: &Path, text: impl AsRef<[u8]>) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    let created = options.open(file)?;
    if let Err(error) = write(created, text.as_ref()) {
        // Half a file helps nobody, and the first error says more.
        let _ = fs::remove_file(file);
        return Err(error);
    }
    save_folder(file);
    Ok(())
}

/// Puts a new file in the place of the old one, if there is one.
pub fn replace(file: &Path, text: impl AsRef<[u8]>) -> io::Result<()> {
    let new = file.with_extension(format!("{}.new", Uuid::new_v4()));
    create(&new, text)?;
    if let Err(error) = fs::rename(&new, file) {
        let _ = fs::remove_file(&new);
        return Err(error);
    }
    save_folder(file);
    Ok(())
}

fn write(mut file: File, text: &[u8]) -> io::Result<()> {
    // The umask may have taken away the owner's rights too.
    file.set_permissions(Permissions::from_mode(0o600))?;
    file.write_all(text)?;
    file.sync_all()
}

/// Only then does the name of the file surely survive a power cut. The file is
/// there in any case, so it's no failure if this doesn't work.
fn save_folder(file: &Path) {
    let folder = file.parent().unwrap_or(Path::new("/"));
    if let Err(error) = File::open(folder).and_then(|folder| folder.sync_all()) {
        tracing::warn!("could not save the folder of a file: {}", error.kind());
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    /// Files can be made in such a folder, but nobody can open it to save it.
    #[test]
    fn a_folder_that_cannot_be_saved_is_no_failure() {
        let folder = TempDir::new().expect("temp dir");
        let file = folder.path().join("a.toml");
        let set = |mode| {
            let mode = Permissions::from_mode(mode);
            fs::set_permissions(folder.path(), mode).expect("chmod");
        };
        set(0o300);

        let created = create(&file, "one");
        let replaced = replace(&file, "two");

        set(0o700);
        created.expect("should create");
        replaced.expect("should replace");
        assert_eq!(fs::read_to_string(&file).expect("read"), "two");
        assert_eq!(fs::read_dir(folder.path()).expect("list").count(), 1);
    }
}
