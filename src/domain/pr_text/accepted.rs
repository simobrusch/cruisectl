//! The weakened checks that the user has accepted.

use super::code::{block, line, span};
use crate::domain::weakened::{Agreed, ControlFile, LinePart, SeenChange, WeakChange, Weakened};

const START: &str = "### Weakened checks\n\nThis branch changes what is checked. \
    The person who started the agent has accepted each of these changes.\n";
const NOT_SHOWN: &str = "Too long to show here. Look at the changed files.\n";
/// How many characters all of them may have. GitHub takes 65,536 for the whole
/// description, and there is more in it.
const MOST: usize = 20_000;
/// The same for the lines of one change.
const MOST_OF_ONE: usize = 4_000;
/// How many files of one change stand in its first line.
const MOST_NAMES: usize = 3;

/// `None` if there are none. The same changes always give the same text, or a look
/// couldn't tell later whether it has arrived.
pub fn accepted(seen: &[SeenChange]) -> Option<String> {
    let entries = seen.iter().filter_map(|seen| {
        let agreed = seen.agreed.as_ref()?;
        Some(Entry::new(&seen.change, agreed))
    });
    let mut entries: Vec<Entry> = entries.collect();
    if entries.is_empty() {
        return None;
    }
    // First all of them get their place, and then their lines as long as there is some.
    let mut left = MOST;
    let mut fits = 0;
    for entry in &entries {
        let size = size(&entry.head) + size(NOT_SHOWN);
        if size > left {
            break;
        }
        left -= size;
        fits += 1;
    }
    let rest = entries.split_off(fits);
    let mut text = START.to_string();
    for entry in &entries {
        text += &entry.head;
        let size = size(&entry.body);
        if size <= left {
            left -= size;
            text += &entry.body;
        } else {
            text += NOT_SHOWN;
        }
    }
    Some(match rest.len() {
        0 => text,
        more => format!("{text}\nThere are {more} more, which don't fit here.\n"),
    })
}

fn size(text: &str) -> usize {
    text.chars().count()
}

/// One change, with an empty line before it.
struct Entry {
    /// What it is about, and the reason.
    head: String,
    body: String,
}

impl Entry {
    fn new(change: &WeakChange, agreed: &Agreed) -> Self {
        let (title, lines) = match change {
            WeakChange::Check(weak) => (title_of(weak), lines_of(weak)),
            WeakChange::Controls(controls) => {
                let files: Vec<_> = controls.files.iter().map(lines_of_file).collect();
                (title_of_files(&controls.files), files.join(&String::new()))
            }
        };
        let reason = span(&agreed.reason);
        Self {
            head: format!("\n**{title}**\n\nAccepted because: {reason}\n\n"),
            body: block(&shortened(lines)),
        }
    }
}

/// As many lines as fit, and how many more there are.
fn shortened(mut lines: Vec<String>) -> Vec<String> {
    let mut left = MOST_OF_ONE;
    let fits = lines.iter().take_while(|line| {
        let rest = left.checked_sub(size(line) + 1);
        left = rest.unwrap_or_default();
        rest.is_some()
    });
    let rest = lines.split_off(fits.count());
    if !rest.is_empty() {
        lines.push(format!("{} more lines don't fit here.", rest.len()));
    }
    lines
}

fn title_of(weak: &Weakened) -> String {
    let path = span(&weak.path);
    let line = weak.line.map(|line| format!(", line {line}"));
    path + &line.unwrap_or_default()
}

fn title_of_files(files: &[ControlFile]) -> String {
    let names = files.iter().take(MOST_NAMES).map(|file| span(&file.path));
    let names = names.collect::<Vec<_>>().join(", ");
    let more = match files.len().saturating_sub(MOST_NAMES) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    match files.len() {
        1 => names,
        count => format!("{count} files that control the checks: {names}{more}"),
    }
}

fn lines_of(weak: &Weakened) -> Vec<String> {
    let side = |mark: char, text: &str| -> Vec<String> {
        let lines = text.split('\n').filter(|_| !text.is_empty());
        lines.map(|text| marked(mark, &line(text))).collect()
    };
    let words = vec![line(&weak.words)];
    [words, side('-', &weak.was), side('+', &weak.now)].concat()
}

fn lines_of_file(file: &ControlFile) -> Vec<String> {
    let mut lines = vec![format!("File: {}", line(&file.path))];
    let before = file.old_path.as_deref();
    lines.extend(before.map(|path| format!("Before: {}", line(path))));
    lines.extend(file.words.iter().map(|words| line(words)));
    for changed in &file.lines {
        if let Some(below) = &changed.below {
            lines.push(marked(' ', &joined(below)));
        }
        let mark = if changed.is_new { '+' } else { '-' };
        lines.push(marked(mark, &joined(&changed.parts)));
    }
    let hidden = [(file.hidden_old, "old"), (file.hidden_new, "new")];
    let hidden = hidden.iter().filter(|(count, _)| *count > 0);
    let hidden: Vec<String> = hidden
        .map(|(count, side)| {
            let lines = if *count == 1 { "line" } else { "lines" };
            format!("{count} more {side} {lines}")
        })
        .collect();
    if !hidden.is_empty() {
        lines.push(format!("Not shown here: {}.", hidden.join(" and ")));
    }
    lines
}

/// A line of a file. No sentence of ours begins with such a mark.
fn marked(mark: char, text: &str) -> String {
    format!("{mark} {text}").trim_end().to_string()
}

fn joined(parts: &[LinePart]) -> String {
    let part = |part: &LinePart| match part.skipped {
        0 => line(&part.text),
        1 => format!(" [1 character] {}", line(&part.text)),
        skipped => format!(" [{skipped} characters] {}", line(&part.text)),
    };
    parts.iter().map(part).collect()
}

#[cfg(test)]
#[path = "accepted_tests.rs"]
mod tests;
