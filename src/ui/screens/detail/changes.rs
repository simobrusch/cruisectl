//! The changed files with their diffs.

use ratatui::style::Style;
use ratatui::text::Span;

use super::Context;
use super::doc::{Doc, code, removed};
use super::shorten::{Long, fit_path};
use super::words::count;
use crate::domain::{ChangeBody, Changes, FileChange, Hunk, Pr, Row, RowKind, Subject};
use crate::ui::screens::looks::Looks;
use crate::ui::text::{clean, width};

/// The columns of a line number.
const NUMBER: usize = 4;
const INDENT: &str = "  ";

pub fn draw(doc: &mut Doc, pr: &Pr, looks: &Looks, context: &Context) {
    let at = Subject::Changes(pr.id.clone());
    if let Some((state, style)) = looks.state(&at, context.now, context.theme) {
        doc.wrapped(Span::raw(""), &state, style);
        doc.gap();
    }
    if let Some(changes) = looks.changes(&pr.id) {
        draw_files(doc, changes);
    }
}

fn draw_files(doc: &mut Doc, changes: &Changes) {
    let files = &changes.files;
    if files.is_empty() {
        doc.note("No changed files.");
        return;
    }
    let sum = |lines: fn(&FileChange) -> u32| files.iter().map(lines).sum::<u32>();
    let mut total = vec![Span::styled(
        count(files.len(), "file", "files"),
        doc.theme.title(),
    )];
    total.extend(sizes(doc, sum(|file| file.added), sum(|file| file.removed)));
    doc.line(total);
    if changes.is_cut {
        doc.note("There are more files. GitHub doesn't list them all.");
    }
    if files.len() > 1 {
        draw_list(doc, files);
    }
    for file in files {
        doc.gap();
        doc.part(format!("file {}", file.path));
        let path = Span::styled(clean(&file.path), doc.theme.title());
        doc.line_with(Vec::new(), Long::path(path), Vec::new());
        if let Some(old) = &file.old_path {
            doc.note(&format!("Before: {}", clean(old)));
        }
        draw_body(doc, &file.body);
    }
}

/// Every file with its sizes, which start in the same column.
fn draw_list(doc: &mut Doc, files: &[FileChange]) {
    let rows = files.iter().map(|file| {
        let sizes = sizes(doc, file.added, file.removed);
        (clean(&file.path), sizes)
    });
    let rows: Vec<_> = rows.collect();
    let columns = |sizes: &[Span]| sizes.iter().map(Span::width).sum::<usize>();
    let sizes = rows.iter().map(|(_, sizes)| columns(sizes)).max();
    let room = doc.width.saturating_sub(INDENT.len() + sizes.unwrap_or(0));
    // Whole folders are cut, so the longest path may leave some of the room.
    let paths = rows.iter().map(|(path, _)| width(&fit_path(path, room)));
    let most = paths.max().unwrap_or(0);
    for (path, sizes) in rows {
        let missing = most.saturating_sub(width(&fit_path(&path, most)));
        let gap = Span::raw(" ".repeat(missing));
        let path = Long::path(Span::raw(path)).at_most(most);
        let after = [gap].into_iter().chain(sizes).collect();
        doc.line_with(vec![Span::raw(INDENT)], path, after);
    }
}

fn sizes(doc: &Doc, added: u32, removed_lines: u32) -> [Span<'static>; 2] {
    [
        Span::styled(format!("   +{added}"), doc.theme.good()),
        Span::styled(format!(" -{removed_lines}"), removed(doc.theme)),
    ]
}

fn draw_body(doc: &mut Doc, body: &ChangeBody) {
    let why = match body {
        ChangeBody::Rows(hunks) if !hunks.is_empty() => {
            for hunk in hunks {
                draw_hunk(doc, hunk);
            }
            return;
        }
        ChangeBody::OnlyRenamed => "Only the name changed.",
        ChangeBody::TooLarge => "No preview. The change is too large.",
        ChangeBody::Binary => "No preview. The file is binary.",
        ChangeBody::Rows(_) | ChangeBody::NoPatch => "No preview. The file is binary or too large.",
        ChangeBody::Unreadable => "No preview. The answer of GitHub can't be read.",
    };
    doc.note(why);
}

fn draw_hunk(doc: &mut Doc, hunk: &Hunk) {
    doc.note(&code(&hunk.header));
    let mut was_change = false;
    for row in &hunk.lines {
        draw_row(doc, row);
        let is_change = matches!(row.kind, RowKind::Added | RowKind::Removed);
        if let Some(drawn) = doc.rows.last_mut() {
            drawn.starts_change = is_change && !was_change;
        }
        was_change = is_change;
    }
}

fn draw_row(doc: &mut Doc, row: &Row) {
    let (sign, style, number) = match row.kind {
        RowKind::Added => ('+', doc.theme.good(), row.new),
        RowKind::Removed => ('-', removed(doc.theme), row.old),
        RowKind::Same => (' ', Style::new(), row.new),
        RowKind::NoNewline | RowKind::Cut => {
            doc.note(&format!("{}{}", " ".repeat(NUMBER + 1), code(&row.text)));
            return;
        }
    };
    let number = number.map(|number| number.to_string()).unwrap_or_default();
    doc.line(vec![
        doc.dim(format!("{number:>NUMBER$} ")),
        Span::styled(format!("{sign} {}", code(&row.text)), style),
    ]);
}
