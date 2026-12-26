//! What a work collects besides its steps: findings, proofs and weakened checks
//! that the user accepted. Their form can grow without a new database, so each
//! has a version of its own.

use std::fmt;

use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domain::work::WorkId;
use crate::store::{Loaded, Store, StoreError};

const NAMES: [&str; 2] = ["note about a work", "notes about a work"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// What our reviewer found.
    Finding,
    /// What shows that a story does what it should.
    Proof,
    /// A weakened check, with the reason of the user.
    Accepted,
}

impl NoteKind {
    const ALL: [Self; 3] = [Self::Finding, Self::Proof, Self::Accepted];

    fn table(self) -> &'static str {
        match self {
            Self::Finding => "findings",
            Self::Proof => "proofs",
            Self::Accepted => "accepted",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// No other note of this kind and work has it.
    pub id: String,
    /// The version of the form of `json`. Whoever reads one that they don't know
    /// has to say so.
    pub version: u32,
    pub json: Value,
}

/// Without its text, which can come from an agent.
impl fmt::Debug for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Note")
            .field("id", &self.id)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl Store {
    /// Adds these notes, or none of them. One with the same ID is replaced.
    pub fn save_notes(
        &mut self,
        kind: NoteKind,
        work: WorkId,
        notes: &[Note],
    ) -> Result<(), StoreError> {
        let work = work.0.to_string();
        let tx = self.conn.transaction()?;
        for note in notes {
            put(&tx, kind, &work, note)?;
        }
        Ok(tx.commit()?)
    }

    /// In the order in which they were saved first.
    pub fn notes(&self, kind: NoteKind, work: WorkId) -> Result<Loaded<Note>, StoreError> {
        let sql = format!(
            "SELECT json FROM {} WHERE work = ?1 ORDER BY rowid",
            kind.table()
        );
        let mut query = self.conn.prepare(&sql)?;
        Loaded::from_rows(query.query([work.0.to_string()])?, NAMES)
    }
}

pub(super) fn delete_all(tx: &Transaction<'_>, work: &str) -> Result<(), StoreError> {
    for kind in NoteKind::ALL {
        let sql = format!("DELETE FROM {} WHERE work = ?1", kind.table());
        tx.execute(&sql, [work])?;
    }
    Ok(())
}

pub(super) fn put(
    tx: &Transaction<'_>,
    kind: NoteKind,
    work: &str,
    note: &Note,
) -> Result<(), StoreError> {
    let sql = format!(
        "INSERT INTO {} (work, id, json) VALUES (?1, ?2, ?3)
         ON CONFLICT (work, id) DO UPDATE SET json = ?3",
        kind.table()
    );
    let json = serde_json::to_string(note)?;
    tx.execute(&sql, (work, &note.id, json))?;
    Ok(())
}
