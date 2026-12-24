//! What a command says about the words in it.

use super::reading::file_name;

/// Stands for a part of a path that only the run knows.
pub(super) const VARIABLE: char = '$';

/// Which programs run in this line, or in the lines that it goes on from.
#[derive(Default)]
pub(super) struct Runs {
    cargo: Cargo,
    /// Whether `go run` is in it.
    pub go: bool,
    goes_on: bool,
}

#[derive(Default, PartialEq)]
enum Cargo {
    #[default]
    No,
    Named,
    Runs,
}

impl Runs {
    pub fn start(&mut self, line: &str) {
        if !self.goes_on {
            *self = Self::default();
        }
        // An alias of Cargo.
        let starts = ["\"run ", "\"run\"", "'run ", "'run'"];
        if starts.iter().any(|run| line.contains(run)) {
            self.cargo = Cargo::Runs;
        }
        self.go |= line.contains("go run ");
        self.goes_on = line.trim_end().ends_with('\\');
    }

    pub fn see(&mut self, word: &str) {
        self.cargo = match (&self.cargo, word) {
            // `cargo nextest run` only tests a folder.
            (Cargo::Named, "nextest") => Cargo::No,
            (Cargo::Named, "r" | "run") => Cargo::Runs,
            (Cargo::No, _) if file_name(word) == "cargo" => Cargo::Named,
            _ => return,
        };
    }

    /// Whether Cargo runs a program, and doesn't only test it.
    pub fn cargo(&self) -> bool {
        self.cargo == Cargo::Runs
    }
}

/// The line with a [`VARIABLE`] for each variable, whatever the syntax: a shell, make,
/// just, GitHub or Windows. `None` if it has none.
pub(super) fn with_variables(line: &str) -> Option<String> {
    let mut text = String::new();
    let (mut rest, mut has_ends) = (line, true);
    while let Some(at) = rest.find(['$', '%', '{']) {
        text += &rest[..at];
        rest = &rest[at..];
        let (end, is_variable) = variable(rest, &mut has_ends);
        let start = &rest[..end];
        rest = &rest[end..];
        if !is_variable {
            text += start.trim_matches(VARIABLE);
            continue;
        }
        // As in `tools/"$TASK"`.
        if text.ends_with("/\"") {
            text.pop();
        }
        if !text.ends_with(VARIABLE) {
            text.push(VARIABLE);
        }
    }
    text.contains(VARIABLE).then(|| text + rest)
}

/// How long the start of the text is that belongs together, and whether it is a
/// variable. If one has no end, no later one is looked for, so that the time stays in
/// line with the size.
fn variable(text: &str, has_ends: &mut bool) -> (usize, bool) {
    for (start, end) in [("${{", "}}"), ("{{", "}}"), ("${", "}"), ("$(", ")")] {
        if text.starts_with(start) {
            let found = if *has_ends { text.find(end) } else { None };
            *has_ends &= found.is_some();
            return (found.map_or(start.len(), |at| at + end.len()), true);
        }
    }
    let length = |text: &str| {
        let is_other = |c: char| !c.is_ascii_alphanumeric() && c != '_';
        text.find(is_other).unwrap_or(text.len())
    };
    if let Some(name) = text.strip_prefix('%') {
        let end = length(name);
        let is_closed = end > 0 && name[end..].starts_with('%');
        return if is_closed {
            (end + 2, true)
        } else {
            (1, false)
        };
    }
    // Make writes the variables of the shell with two of them.
    let name = text.trim_start_matches('$');
    let start = text.len() - name.len();
    match length(name) {
        0 if start > 0 && name.starts_with(['@', '*', '?', '#']) => (start + 1, true),
        0 => (start.max(1), false),
        end => (start + end, start > 0),
    }
}
