//! A review that the user writes, before it is sent.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{ChangeBody, Changes, FileChange, Hunk, PrId, Row, RowKind, Sha};

#[cfg(test)]
mod tests;

/// It is kept on this computer until it was sent or thrown away.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewDraft {
    pub pr: PrId,
    /// The commit that the user read. The notes on lines are about this one.
    pub head: Sha,
    /// `None` as long as the user has not decided.
    pub verdict: Option<ReviewKind>,
    pub body: String,
    pub lines: Vec<LineRemark>,
    /// Notes about lines that aren't in the change any more. GitHub takes none of them,
    /// so the user decides what becomes of each.
    #[serde(default)]
    pub lost: Vec<LineRemark>,
    /// When it was changed last.
    pub at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewKind {
    Approve,
    RequestChanges,
    Comment,
}

/// A remark about lines of the change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineRemark {
    pub path: String,
    pub side: Side,
    /// The last line that it is about.
    pub line: u32,
    /// The first one, if there are several. It is on the same side.
    pub from: Option<u32>,
    /// These lines as the user saw them, to find them again after new commits.
    #[serde(default)]
    pub code: String,
    pub body: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    /// As it was before the change.
    Old,
    New,
}

impl Side {
    /// The number of the row on this side, if it is there.
    fn number(self, row: &Row) -> Option<u32> {
        match self {
            Self::Old => row.old,
            Self::New => row.new,
        }
    }
}

impl ReviewDraft {
    /// The same review for the commit of `changes`. A note goes along if its lines are in
    /// there exactly once. Otherwise nobody knows where it belongs, and it is lost.
    #[must_use]
    pub fn moved_to(self, changes: &Changes) -> Self {
        if self.head == changes.head {
            return self;
        }
        let mut lost = self.lost;
        let mut lines = Vec::new();
        for note in self.lines {
            match note.found_in(changes) {
                Some(moved) => lines.push(moved),
                None => lost.push(note),
            }
        }
        Self {
            head: changes.head.clone(),
            lines,
            lost,
            ..self
        }
    }
}

impl LineRemark {
    /// A note about these rows, which follow each other in the change of this file. GitHub
    /// wants all of its lines on one side: that with the new ones, unless some only went.
    pub fn about(path: &str, rows: &[&Row], body: &str) -> Option<Self> {
        let has = |kind| rows.iter().any(|row| row.kind == kind);
        let side = if has(RowKind::Removed) && !has(RowKind::Added) {
            Side::Old
        } else {
            Side::New
        };
        let is_part = |row: &&Row| match side {
            // Lines that didn't change count as new ones there.
            Side::Old => row.kind == RowKind::Removed,
            Side::New => row.new.is_some(),
        };
        let first = rows.iter().position(|row| is_part(&row))?;
        let last = rows.iter().rposition(|row| is_part(&row))?;
        let rows = &rows[first..=last];
        let numbers: Vec<u32> = rows.iter().filter_map(|row| side.number(row)).collect();
        let (from, line) = (*numbers.first()?, *numbers.last()?);
        Some(Self {
            path: path.into(),
            side,
            line,
            from: (from != line).then_some(from),
            code: code(rows.iter().copied(), side),
            body: body.into(),
        })
    }

    /// Whether both are about the same lines.
    pub fn is_at(&self, other: &Self) -> bool {
        let place = |note: &Self| (note.path.clone(), note.side, note.line, note.from);
        place(self) == place(other)
    }

    /// Whether this row of the file is the last one that it is about.
    pub fn ends_at(&self, path: &str, row: &Row) -> bool {
        self.path == path && self.side.number(row) == Some(self.line)
    }

    fn found_in(&self, changes: &Changes) -> Option<Self> {
        let mut files = changes.files.iter();
        let same = files.find(|file| file.path == self.path);
        let mut files = changes.files.iter();
        let renamed = || files.find(|file| file.old_path.as_ref() == Some(&self.path));
        let file = same.or_else(renamed)?;
        let mut places = self.places_in(file);
        let (from, line) = places.next()?;
        if places.next().is_some() {
            return None;
        }
        Some(Self {
            path: file.path.clone(),
            line,
            from: (from != line).then_some(from),
            ..self.clone()
        })
    }

    /// The first and the last line of each place with the same code.
    fn places_in<'a>(&'a self, file: &'a FileChange) -> impl Iterator<Item = (u32, u32)> + 'a {
        let hunks = match &file.body {
            ChangeBody::Rows(hunks) => &hunks[..],
            _ => &[],
        };
        let length = self.code.split('\n').count();
        // An empty line is in every file, and an old draft doesn't know its code.
        let is_known = !self.code.trim().is_empty();
        let hunks = hunks.iter().filter(move |_| is_known);
        hunks.flat_map(move |hunk| {
            let rows = self.rows_of(hunk);
            let places = rows.windows(length).filter(|rows| {
                let has_change =
                    self.side == Side::New || rows.iter().any(|row| row.kind == RowKind::Removed);
                has_change && code(rows.iter().copied(), self.side) == self.code
            });
            let places = places.filter_map(|rows| {
                let first = self.side.number(rows.first()?)?;
                Some((first, self.side.number(rows.last()?)?))
            });
            places.collect::<Vec<_>>()
        })
    }

    fn rows_of<'a>(&self, hunk: &'a Hunk) -> Vec<&'a Row> {
        let rows = hunk.lines.iter();
        rows.filter(|row| self.side.number(row).is_some()).collect()
    }
}

/// What these rows have on this side.
fn code<'a>(rows: impl Iterator<Item = &'a Row>, side: Side) -> String {
    let rows = rows.filter(|row| side.number(row).is_some());
    rows.map(|row| row.code().0).collect::<Vec<_>>().join("\n")
}
