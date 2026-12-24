//! The log against the changes that were sent.

use super::*;
use crate::domain::{LogEntry, Stage};

/// In an order that does not depend on when the result came.
fn sorted(mut log: Vec<LogEntry>) -> Vec<LogEntry> {
    log.sort_by_key(|entry| (entry.at, entry.id));
    log
}

fn is_line_of(line: &LogEntry, change: &Change) -> bool {
    let is_undo_line = line.what.starts_with("undo");
    if is_undo(&change.action) {
        return is_undo_line;
    }
    !is_undo_line && line.target == Some(expected::names(&change.action).join(", "))
}

impl Watcher {
    /// Once nothing runs any more: each change that was sent has exactly one
    /// line with its result, on the screen and on the disk.
    pub async fn assert_one_line_each(&self, t: &Setup, when: &str) {
        t.engine.saved().await;
        let log = t.now().log.clone();
        assert!(log.len() < 100, "{when}: the log is cut off");
        let lines: Vec<&LogEntry> = log.iter().filter(|entry| entry.id.is_some()).collect();
        for line in &lines {
            assert_eq!(line.stage, Stage::Finished, "{when}: {line:?}");
            assert!(!line.result.is_empty(), "{when}: {line:?}");
            let same = lines.iter().filter(|other| other.id == line.id);
            assert_eq!(same.count(), 1, "{when}: {line:?}");
        }

        let mut left = lines.clone();
        for change in self.changes.values() {
            let at = left.iter().position(|line| is_line_of(line, change));
            left.remove(at.unwrap_or_else(|| panic!("{when}: no line for {:?}", change.action)));
        }
        assert!(left.is_empty(), "{when}: {left:?}");

        let saved = open_store(&t.dir).recent_log(100).expect("log").items;
        assert_eq!(sorted(saved), sorted(log), "{when}");
    }
}
