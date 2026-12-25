//! The weakened checks that the user has accepted.

use super::code::{block, line, span};
use crate::domain::weakened::{
    Agreed, ControlFile, Controls, LinePart, SeenChange, WeakChange, Weakened,
};

const START: &str = "### Weakened checks\n\nThis branch changes what is checked. \
    The person who started the agent has accepted each of these changes.\n";
/// If the list got lost. Without a word, it would look as if there were none.
const UNKNOWN: &str = "### Weakened checks\n\ncruisectl couldn't read which weakened checks were \
    accepted. Look at every change of a test and of a file that controls the checks.\n";
const NOT_SHOWN: &str = "Too long to show here. Look at the changed files.\n";
/// How many characters all of them may have. GitHub takes 65,536 for the whole
/// description, and there is more in it.
const MOST: usize = 20_000;
/// The same for the lines of one change.
const MOST_OF_ONE: usize = 4_000;
/// The same for what is said about its files before their lines.
const MOST_SAID: usize = 4_000;
/// The same for their names in its first line.
const MOST_NAMES: usize = 1_000;

/// `None` if there are none, but `seen` is `None` if nobody knows them. The same changes always give the same text, or a look
/// couldn't tell later whether it has arrived.
pub fn accepted(seen: Option<&[SeenChange]>) -> Option<String> {
    let Some(seen) = seen else {
        return Some(UNKNOWN.into());
    };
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
            WeakChange::Check(weak) => (title_of(weak), shown(vec![part_of(weak)], 0)),
            WeakChange::Controls(controls) => {
                let parts = controls.files.iter().map(part_of_file).collect();
                (title_of_files(controls), shown(parts, controls.more))
            }
        };
        let reason = span(&agreed.reason);
        Self {
            head: format!("\n**{title}**\n\nAccepted because: {reason}\n\n"),
            body: block(&lines),
        }
    }
}

/// What there is to show about one file.
struct Part {
    /// Sentences of ours.
    said: Vec<String>,
    /// Lines of the file, each with its mark.
    lines: Vec<(char, String)>,
    /// How many more old and new ones there are.
    hidden: [usize; 2],
}

fn size_of(lines: &[(char, String)]) -> usize {
    lines.iter().map(|(_, line)| size(line) + 1).sum()
}

/// First all files are named, as far as there is some place. Then their lines share the
/// rest, so that a large file doesn't hide the others.
fn shown(mut parts: Vec<Part>, more: usize) -> Vec<String> {
    let mut left = MOST_SAID;
    let fits = parts.iter().take_while(|part| {
        let said: usize = part.said.iter().map(|line| size(line) + 1).sum();
        let rest = left.checked_sub(said);
        left = rest.unwrap_or_default();
        rest.is_some()
    });
    let fits = fits.count().max(1);
    let more = more + parts.len().saturating_sub(fits);
    parts.truncate(fits);
    // The small ones first, since what they don't need is for the others.
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by_key(|at| size_of(&parts[*at].lines));
    let mut left = MOST_OF_ONE;
    for (done, at) in order.iter().enumerate() {
        let share = left / (order.len() - done);
        left -= parts[*at].cut_to(share);
    }
    let mut lines: Vec<String> = Vec::new();
    for part in parts {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.extend(part.written());
    }
    if more > 0 {
        let files = if more == 1 {
            "file doesn't"
        } else {
            "files don't"
        };
        lines.extend([String::new(), format!("{more} more {files} fit here.")]);
    }
    lines
}

impl Part {
    /// Keeps as many lines as fit, and returns how much they take.
    fn cut_to(&mut self, most: usize) -> usize {
        let mut taken = 0;
        let fits = self.lines.iter().take_while(|(_, line)| {
            let is_in = taken + size(line) < most;
            taken += if is_in { size(line) + 1 } else { 0 };
            is_in
        });
        let fits = fits.count();
        for (mark, _) in self.lines.drain(fits..) {
            match mark {
                '-' => self.hidden[0] += 1,
                '+' => self.hidden[1] += 1,
                _ => {}
            }
        }
        taken
    }

    fn written(self) -> Vec<String> {
        let hidden = self.hidden.iter().zip(["old", "new"]);
        let hidden = hidden.filter(|(count, _)| **count > 0);
        let hidden: Vec<String> = hidden
            .map(|(count, side)| {
                let lines = if *count == 1 { "line" } else { "lines" };
                format!("{count} more {side} {lines}")
            })
            .collect();
        let hidden =
            (!hidden.is_empty()).then(|| format!("Not shown here: {}.", hidden.join(" and ")));
        let lines = self.lines.into_iter().map(|(_, line)| line);
        self.said.into_iter().chain(lines).chain(hidden).collect()
    }
}

fn title_of(weak: &Weakened) -> String {
    let path = span(&weak.path);
    let line = weak.line.map(|line| format!(", line {line}"));
    path + &line.unwrap_or_default()
}

fn title_of_files(controls: &Controls) -> String {
    let mut left = MOST_NAMES;
    let names = controls.files.iter().map(|file| span(&file.path));
    let names: Vec<String> = names
        .enumerate()
        .take_while(|(at, name)| {
            let rest = left.checked_sub(size(name));
            left = rest.unwrap_or_default();
            *at == 0 || rest.is_some()
        })
        .map(|(_, name)| name)
        .collect();
    let all = controls.files.len() + controls.more;
    let more = match all.saturating_sub(names.len()) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let names = names.join(", ");
    match all {
        1 => names,
        count => format!("{count} files that control the checks: {names}{more}"),
    }
}

fn part_of(weak: &Weakened) -> Part {
    let side = |mark: char, text: &str| -> Vec<(char, String)> {
        let lines = text.split('\n').filter(|_| !text.is_empty());
        lines.map(|text| marked(mark, &line(text))).collect()
    };
    Part {
        said: vec![line(&weak.words)],
        lines: [side('-', &weak.was), side('+', &weak.now)].concat(),
        hidden: [0; 2],
    }
}

fn part_of_file(file: &ControlFile) -> Part {
    let mut said = vec![format!("File: {}", line(&file.path))];
    let before = file.old_path.as_deref();
    said.extend(before.map(|path| format!("Before: {}", line(path))));
    said.extend(file.words.iter().map(|words| line(words)));
    let mut lines = Vec::new();
    for changed in &file.lines {
        if let Some(below) = &changed.below {
            lines.push(marked(' ', &joined(below)));
        }
        let mark = if changed.is_new { '+' } else { '-' };
        lines.push(marked(mark, &joined(&changed.parts)));
    }
    Part {
        said,
        lines,
        hidden: [file.hidden_old, file.hidden_new],
    }
}

/// A line of a file. No sentence of ours begins with such a mark.
fn marked(mark: char, text: &str) -> (char, String) {
    (mark, format!("{mark} {text}").trim_end().to_string())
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
