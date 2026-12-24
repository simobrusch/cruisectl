//! Which files are different in two commits or trees.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::error::GitError;
use super::stand_in::StandIn;

/// One file, with the kind and the ID that Git has for it before and after. All
/// are zeros where the file isn't there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Change {
    pub old_kind: String,
    pub kind: String,
    pub old_id: String,
    pub id: String,
    /// If it was renamed.
    pub old_path: Option<PathBuf>,
    pub path: PathBuf,
}

/// The kind of a file that isn't there.
pub(super) const NOTHING: &str = "000000";
pub(super) const SUBMODULE: &str = "160000";
pub(super) const LINK: &str = "120000";

impl Change {
    pub fn was_there(&self) -> bool {
        self.old_kind != NOTHING
    }

    pub fn is_there(&self) -> bool {
        self.kind != NOTHING
    }

    /// The line that puts the new version into an index.
    pub fn for_index(&self) -> Vec<u8> {
        self.line(&self.kind, &self.id)
    }

    /// The line that puts the old version back.
    pub fn back_in_index(&self) -> Vec<u8> {
        self.line(&self.old_kind, &self.old_id)
    }

    fn line(&self, kind: &str, id: &str) -> Vec<u8> {
        let facts = format!("{kind} {id}\t").into_bytes();
        [&facts, self.path.as_os_str().as_bytes(), b"\0"].concat()
    }
}

/// `more` can have options, such as one to find renames.
pub(super) async fn differ(
    own: &StandIn<'_>,
    old: &str,
    new: &str,
    more: &[&str],
) -> Result<Vec<Change>, GitError> {
    let words = ["diff-tree", "-r", "-z", "--raw", "--no-abbrev"];
    let words = [&words[..], more, &[old, new, "--"]].concat();
    let text = own.ask(&own.words(&words).long()).await?;
    read(&text)
}

/// Reads entries such as `:100644 100644 <old> <new> M<nul>path<nul>`. After a
/// rename there are two paths.
pub(super) fn read(text: &[u8]) -> Result<Vec<Change>, GitError> {
    let changes = parse(text);
    changes.ok_or_else(|| GitError::Failed("its list of changes makes no sense".to_string()))
}

fn parse(text: &[u8]) -> Option<Vec<Change>> {
    let mut parts = text.split(|byte| *byte == 0);
    let mut changes = Vec::new();
    let path = |part: &[u8]| PathBuf::from(OsStr::from_bytes(part));
    while let Some(facts) = parts.next().filter(|part| !part.is_empty()) {
        let facts = std::str::from_utf8(facts).ok()?.strip_prefix(':')?;
        let mut facts = facts.split(' ').map(str::to_string);
        let (old_kind, kind) = (facts.next()?, facts.next()?);
        let (old_id, id) = (facts.next()?, facts.next()?);
        let is_renamed = facts.next()?.starts_with('R');
        let old_path = if is_renamed {
            Some(path(parts.next()?))
        } else {
            None
        };
        changes.push(Change {
            old_kind,
            kind,
            old_id,
            id,
            old_path,
            path: path(parts.next()?),
        });
    }
    Some(changes)
}

/// The version of this file in the second one of the two that were compared.
pub(super) fn find<'a>(changes: &'a [Change], path: &Path) -> Option<&'a Change> {
    // Git sorts them by their bytes.
    let name = |path: &Path| path.as_os_str().as_bytes().to_vec();
    let at = changes.binary_search_by_key(&name(path), |change| name(&change.path));
    at.ok().map(|at| &changes[at])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_have_two_paths() {
        let (old, new) = ("1".repeat(40), "2".repeat(40));
        let text =
            format!(":100644 100755 {old} {new} R090\0a\0b c\0:100644 000000 {old} {new} D\0d\n\0");
        let changes = read(text.as_bytes()).expect("changes");
        let [first, second] = &changes[..] else {
            panic!("{changes:?}");
        };
        assert_eq!(first.old_path.as_deref(), Some(Path::new("a")));
        assert_eq!(first.path, Path::new("b c"));
        assert_eq!(first.for_index(), format!("100755 {new}\tb c\0").as_bytes());
        assert_eq!(
            first.back_in_index(),
            format!("100644 {old}\tb c\0").as_bytes()
        );
        assert!(second.was_there() && !second.is_there());
        assert_eq!(find(&changes, Path::new("d\n")), Some(second));
        assert!(read(b":100644 100644 1").is_err());
    }
}
