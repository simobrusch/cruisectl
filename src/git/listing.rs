//! All files of a commit or tree, with their kinds and IDs.

use std::collections::{HashMap, HashSet};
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

    /// Whether a file has exactly this content, whatever its name is.
    pub fn has(&self, id: &str) -> bool {
        self.files().any(|(_, facts)| facts.ends_with(id))
    }

    /// Whether a folder is in the place of this file, or a file in that of its
    /// folder.
    pub fn has_no_place_for(&self, path: &Path) -> bool {
        self.files()
            .any(|(other, _)| other != path && (other.starts_with(path) || path.starts_with(other)))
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
        let clashes = |path: &str| list.has_no_place_for(Path::new(path));
        assert!(clashes("c/d") && !clashes("c") && !clashes("cd"));
        assert!(list.has("34") && !list.has("56"));
    }
}
