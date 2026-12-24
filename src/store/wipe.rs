//! Deletes the board of an account so that nothing of it stays in the files.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use super::cache::{ACCOUNT_KIND, META_KIND};
use super::{Cached, Store, StoreError, file_error, is_damaged, suffixed, user_version};
use crate::domain::{Person, Pr, Repo, Run, Sprint, Story};
use crate::files;

/// What to do with the copies that upgrades left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Copies {
    /// Only their boards go. An older version can still open the log.
    KeepLog,
    Delete,
}

fn mark_file(database: &Path) -> PathBuf {
    suffixed(database, ".forget")
}

/// Lets the next start delete the board, if it is still there by then. This is
/// a file of its own, since the database can be locked.
pub fn mark(database: &Path) -> io::Result<()> {
    match files::create(&mark_file(database), "") {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error),
        _ => Ok(()),
    }
}

/// In doubt, there is one.
pub fn is_marked(database: &Path) -> bool {
    mark_file(database).try_exists().unwrap_or(true)
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

const DELETE: &str = "DELETE FROM cache WHERE kind IN (?1, ?2, ?3, ?4)";
const KINDS: [&str; 4] = [Sprint::KIND, Story::KIND, META_KIND, ACCOUNT_KIND];

impl Store {
    /// Deletes the whole board, such as after a logout. If another program
    /// still reads it, the rest in the files goes with the next save or start.
    pub fn forget_board(&mut self, copies: Copies) -> Result<(), StoreError> {
        // Even if this fails, the next save or start knows what to do.
        self.rest = self.rest.max(Some(copies));
        if copies == Copies::Delete
            && let Err(error) = mark(&self.path)
        {
            tracing::warn!("could not note that a board has to go: {}", error.kind());
        }
        self.conn.execute(DELETE, KINDS)?;
        self.wipe_rest()
    }

    /// Deletes all that GitHub told, such as after a logout.
    pub fn forget_github(&mut self) -> Result<(), StoreError> {
        self.replace::<Person>(&[])?;
        self.replace::<Repo>(&[])?;
        self.replace::<Pr>(&[])?;
        self.replace::<Run>(&[])?;
        self.empty_wal().map(drop)
    }

    /// Does nothing if there is no rest. The board itself has to be gone.
    pub(super) fn wipe_rest(&mut self) -> Result<(), StoreError> {
        let Some(copies) = self.rest else {
            return Ok(());
        };
        self.clean_copies(copies)?;
        if copies == Copies::Delete {
            let mark = mark_file(&self.path);
            remove_if_there(&mark).map_err(|source| file_error(&mark, source))?;
        }
        if self.empty_wal()? {
            self.rest = None;
        }
        Ok(())
    }

    /// Moves everything into the database itself, where deleted rows are
    /// overwritten. Returns whether it could: a reader may need the old state.
    pub(super) fn empty_wal(&self) -> Result<bool, StoreError> {
        let is_empty = empty_wal(&self.conn).map_err(StoreError::from);
        is_empty.or_else(|error| {
            if error.is_locked() {
                Ok(false)
            } else {
                Err(error)
            }
        })
    }

    /// Each upgrade left a copy of the database from before.
    fn clean_copies(&self, copies: Copies) -> Result<(), StoreError> {
        for version in 1..=user_version(&self.conn)? {
            let copy = suffixed(&self.path, &format!(".before-v{version}"));
            delete_copy(&suffixed(&copy, ".partial"))?;
            if copies == Copies::Delete || !has_only_the_log(&copy)? {
                delete_copy(&copy)?;
            }
        }
        Ok(())
    }
}

fn empty_wal(conn: &Connection) -> rusqlite::Result<bool> {
    let sql = "PRAGMA wal_checkpoint(TRUNCATE)";
    let is_busy: bool = conn.query_row(sql, [], |row| row.get(0))?;
    Ok(!is_busy)
}

fn delete_copy(copy: &Path) -> Result<(), StoreError> {
    for side in ["", "-wal", "-shm"] {
        let path = suffixed(copy, side);
        remove_if_there(&path).map_err(|source| StoreError::OldCopy { path, source })?;
    }
    Ok(())
}

/// Deletes the board in a copy. Returns whether it could: what is no database
/// has no log either.
fn has_only_the_log(copy: &Path) -> Result<bool, StoreError> {
    if !copy.exists() {
        return Ok(true);
    }
    match empty_copy(copy) {
        Ok(is_empty) => Ok(is_empty),
        Err(error) if is_damaged(&error) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn empty_copy(copy: &Path) -> rusqlite::Result<bool> {
    let conn = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.execute_batch("PRAGMA secure_delete = ON")?;
    conn.execute(DELETE, KINDS)?;
    empty_wal(&conn)
}
