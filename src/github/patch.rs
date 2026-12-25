//! Reads the changes of one file, as in `git diff`.

use std::iter::{Enumerate, Peekable};
use std::str::Split;

use thiserror::Error;

use super::log_text::{tidy, tidy_code};
use crate::domain::{Hunk, Row, RowKind};

#[cfg(test)]
mod tests;

/// GitHub's own limit for one file. Headers count too.
const MAX_ROWS: usize = 20_000;
const CUT_NOTE: &str = "Too long to show here: the rest is left out.";
const END_NOTE: &str = "The changes end too early: the rest is missing.";

/// Why the changes can't be read. The numbers are lines of the patch.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum BadPatch {
    #[error("line {0} of the changes should start a new part with `@@`")]
    NoHeader(usize),
    #[error("line {0} of the changes is neither kept, added nor removed")]
    UnknownRow(usize),
    #[error("line {0} of the changes is more than its part should have")]
    TooMany(usize),
}

type Lines<'a> = Peekable<Enumerate<Split<'a, char>>>;

/// Every hunk must have the lines that its header promises. Only the last one
/// may end too early, which its last row then says.
pub fn patch(text: &str) -> Result<Vec<Hunk>, BadPatch> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let text = text.strip_suffix('\n').unwrap_or(text);
    let mut lines = text.split('\n').enumerate().peekable();
    let mut hunks = Vec::new();
    let mut left = MAX_ROWS;
    while let Some((at, line)) = lines.next() {
        let open = Open::read(line).ok_or(BadPatch::NoHeader(at + 1))?;
        left -= 1;
        let mut rows = open.rows(&mut lines, &mut left)?;
        let is_cut = left == 0 && lines.peek().is_some();
        if is_cut {
            rows.push(note(RowKind::Cut, CUT_NOTE));
        }
        hunks.push(Hunk {
            header: tidy(line),
            lines: rows,
        });
        if is_cut {
            break;
        }
    }
    Ok(hunks)
}

/// What a hunk still has to bring.
struct Open {
    old: Side,
    new: Side,
}

impl Open {
    /// Reads `@@ -1,3 +1,4 @@ anything`.
    fn read(header: &str) -> Option<Self> {
        let (old, rest) = header.strip_prefix("@@ -")?.split_once(" +")?;
        let (new, _) = rest.split_once(" @@")?;
        Some(Self {
            old: Side::read(old)?,
            new: Side::read(new)?,
        })
    }

    /// Stops when the hunk is complete, or when no more rows may be `left`.
    fn rows(mut self, lines: &mut Lines, left: &mut usize) -> Result<Vec<Row>, BadPatch> {
        let mut rows = Vec::new();
        while *left > 0 {
            let is_note = lines.peek().is_some_and(|(_, l)| l.starts_with('\\'));
            if !is_note && self.old.count == 0 && self.new.count == 0 {
                break;
            }
            let Some((at, line)) = lines.next() else {
                rows.push(note(RowKind::Cut, END_NOTE));
                break;
            };
            rows.push(self.row(at + 1, line)?);
            *left -= 1;
        }
        Ok(rows)
    }

    fn row(&mut self, at: usize, line: &str) -> Result<Row, BadPatch> {
        // Some tools drop the space of an empty line.
        let (mark, text) = match line.chars().next() {
            Some(mark) => (mark, &line[mark.len_utf8()..]),
            None => (' ', ""),
        };
        let (kind, in_old, in_new) = match mark {
            ' ' | '\r' => (RowKind::Same, true, true),
            '-' => (RowKind::Removed, true, false),
            '+' => (RowKind::Added, false, true),
            '\\' => return Ok(note(RowKind::NoNewline, &tidy(text.trim_start()))),
            _ => return Err(BadPatch::UnknownRow(at)),
        };
        let mut number = |is_in: bool, side: fn(&mut Self) -> &mut Side| {
            let next = is_in.then(|| side(self).next().ok_or(BadPatch::TooMany(at)));
            next.transpose()
        };
        Ok(Row {
            kind,
            old: number(in_old, |open| &mut open.old)?,
            new: number(in_new, |open| &mut open.new)?,
            text: tidy_code(text.strip_suffix('\r').unwrap_or(text)),
        })
    }
}

/// The lines before or after the change.
struct Side {
    next: u32,
    count: u32,
}

impl Side {
    /// Reads `12,3`, or `12` for a single line.
    fn read(range: &str) -> Option<Self> {
        let (next, count) = range.split_once(',').unwrap_or((range, "1"));
        let side = Self {
            next: number(next)?,
            count: number(count)?,
        };
        side.next.checked_add(side.count)?;
        Some(side)
    }

    fn next(&mut self) -> Option<u32> {
        self.count = self.count.checked_sub(1)?;
        self.next += 1;
        Some(self.next - 1)
    }
}

/// Digits only: `parse` alone also takes a `+`.
fn number(text: &str) -> Option<u32> {
    text.bytes()
        .all(|b| b.is_ascii_digit())
        .then_some(text)?
        .parse()
        .ok()
}

fn note(kind: RowKind, text: &str) -> Row {
    Row {
        kind,
        old: None,
        new: None,
        text: text.into(),
    }
}
