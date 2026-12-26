//! Files that only their owner can read, and that are never there in half.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::Duration;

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

/// Removes what [`replace`] left behind for this file when the program ended
/// halfway. A younger one can be from another window that is writing right now.
pub fn remove_leftovers(file: &Path, age: Duration) {
    let (Some(folder), Some(name)) = (file.parent(), file.file_stem()) else {
        return;
    };
    let is_ours = |other: &str| {
        let id = name.to_str().and_then(|name| other.strip_prefix(name));
        let id = id.and_then(|id| id.strip_prefix('.')?.strip_suffix(".new"));
        id.is_some_and(|id| Uuid::try_parse(id).is_ok())
    };
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let changed = entry.metadata().and_then(|metadata| metadata.modified());
        // One from the future has no age, so it stays.
        let is_old = changed.is_ok_and(|at| at.elapsed().is_ok_and(|elapsed| elapsed >= age));
        if is_old && entry.file_name().to_str().is_some_and(is_ours) {
            // The next start tries again.
            let _ = fs::remove_file(entry.path());
        }
    }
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
    use std::time::SystemTime;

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

    #[test]
    fn only_old_leftovers_of_the_same_file_are_removed() {
        const HOUR: Duration = Duration::from_secs(60 * 60);
        let folder = TempDir::new().expect("temp dir");
        let make = |name: &str, age: Duration| {
            let file = File::create(folder.path().join(name)).expect("create");
            file.set_modified(SystemTime::now() - age).expect("age");
        };
        let id = Uuid::new_v4();
        let stay = [
            "panes.json".to_string(),
            "panes.new".to_string(),
            "panes.mine.new".to_string(),
            format!("panes.{id}.json"),
            format!("others.{id}.new"),
        ];
        for name in &stay {
            make(name, 3 * HOUR);
        }
        make(&format!("panes.{id}.new"), 3 * HOUR);
        let young = format!("panes.{}.new", Uuid::new_v4());
        make(&young, HOUR);

        remove_leftovers(&folder.path().join("panes.json"), 2 * HOUR);

        let left = fs::read_dir(folder.path()).expect("list").flatten();
        let name = |entry: fs::DirEntry| entry.file_name().into_string().expect("text");
        let mut left: Vec<_> = left.map(name).collect();
        left.sort();
        let mut expected = stay.to_vec();
        expected.push(young);
        expected.sort();
        assert_eq!(left, expected);
    }
}
