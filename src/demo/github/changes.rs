//! The changed files of the pull requests.

use super::diffs;
use crate::domain::{ChangeBody, ChangeKind, Changes, FileChange, Pr, Row, RowKind};
use crate::github::patch;

pub(super) fn of(pr: &Pr) -> Option<Changes> {
    let files: &[(&str, &str)] = match pr.id.number {
        83 => &[("src/audit.rs", diffs::AUDIT)],
        85 => &[
            ("src/export.rs", diffs::EXPORT),
            ("tests/export.rs", diffs::EXPORT_TEST),
        ],
        88 => &[
            ("src/webhook/retry.rs", diffs::RETRY),
            ("tests/webhook_retry.rs", diffs::RETRY_TEST),
            ("config/shared.toml", diffs::SHARED_CONFIG),
        ],
        90 => &[("src/date.rs", diffs::DATE)],
        91 => &[("src/auth/token.rs", diffs::TOKEN)],
        _ => return None,
    };
    Some(Changes {
        head: pr.head.clone(),
        files: files.iter().map(|(path, text)| file(path, text)).collect(),
        is_cut: false,
    })
}

/// A changed file; its line counts are those of the patch.
fn file(path: &str, text: &str) -> FileChange {
    let hunks = patch(text);
    let rows: Vec<&Row> = hunks
        .iter()
        .flatten()
        .flat_map(|hunk| &hunk.lines)
        .collect();
    let count = |kind| rows.iter().filter(|row| row.kind == kind).map(|_| 1).sum();
    FileChange {
        path: path.into(),
        old_path: None,
        kind: ChangeKind::Modified,
        added: count(RowKind::Added),
        removed: count(RowKind::Removed),
        body: hunks.map_or(ChangeBody::Unreadable, ChangeBody::Rows),
    }
}
