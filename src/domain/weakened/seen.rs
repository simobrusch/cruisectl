//! What the user has to say yes to, and whether they did.

use std::fmt;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{ControlFile, Controls, Judged, WeakId, Weakened};

/// A change that stops a push until the user agrees.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeakChange {
    Check(Weakened),
    Controls(Controls),
}

impl WeakChange {
    pub fn id(&self) -> &WeakId {
        match self {
            Self::Check(weak) => &weak.id,
            Self::Controls(controls) => &controls.id,
        }
    }

    /// Whether all that a yes counts for is in it.
    pub fn is_whole(&self) -> bool {
        match self {
            Self::Check(weak) => weak.is_whole(),
            Self::Controls(controls) => {
                controls.more == 0 && controls.files.iter().all(ControlFile::is_whole)
            }
        }
    }
}

impl Judged {
    /// All that the user has to be asked about. The notes are no part of it.
    pub fn changes(self) -> Vec<WeakChange> {
        let checks = self.weakened.into_iter().map(WeakChange::Check);
        checks
            .chain(self.controls.map(WeakChange::Controls))
            .collect()
    }
}

/// The yes of the user to a change.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agreed {
    pub reason: String,
    pub at: Timestamp,
}

/// The reason is a text of the user, so it must not get into a log.
impl fmt::Debug for Agreed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Agreed")
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

/// A change that the newest inspection has found.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenChange {
    pub change: WeakChange,
    pub agreed: Option<Agreed>,
}

/// Without the texts from the repo.
impl fmt::Debug for SeenChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SeenChange")
            .field("id", self.change.id())
            .field("agreed", &self.agreed)
            .finish_non_exhaustive()
    }
}
