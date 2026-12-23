//! The action log. It can only grow; the database refuses changes.

use super::cache::read_rows;
use super::{Loaded, Store, StoreError};
use crate::domain::{LogEntry, Stage};

const NAMES: [&str; 2] = ["entry of the action log", "entries of the action log"];

/// Entries without a result. The rows are only looked into if they are JSON.
const OPEN: &str = "
    WITH parts AS (
        SELECT seq, entry,
            CASE WHEN json_valid(entry) THEN entry ->> 'id' END AS id,
            CASE WHEN json_valid(entry) THEN entry ->> 'stage' END AS stage
        FROM action_log
    )
    SELECT entry FROM parts
    WHERE stage = 'Sent' AND id NOT IN
        (SELECT id FROM parts WHERE stage = 'Finished' AND id IS NOT NULL)
    ORDER BY seq";

impl Store {
    pub fn append_log(&mut self, entry: &LogEntry) -> Result<(), StoreError> {
        let json = serde_json::to_string(entry)?;
        self.conn
            .execute("INSERT INTO action_log (entry) VALUES (?1)", [json])?;
        Ok(())
    }

    /// The newest `limit` actions with their last entry, newest first.
    pub fn recent_log(&self, limit: usize) -> Result<Loaded<LogEntry>, StoreError> {
        let sql = "SELECT entry FROM action_log ORDER BY seq DESC";
        let mut query = self.conn.prepare(sql)?;
        let mut actions = Actions::default();
        let problems = read_rows(query.query([])?, NAMES, |entry| {
            actions.add(entry);
            actions.lines.len() < limit
        })?;
        Ok(Loaded {
            items: actions.newest(limit),
            problems,
        })
    }

    /// Actions that were sent, but of which nobody saved the result, oldest
    /// first.
    pub fn open_log(&self) -> Result<Vec<LogEntry>, StoreError> {
        let mut query = self.conn.prepare(OPEN)?;
        Ok(Loaded::from_rows(query.query([])?, NAMES)?.items)
    }
}

/// Puts the entries of each action together, from the newest to the oldest one.
#[derive(Default)]
struct Actions {
    /// In the order in which the actions began.
    lines: Vec<LogEntry>,
    /// Results of actions that began before all these lines.
    results: Vec<LogEntry>,
}

impl Actions {
    /// An entry without an ID is an action of its own.
    fn add(&mut self, entry: LogEntry) {
        if entry.id.is_none() {
            self.lines.push(entry);
        } else if entry.stage == Stage::Finished {
            self.add_result(entry);
        } else {
            self.add_start(entry);
        }
    }

    /// The newest result counts. But an old engine can save the true one while
    /// the next engine gives it up, so that one wins whichever came first.
    fn add_result(&mut self, entry: LogEntry) {
        let mut known = self.lines.iter_mut().chain(&mut self.results);
        match known.find(|known| known.id == entry.id) {
            Some(known) if known.stage == Stage::Sent || known.is_unknown() => *known = entry,
            Some(_) => {}
            None => self.results.push(entry),
        }
    }

    /// Here is the place of the action.
    fn add_start(&mut self, entry: LogEntry) {
        let is_same = |other: &LogEntry| other.id == entry.id;
        if let Some(at) = self.results.iter().position(is_same) {
            self.lines.push(self.results.remove(at));
        } else if !self.lines.iter().any(is_same) {
            self.lines.push(entry);
        }
    }

    /// If there are fewer lines, the beginning of a result is damaged.
    fn newest(mut self, limit: usize) -> Vec<LogEntry> {
        self.lines.extend(self.results);
        self.lines.truncate(limit);
        self.lines
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use crate::domain::{LogEntry, Stage};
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

    fn stage(what: &str, id: u128, stage: Stage) -> LogEntry {
        LogEntry {
            id: Some(Uuid::from_u128(id)),
            stage,
            ..entry(what)
        }
    }

    #[test]
    fn the_last_entry_of_an_action_counts() {
        let (_dir, mut store) = temp_store();
        let done = stage("first", 1, Stage::Finished);
        let sent = stage("second", 2, Stage::Sent);
        for entry in [&stage("first", 1, Stage::Sent), &sent, &done] {
            store.append_log(entry).expect("append");
        }

        let log = store.recent_log(10).expect("read the log");

        // The first action stays behind the second one.
        assert_eq!(log.items, [sent, done]);
    }

    #[test]
    fn the_limit_counts_actions() {
        let (_dir, mut store) = temp_store();
        for id in 1..=3 {
            for part in [Stage::Sent, Stage::Finished] {
                store.append_log(&stage("move", id, part)).expect("append");
            }
        }

        let log = store.recent_log(2).expect("read the log");

        let last_two = [3, 2].map(|id| stage("move", id, Stage::Finished));
        assert_eq!(log.items, last_two);
    }

    #[test]
    fn old_entries_without_an_id_still_show() {
        let (_dir, mut store) = temp_store();
        for _ in 0..2 {
            let row = r#"{"at":"1970-01-01T00:00:05Z","actor":{"Agent":"claude"},
                "what":"moved","target":"PAY-1","result":"ok"}"#;
            let sql = "INSERT INTO action_log (entry) VALUES (?1)";
            store.conn.execute(sql, [row]).expect("insert");
        }
        store.append_log(&entry("moved")).expect("append");

        let log = store.recent_log(10).expect("read the log");

        assert_eq!(log.items, vec![entry("moved"); 3]);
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
