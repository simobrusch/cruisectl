//! The changed files of a pull request.

use std::collections::BTreeSet;

use ratatui::text::Span;

use super::Context;
use super::diff;
use super::doc::{About, Doc, removed};
use super::shorten::{Long, fit_path};
use super::words::count;
use crate::domain::{ChangeKind, Changes, FileChange, LineRemark, Pr, ReviewDraft, Subject};
use crate::ui::forms::review::place;
use crate::ui::screens::looks::Looks;
use crate::ui::text::{clean, width};

const INDENT: &str = "  ";
const OPEN: &str = "▾ ";
const FOLDED: &str = "▸ ";

/// What is the user's own in here.
pub struct Reader<'a> {
    /// The paths of the files that show only their names.
    pub folded: Option<&'a BTreeSet<String>>,
    /// The notes that nobody else has seen.
    pub draft: Option<&'a ReviewDraft>,
}

pub fn draw(doc: &mut Doc, pr: &Pr, looks: &Looks, reader: &Reader, context: &Context) {
    let at = Subject::Changes(pr.id.clone());
    if let Some((state, style)) = looks.state(&at, context.now, context.theme) {
        doc.wrapped(Span::raw(""), &state, style);
        doc.gap();
    }
    if let Some(changes) = looks.changes(&pr.id) {
        let is_folded =
            |file: &FileChange| reader.folded.is_some_and(|all| all.contains(&file.path));
        // They may be about an older commit.
        let draft = reader.draft.cloned().map(|draft| draft.moved_to(changes));
        let (notes, lost) = draft
            .map(|draft| (draft.lines, draft.lost))
            .unwrap_or_default();
        draw_lost(doc, &lost);
        draw_files(doc, changes, &notes, is_folded);
    }
}

/// Where the name of a file stands above its lines.
pub fn part(file: &FileChange) -> String {
    format!("file {}", file.path)
}

/// Notes that no line here belongs to.
fn draw_lost(doc: &mut Doc, lost: &[LineRemark]) {
    if lost.is_empty() {
        return;
    }
    doc.prose_note(
        "These notes of yours have no line here any more. Your next review can take them into \
         its text.",
    );
    for note in lost {
        diff::draw_note(doc, &format!("{}: ", place(note)), &note.body);
    }
    doc.gap();
}

fn draw_files(
    doc: &mut Doc,
    changes: &Changes,
    notes: &[LineRemark],
    is_folded: impl Fn(&FileChange) -> bool,
) {
    let files = &changes.files;
    if files.is_empty() && changes.is_cut {
        doc.prose_note(
            "GitHub listed no files, but there are some. \
             Open the pull request in the browser to see them.",
        );
        return;
    }
    if files.is_empty() {
        doc.note("No changed files.");
        return;
    }
    let sum = |lines: fn(&FileChange) -> u32| {
        let lines = files.iter().map(|file| u64::from(lines(file)));
        lines.sum::<u64>()
    };
    let mut total = vec![Span::styled(
        count(files.len(), "file", "files"),
        doc.theme.title(),
    )];
    total.extend(sizes(doc, sum(|file| file.added), sum(|file| file.removed)));
    doc.line(total);
    if changes.is_cut {
        doc.prose_note(
            "There are more files. Open the pull request in the browser to see them all.",
        );
    }
    if files.len() > 1 {
        draw_list(doc, files);
    }
    for (index, file) in files.iter().enumerate() {
        doc.gap();
        doc.part(part(file));
        let is_folded = is_folded(file);
        draw_name(doc, file, is_folded);
        doc.about(About::File(index));
        if is_folded {
            continue;
        }
        if let Some(old) = &file.old_path {
            doc.note(&format!("Before: {}", clean(old)));
        }
        diff::draw(doc, index, file, notes);
    }
}

/// The name, what happened to the file, and its size if no lines follow.
fn draw_name(doc: &mut Doc, file: &FileChange, is_folded: bool) {
    let mark = Span::raw(if is_folded { FOLDED } else { OPEN });
    let path = Span::styled(clean(&file.path), doc.theme.title());
    let word = match file.kind {
        ChangeKind::Added => "   new",
        ChangeKind::Removed => "   deleted",
        ChangeKind::Renamed => "   renamed",
        ChangeKind::Copied => "   copied",
        ChangeKind::Modified | ChangeKind::Other => "",
    };
    let word = (!word.is_empty()).then(|| doc.dim(word));
    let sizes = is_folded.then(|| sizes(doc, file.added.into(), file.removed.into()));
    let after = word.into_iter().chain(sizes.into_iter().flatten());
    doc.line_with(vec![mark], Long::path(path), after.collect());
}

/// Every file with its sizes, which start in the same column.
fn draw_list(doc: &mut Doc, files: &[FileChange]) {
    let rows = files.iter().map(|file| {
        let sizes = sizes(doc, file.added.into(), file.removed.into());
        (clean(&file.path), sizes)
    });
    let rows: Vec<_> = rows.collect();
    let columns = |sizes: &[Span]| sizes.iter().map(Span::width).sum::<usize>();
    let sizes = rows.iter().map(|(_, sizes)| columns(sizes)).max();
    let room = doc.width.saturating_sub(INDENT.len() + sizes.unwrap_or(0));
    // Whole folders are cut, so the longest path may leave some of the room.
    let paths = rows.iter().map(|(path, _)| width(&fit_path(path, room)));
    let most = paths.max().unwrap_or(0);
    for (index, (path, sizes)) in rows.into_iter().enumerate() {
        let missing = most.saturating_sub(width(&fit_path(&path, most)));
        let gap = Span::raw(" ".repeat(missing));
        let path = Long::path(Span::raw(path)).at_most(most);
        let after = [gap].into_iter().chain(sizes).collect();
        doc.line_with(vec![Span::raw(INDENT)], path, after);
        doc.about(About::Listed(index));
    }
}

fn sizes(doc: &Doc, added: u64, removed_lines: u64) -> [Span<'static>; 2] {
    [
        Span::styled(format!("   +{added}"), doc.theme.good()),
        Span::styled(format!(" -{removed_lines}"), removed(doc.theme)),
    ]
}
