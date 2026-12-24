//! All files of a commit or tree, with their kinds and IDs.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::differ::{LINK, SUBMODULE};
use super::error::GitError;
use super::stand_in::StandIn;

/// A file as Git has it: its kind, such as `100755` for a program, and the ID of its
/// content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: String,
    pub id: String,
}

impl Entry {
    /// No link and no submodule.
    pub(super) fn is_file(&self) -> bool {
        ![LINK, SUBMODULE].contains(&self.kind.as_str())
    }
}

/// As Git gives it. There can be very many, and only a few of them are needed.
#[derive(Default)]
pub(super) struct Listing(Vec<u8>);

impl Listing {
    pub async fn read(own: &StandIn<'_>, tree: &str) -> Result<Self, GitError> {
        let call = own.call(["ls-tree", "-r", "-z", "--full-tree", tree]);
        Ok(Self(own.ask(&call.long()).await?))
    }

    pub fn pick(&self, wanted: &HashSet<PathBuf>) -> HashMap<PathBuf, Entry> {
        let files = self.files();
        let files = files.filter(|(path, _)| wanted.contains(*path));
        let files = files.filter_map(|(path, facts)| {
            let mut facts = facts.split(' ');
            let (kind, _, id) = (facts.next()?, facts.next()?, facts.next()?);
            let entry = Entry {
                kind: kind.to_string(),
                id: id.to_string(),
            };
            Some((path.to_path_buf(), entry))
        });
        files.collect()
    }

    /// The IDs of all contents, whatever the names of the files are.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.files()
            .filter_map(|(_, facts)| facts.split(' ').nth(2))
    }

    /// Those of these files that have no place here, since there is a folder in it, or
    /// a file in that of their folder.
    pub fn without_a_place(&self, paths: &BTreeSet<PathBuf>) -> HashSet<PathBuf> {
        let above = |path: &Path| {
            let folders = path.ancestors().skip(1);
            folders.map(Path::to_path_buf).collect::<Vec<_>>()
        };
        let wanted: HashSet<PathBuf> = paths.iter().flat_map(|path| above(path)).collect();
        let mut files = HashSet::new();
        let mut found = HashSet::new();
        for (file, _) in self.files() {
            if wanted.contains(file) {
                files.insert(file);
            }
            let folders = file.ancestors().skip(1);
            found.extend(folders.filter_map(|folder| paths.get(folder).cloned()));
        }
        let below = |path: &&PathBuf| path.ancestors().skip(1).any(|path| files.contains(path));
        found.extend(paths.iter().filter(below).cloned());
        found
    }

    /// Reads entries such as `100644 blob <id><tab>path`.
    fn files(&self) -> impl Iterator<Item = (&Path, &str)> {
        let entries = self.0.split(|byte| *byte == 0);
        entries.filter_map(|entry| {
            let end = entry.iter().position(|byte| *byte == b'\t')?;
            let facts = std::str::from_utf8(&entry[..end]).ok()?;
            Some((Path::new(OsStr::from_bytes(&entry[end + 1..])), facts))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_can_have_a_tab() {
        let text = b"100755 blob 12\ta\tb\n\x00120000 blob 34\tc\0".to_vec();
        let list = Listing(text);
        let wanted = ["a\tb\n", "c", "d"].map(PathBuf::from).into();
        let found = list.pick(&wanted);
        assert_eq!(found.len(), 2);
        assert!(found[Path::new("a\tb\n")].is_file() && !found[Path::new("c")].is_file());
        assert_eq!(list.ids().collect::<Vec<_>>(), ["12", "34"]);
    }

    #[test]
    fn a_file_and_a_folder_can_not_be_in_the_same_place() {
        let list = Listing(b"100644 blob 1\tc\x00100644 blob 2\ta/b/d\0".to_vec());
        let paths = ["a", "a/b", "a/b/d", "a/c", "c", "c/d/e", "cd"];
        let found = list.without_a_place(&paths.map(PathBuf::from).into());
        assert_eq!(found, ["a", "a/b", "c/d/e"].map(PathBuf::from).into());
    }
}
