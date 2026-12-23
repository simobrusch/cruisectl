//! Files that tests compare with.

use super::reading::{extension, folders};
use super::{FilePair, Judged, Rules, words};

pub(super) struct Snapshots;

impl Rules for Snapshots {
    fn applies(&self, path: &str) -> bool {
        extension(path) == "snap" || folders(path).any(|part| part == "__snapshots__")
    }

    /// A new snapshot belongs to a new test, so it changes no old one.
    fn judge(&self, file: &FilePair, _all: &[FilePair]) -> Judged {
        let is_changed = file.was.is_some() && file.was != file.now;
        Judged {
            notes: is_changed
                .then(|| words::snapshot(&file.path))
                .into_iter()
                .collect(),
            ..Judged::default()
        }
    }
}
