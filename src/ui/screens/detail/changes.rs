//! The changed files with their diffs.

use ratatui::style::Style;
use ratatui::text::Span;

use super::doc::{Doc, code, removed};
use super::shorten::{Long, fit_path};
use super::words::count;
use crate::domain::{FileChange, Pr};
use crate::ui::text::{clean, width};

/// The columns of a line number.
const NUMBER: usize = 4;
const INDENT: &str = "  ";

pub fn draw(doc: &mut Doc, pr: &Pr) {
    if pr.files.is_empty() {
        doc.note("No changed files.");
        return;
    }
    let sum = |lines: fn(&FileChange) -> u32| pr.files.iter().map(lines).sum::<u32>();
    let mut total = vec![Span::styled(
        count(pr.files.len(), "file", "files"),
        doc.theme.title(),
    )];
    total.extend(sizes(doc, sum(|file| file.added), sum(|file| file.removed)));
    doc.line(total);
    if pr.files.len() > 1 {
        draw_list(doc, &pr.files);
    }
    for file in &pr.files {
        doc.gap();
        doc.part(format!("file {}", file.path));
        let path = Span::styled(clean(&file.path), doc.theme.title());
        doc.line_with(Vec::new(), Long::path(path), Vec::new());
        draw_patch(doc, &file.patch);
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

/// The numbers of the next lines in the old and the new file.
#[derive(Default)]
struct Numbers {
    old: Option<u32>,
    new: Option<u32>,
}

impl Numbers {
    /// From a header such as `@@ -38,3 +38,10 @@ fn send()`.
    fn of_hunk(header: &str) -> Self {
        let number = |sign| {
            let ranges = header.split("@@").nth(1)?;
            let range = ranges.split_whitespace().find_map(|r| r.strip_prefix(sign));
            range?.split(',').next()?.parse().ok()
        };
        Self {
            old: number('-'),
            new: number('+'),
        }
    }
}

fn take(number: &mut Option<u32>) -> Option<u32> {
    let taken = *number;
    *number = taken.and_then(|number| number.checked_add(1));
    taken
}

fn draw_patch(doc: &mut Doc, patch: &str) {
    if patch.trim().is_empty() {
        doc.note("No preview. The file is binary or too large.");
        return;
    }
    let mut numbers = Numbers::default();
    let mut was_change = false;
    for line in patch.lines() {
        let is_change = line.starts_with(['+', '-']);
        if line.starts_with("@@") {
            numbers = Numbers::of_hunk(line);
            doc.note(&code(line));
        } else if line.starts_with('\\') {
            doc.note(&format!("{}{}", " ".repeat(NUMBER + 1), code(line)));
        } else {
            draw_line(doc, line, &mut numbers);
        }
        if let Some(row) = doc.rows.last_mut() {
            row.starts_change = is_change && !was_change;
        }
        was_change = is_change;
    }
}

fn draw_line(doc: &mut Doc, line: &str, numbers: &mut Numbers) {
    let (sign, style, number) = match line.chars().next() {
        Some('+') => ('+', doc.theme.good(), take(&mut numbers.new)),
        Some('-') => ('-', removed(doc.theme), take(&mut numbers.old)),
        _ => {
            take(&mut numbers.old);
            (' ', Style::new(), take(&mut numbers.new))
        }
    };
    let text = line.strip_prefix(sign).unwrap_or(line);
    let number = number.map(|number| number.to_string()).unwrap_or_default();
    doc.line(vec![
        doc.dim(format!("{number:>NUMBER$} ")),
        Span::styled(format!("{sign} {}", code(text)), style),
    ]);
}
