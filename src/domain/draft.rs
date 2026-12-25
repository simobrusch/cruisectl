//! A review that the user writes, before it is sent.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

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
    /// The engine gives each note its own, which stays when the text or the place
    /// changes. All zeros until then.
    #[serde(default)]
    pub id: Uuid,
    pub path: String,
    pub side: Side,
    /// The last line that it is about.
    pub line: u32,
    /// The first one, if there are several. It is on the same side.
    pub from: Option<u32>,
    /// These lines as the user saw them, to find them again after new commits.
    #[serde(default)]
    pub code: String,
    /// What tells these lines from others that read the same. `None` if nothing does.
    #[serde(default)]
    pub near: Option<Near>,
    /// The last line where the user wrote it, if new commits have moved it since.
    #[serde(default)]
    pub written_at: Option<u32>,
    pub body: String,
}

/// The nearest lines around some code that have a letter or a digit, as the user saw
/// them. Brackets are everywhere, so they say nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Near {
    /// `None` if the shown part of the file has none there.
    pub before: Option<String>,
    pub after: Option<String>,
    /// Whether the code was only there in the whole change of the file.
    pub is_alone: bool,
}

/// A note that went out with a review, without its text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentNote {
    id: Uuid,
    /// The hash of the text, because the user can have changed that since.
    text: String,
}

/// A place in a file that has the code of a note.
struct Spot {
    from: u32,
    line: u32,
    before: Option<String>,
    after: Option<String>,
}

impl Near {
    /// Whether all that is known of the lines around it is the same there. Where a shown
    /// part ends, more can follow.
    fn is_beside(&self, spot: &Spot) -> bool {
        let is_same = |was: &Option<String>, now: &Option<String>| was.is_none() || was == now;
        is_same(&self.before, &spot.before) && is_same(&self.after, &spot.after)
    }

    /// Whether at least one line around it says that this is the same place.
    fn is_known_at(&self, spot: &Spot) -> bool {
        let is_same = |was: &Option<String>, now: &Option<String>| was.is_some() && was == now;
        is_same(&self.before, &spot.before) || is_same(&self.after, &spot.after)
    }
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
    /// The same review for the commit of `changes`. A note goes along if exactly one place
    /// there is surely the one that it was about. Otherwise it is lost: at a wrong line, it
    /// would say something wrong.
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
        let first = rows.iter().position(&is_part)?;
        let last = rows.iter().rposition(is_part)?;
        let rows = &rows[first..=last];
        let numbers: Vec<u32> = rows.iter().filter_map(|row| side.number(row)).collect();
        let (from, line) = (*numbers.first()?, *numbers.last()?);
        Some(Self {
            path: path.into(),
            side,
            line,
            from: (from != line).then_some(from),
            code: code(rows.iter().copied(), side),
            id: Uuid::nil(),
            near: None,
            written_at: None,
            body: body.into(),
        })
    }

    /// The same with what tells its lines from others in the change of its file. Without
    /// this, it is lost with the next commit.
    #[must_use]
    pub fn within(self, file: &FileChange) -> Self {
        let spots = self.spots_in(file);
        let mine = (self.from.unwrap_or(self.line), self.line);
        let own = spots.iter().find(|spot| (spot.from, spot.line) == mine);
        let near = own.map(|own| Near {
            before: own.before.clone(),
            after: own.after.clone(),
            is_alone: spots.len() == 1,
        });
        let is_telling = |near: &Near| {
            let has_lines = near.before.is_some() || near.after.is_some();
            has_lines && spots.iter().filter(|spot| near.is_beside(spot)).count() == 1
        };
        let near = near.filter(is_telling);
        Self { near, ..self }
    }

    /// Whether both are the same note with the same text, wherever it stands by now.
    pub fn is_same(&self, other: &Self) -> bool {
        let is_known = !self.id.is_nil() || self.is_at(other);
        self.id == other.id && self.body == other.body && is_known
    }

    pub fn as_sent(&self) -> SentNote {
        let hash = Sha256::digest(&self.body);
        SentNote {
            id: self.id,
            text: hash.iter().map(|byte| format!("{byte:02x}")).collect(),
        }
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
        let spot = self.spot_in(file)?;
        let written_at = self.written_at.unwrap_or(self.line);
        let moved = Self {
            path: file.path.clone(),
            line: spot.line,
            from: (spot.from != spot.line).then_some(spot.from),
            written_at: (written_at != spot.line).then_some(written_at),
            ..self.clone()
        };
        Some(moved.within(file))
    }

    /// The place that is surely the one from before. Other lines can read the same, also
    /// if those of the note are gone.
    fn spot_in(&self, file: &FileChange) -> Option<Spot> {
        let near = self.near.as_ref()?;
        let mut spots = self.spots_in(file);
        let mut beside = spots
            .iter()
            .enumerate()
            .filter(|(_, spot)| near.is_beside(spot));
        match (beside.next(), beside.next()) {
            (Some((at, _)), None) => Some(spots.swap_remove(at)),
            (None, _) if near.is_alone && spots.len() == 1 => {
                spots.pop().filter(|spot| near.is_known_at(spot))
            }
            _ => None,
        }
    }

    /// All places with the same code.
    fn spots_in(&self, file: &FileChange) -> Vec<Spot> {
        let hunks = match &file.body {
            ChangeBody::Rows(hunks) => &hunks[..],
            _ => &[],
        };
        let length = self.code.split('\n').count();
        // An empty line is in every file, and an old draft doesn't know its code.
        let is_known = !self.code.trim().is_empty();
        let hunks = hunks.iter().filter(move |_| is_known);
        let spots = hunks.flat_map(move |hunk| {
            let all = self.rows_of(hunk);
            let says = |row: &&&Row| row.code().0.chars().any(char::is_alphanumeric);
            let text = |row: Option<&&Row>| row.map(|row| row.code().0.to_string());
            let places = all.windows(length).enumerate().filter(|(_, rows)| {
                let has_change =
                    self.side == Side::New || rows.iter().any(|row| row.kind == RowKind::Removed);
                has_change && code(rows.iter().copied(), self.side) == self.code
            });
            let spots = places.filter_map(|(at, rows)| {
                Some(Spot {
                    from: self.side.number(rows.first()?)?,
                    line: self.side.number(rows.last()?)?,
                    before: text(all[..at].iter().rev().find(says)),
                    after: text(all[at + length..].iter().find(says)),
                })
            });
            spots.collect::<Vec<_>>()
        });
        spots.collect()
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
