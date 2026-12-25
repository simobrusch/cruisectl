//! The changed lines of a file, with their numbers before and after.

use ratatui::style::Style;
use ratatui::text::Span;

use super::doc::{About, Doc, code, removed};
use crate::domain::{ChangeBody, ChangeKind, FileChange, LineRemark, Row, RowKind};
use crate::ui::text::width;

/// The least columns of a line number, so that most files look alike.
const NUMBER: usize = 4;
const INDENT: &str = "    ";
const YOURS: &str = "Your note: ";

/// Draws the file with this place in the list, and the user's notes below their lines.
pub fn draw(doc: &mut Doc, index: usize, file: &FileChange, notes: &[LineRemark]) {
    let hunks = match &file.body {
        ChangeBody::Rows(hunks) if !hunks.is_empty() => hunks,
        body => return doc.prose_note(why_no_lines(file.kind, body)),
    };
    let columns = number_columns(hunks.iter().flat_map(|hunk| &hunk.lines));
    for (at, hunk) in hunks.iter().enumerate() {
        doc.note(&code(&hunk.header));
        let mut was_change = false;
        for (line, row) in hunk.lines.iter().enumerate() {
            draw_row(doc, row, columns);
            let is_change = matches!(row.kind, RowKind::Added | RowKind::Removed);
            let about = About::Line {
                file: index,
                hunk: at,
                line,
            };
            if let Some(drawn) = doc.rows.last_mut() {
                drawn.starts_change = is_change && !was_change;
                drawn.about = is_code(row).then_some(about);
            }
            for note in notes.iter().filter(|note| note.ends_at(&file.path, row)) {
                let first = doc.rows.len();
                draw_note(doc, YOURS, &note.body);
                for drawn in &mut doc.rows[first..] {
                    drawn.about = Some(about);
                }
            }
            was_change = is_change;
        }
    }
}

/// What the user wrote, with a lead before its first line.
pub fn draw_note(doc: &mut Doc, lead: &str, text: &str) {
    let style = doc.theme.warning();
    for (at, line) in text.trim().lines().enumerate() {
        let lead = match at {
            0 => lead.to_string(),
            _ => " ".repeat(width(lead)),
        };
        doc.wrapped(Span::styled(format!("{INDENT}{lead}"), style), line, style);
    }
}

/// Whether it is a line of the file and not a note about it.
fn is_code(row: &Row) -> bool {
    !matches!(row.kind, RowKind::NoNewline | RowKind::Cut)
}

/// Never that there is no change, since GitHub says that there is one.
fn why_no_lines(kind: ChangeKind, body: &ChangeBody) -> &'static str {
    match body {
        ChangeBody::Rows(_) => "The file is empty.",
        ChangeBody::OnlyRenamed if kind == ChangeKind::Copied => {
            "It is a copy, and no line of text is different."
        }
        ChangeBody::OnlyRenamed => "The name changed, but no line of text.",
        ChangeBody::TooLarge => {
            "No preview. The change is too large. Open the pull request in the browser to see it."
        }
        ChangeBody::Binary => {
            "No preview. The file is binary. Open the pull request in the browser to see it."
        }
        // It had no other rights before, or has none any more.
        ChangeBody::NoPatch if matches!(kind, ChangeKind::Added | ChangeKind::Removed) => {
            "No preview. The file is binary or too large. \
             Open the pull request in the browser to see it."
        }
        ChangeBody::NoPatch => {
            "No preview. The file is binary or too large, or only its rights changed. \
             Open the pull request in the browser to see it."
        }
        ChangeBody::Unreadable => {
            "No preview. The answer of GitHub can't be read. \
             Open the pull request in the browser to see it."
        }
    }
}

/// So that all lines of a file start in the same column.
pub fn number_columns<'a>(rows: impl IntoIterator<Item = &'a Row>) -> usize {
    let rows = rows.into_iter();
    let highest = rows.filter_map(|row| row.old.max(row.new)).max();
    highest
        .map_or(0, |number| number.to_string().len())
        .max(NUMBER)
}

pub fn draw_row(doc: &mut Doc, row: &Row, columns: usize) {
    let (sign, style) = match row.kind {
        RowKind::Added => ('+', doc.theme.good()),
        RowKind::Removed => ('-', removed(doc.theme)),
        RowKind::Same => (' ', Style::new()),
        RowKind::NoNewline | RowKind::Cut => {
            let indent = " ".repeat(2 * (columns + 1));
            doc.note(&format!("{indent}{}", code(&row.text)));
            return;
        }
    };
    let number = |number: Option<u32>| {
        let number = number.map(|number| number.to_string());
        format!("{:>columns$} ", number.unwrap_or_default())
    };
    doc.line(vec![
        doc.dim(number(row.old) + &number(row.new)),
        Span::styled(format!("{sign} {}", code(&row.text)), style),
    ]);
}
