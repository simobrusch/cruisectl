//! The sessions of agents and shells that cruisectl started itself. Unlike the
//! cache, nobody else knows them.

use std::path::PathBuf;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::cache::Loaded;
use super::{Store, StoreError};
use crate::domain::{JiraAccount, SessionState, StoryKey};

const NAMES: [&str; 2] = ["session of the last run", "sessions of the last run"];

/// Without anything that the program showed or that was typed in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSession {
    pub id: Uuid,
    /// Whose story it is. A shell has none.
    #[serde(default)]
    pub account: Option<JiraAccount>,
    pub program: Program,
    pub folder: PathBuf,
    /// The agent's own name for the conversation, to go on with it later.
    pub conversation: Option<String>,
    pub state: SessionState,
    pub since: Timestamp,
    /// What the user should know about it.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Program {
    Agent {
        agent: String,
        story: StoryKey,
        repo: String,
    },
    Shell,
}

impl Store {
    /// Replaces all of them. On an error nothing changes.
    pub fn save_sessions(&mut self, sessions: &[SavedSession]) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM session", [])?;
        {
            let mut insert = tx.prepare("INSERT INTO session (json) VALUES (?1)")?;
            for session in sessions {
                insert.execute([serde_json::to_string(session)?])?;
            }
        }
        Ok(tx.commit()?)
    }

    /// In the order in which they were saved.
    pub fn load_sessions(&self) -> Result<Loaded<SavedSession>, StoreError> {
        let mut query = self.conn.prepare("SELECT json FROM session ORDER BY seq")?;
        Loaded::from_rows(query.query([])?, NAMES)
    }
}

#[cfg(test)]
mod tests {
    use crate::domain::samples;
    use crate::store::tests::temp_store;

    #[test]
    fn the_last_save_replaces_all_and_keeps_the_order() {
        let (_dir, mut store) = temp_store();
        let mut sessions = samples::saved_sessions();
        store.save_sessions(&sessions).expect("save");
        assert_eq!(store.load_sessions().expect("load").items, sessions);

        sessions.reverse();
        store.save_sessions(&sessions).expect("save again");

        let loaded = store.load_sessions().expect("load");
        assert_eq!(loaded.items, sessions);
        assert!(loaded.problems.is_empty());
    }

    #[test]
    fn a_row_that_cannot_be_read_is_counted_without_its_text() {
        let (_dir, store) = temp_store();
        let sql = "INSERT INTO session (json) VALUES ('private words')";
        store.conn.execute(sql, []).expect("insert");

        let loaded = store.load_sessions().expect("load");

        assert!(loaded.items.is_empty());
        let expected = "Could not read 1 session of the last run, so it was skipped.";
        assert_eq!(loaded.problems, [expected]);
    }
}
