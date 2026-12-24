//! The file of a draft: JSON with a version number.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::draft::Draft;
use super::file::{FileError, open_unlinked};

/// Raise it whenever [`Draft`] or this file changes. Older versions of
/// cruisectl then leave the file alone instead of dropping what is new.
const VERSION: u64 = 3;
/// In bytes, 4 MB. A draft that can't be read again is not written either.
pub(super) const LARGEST: u64 = 4 << 20;

#[derive(Serialize, Deserialize)]
pub(super) struct Record {
    pub version: u64,
    pub profile: String,
    pub saved_at: Timestamp,
    pub revision: Uuid,
    pub draft: Draft,
}

/// Read on its own first, as nothing else is certain in another version.
#[derive(Deserialize)]
pub(super) struct Version {
    pub version: u64,
}

pub(super) enum Unread {
    /// There is no such file.
    Gone,
    /// Why it can't be read.
    Bad(String),
}

pub(super) fn encode(
    profile: &str,
    draft: Draft,
    revision: Uuid,
    saved_at: Timestamp,
) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec_pretty(&Record {
        version: VERSION,
        profile: profile.into(),
        saved_at,
        revision,
        draft,
    })
}

/// Reads a draft of this profile from the file that has its name.
pub(super) fn read(path: &Path, profile: &str) -> Result<Record, Unread> {
    let id = path
        .file_stem()
        .and_then(|stem| Uuid::parse_str(stem.to_str()?).ok());
    // There are other ways to write an ID, and only one file may be the draft.
    let id = id.filter(|id| path.file_name() == Some(format!("{id}.json").as_ref()));
    read_as(path, profile, id)
}

/// Reads the draft with this ID from any file, `None` if its name has none.
pub(super) fn read_as(path: &Path, profile: &str, id: Option<Uuid>) -> Result<Record, Unread> {
    let bytes = bytes_of(path)?;
    let damaged = |error: serde_json::Error| Unread::Bad(format!("It is damaged: {error}."));
    let version = serde_json::from_slice::<Version>(&bytes).map_err(damaged)?;
    if version.version > VERSION {
        let reason = "It was made by a newer cruisectl. Please update.";
        return Err(Unread::Bad(reason.into()));
    }
    let record: Record = serde_json::from_slice(&bytes).map_err(damaged)?;
    if record.profile != profile {
        return Err(Unread::Bad("It belongs to another profile.".into()));
    }
    if Some(record.draft.id) != id {
        let reason = "Its name doesn't fit the draft in it.";
        return Err(Unread::Bad(reason.into()));
    }
    let draft = record.draft.saved_as(record.revision);
    Ok(Record { draft, ..record })
}

pub(super) fn bytes_of(path: &Path) -> Result<Vec<u8>, Unread> {
    let read = |file: File| {
        let mut bytes = Vec::new();
        file.take(LARGEST + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = open_unlinked(path).and_then(read);
    let bytes = bytes.map_err(|error| match error {
        FileError::Missing => Unread::Gone,
        error => Unread::Bad(error.to_string()),
    })?;
    if bytes.len() as u64 > LARGEST {
        return Err(Unread::Bad("It is larger than 4 MB.".into()));
    }
    Ok(bytes)
}

/// The usual way to write: the text is on the disk before the file gets its
/// name.
pub(super) fn write_through(file: &mut File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
}
