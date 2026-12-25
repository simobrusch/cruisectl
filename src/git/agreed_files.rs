//! What the user has agreed to before a commit or the end of a merge.

use std::path::{Path, PathBuf};

use super::markers::ExampleMarks;
use super::missing::MissingChange;

/// Each question has an answer of its own, so nobody agrees to one that they
/// haven't seen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgreedFiles {
    /// Files that were a [`Refused::Doubts`](super::Refused::Doubts). This counts
    /// for a path, whatever the reason and the content are by then. So once an
    /// agent has worked again, forget them and ask anew.
    pub doubts: Vec<PathBuf>,
    /// What was a [`Refused::Dropped`](super::Refused::Dropped), as it was. If the
    /// file has changed since, it asks again.
    pub missing: Vec<MissingChange>,
    /// Files with examples of marks, which were a
    /// [`Refused::Markers`](super::Refused::Markers).
    pub examples: Vec<ExampleMarks>,
}

impl AgreedFiles {
    pub(super) fn has_doubt(&self, path: &Path) -> bool {
        self.doubts.iter().any(|known| known == path)
    }
}
