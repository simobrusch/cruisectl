//! The action log. It can only grow; the database refuses changes.

use super::{Loaded, Store, StoreError};
use crate::domain::LogEntry;

impl Store {
    pub fn append_log(&mut self, entry: &LogEntry) -> Result<(), StoreError> {
        let json = serde_json::to_string(entry)?;
        self.conn
            .execute("INSERT INTO action_log (entry) VALUES (?1)", [json])?;
        Ok(())
    }

    /// The newest `limit` entries, newest first.
    pub fn recent_log(&self, limit: usize) -> Result<Loaded<LogEntry>, StoreError> {
        let sql = "SELECT entry FROM action_log ORDER BY seq DESC LIMIT ?1";
        let mut query = self.conn.prepare(sql)?;
        let rows = query.query([i64::try_from(limit).unwrap_or(i64::MAX)])?;
        Loaded::from_rows(
            rows,
            ["entry of the action log", "entries of the action log"],
        )
    }
}

#[cfg(test)]
mod tests {
    use crate::store::tests::{entry, temp_store};

    #[test]
    fn recent_log_is_newest_first_and_limited() {
        let (_dir, mut store) = temp_store();
        for what in ["first", "second", "third"] {
            store.append_log(&entry(what)).expect("append");
        }

        let log = store.recent_log(2).expect("read the log");

        assert_eq!(log.items, [entry("third"), entry("second")]);
        assert!(log.problems.is_empty());
    }

    #[test]
    fn log_rows_cannot_be_changed() {
        let (_dir, mut store) = temp_store();
        store.append_log(&entry("first")).expect("append");
        let changes = [
            "UPDATE action_log SET entry = '{}'",
            "DELETE FROM action_log",
            "INSERT OR REPLACE INTO action_log (seq, entry) VALUES (1, '{}')",
        ];

        for sql in changes {
            let error = store.conn.execute(sql, []).expect_err(sql);
            assert!(error.to_string().contains("append-only"), "{sql}: {error}");
        }

        let log = store.recent_log(10).expect("read the log");
        assert_eq!(log.items, [entry("first")]);
    }

    #[test]
    fn damaged_log_rows_are_skipped_and_counted() {
        let (_dir, mut store) = temp_store();
        store.append_log(&entry("first")).expect("append");
        store
            .conn
            .execute_batch(
                "INSERT INTO action_log (entry) VALUES ('hidden');
                 INSERT INTO action_log (entry) VALUES (x'00');",
            )
            .expect("insert garbage");

        let log = store.recent_log(10).expect("read the log");

        assert_eq!(log.items, [entry("first")]);
        assert_eq!(
            log.problems,
            ["Could not read 2 entries of the action log, so they were skipped."]
        );
    }
}
