//! Text of an agent or its program, safe to show and not too long.

use serde_json::Value;

use crate::ai::with_texts;
use crate::clean::{clean, clean_lines};

/// In bytes.
pub(super) const MOST_WORDS: usize = 64 * 1024;
/// In bytes, for a name.
const MOST_NAME: usize = 200;

/// All that an agent says in a step. The first words are kept, the rest is
/// only counted.
#[derive(Clone, Default)]
pub(super) struct Words {
    text: String,
    /// In bytes.
    left_out: usize,
}

impl Words {
    pub fn of(text: &str) -> Self {
        let mut words = Self::default();
        words.add(text);
        words
    }

    /// Adds a paragraph and returns what can be shown of it.
    pub fn add(&mut self, text: &str) -> String {
        let text = text.trim();
        let kept = start_of(text, MOST_WORDS);
        let shown = clean_lines(kept);
        let gap = if self.text.is_empty() { "" } else { "\n\n" };
        let room = MOST_WORDS.saturating_sub(self.text.len() + gap.len());
        let fitting = start_of(&shown, room);
        if !fitting.is_empty() {
            self.text.push_str(gap);
            self.text.push_str(fitting);
        }
        let left_out = text.len() - kept.len() + shown.len() - fitting.len();
        self.left_out = self.left_out.saturating_add(left_out);
        shown
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The words, and how much is missing.
    pub fn text(&self) -> String {
        match self.left_out {
            0 => self.text.clone(),
            left_out => format!("{}\n\n[{left_out} more bytes left out]", self.text),
        }
    }
}

/// A name in one line.
pub(super) fn name(text: &str) -> String {
    let kept = start_of(text, MOST_NAME);
    let end = if kept.len() < text.len() { "…" } else { "" };
    format!("{}{end}", clean(kept).trim())
}

/// Only what belongs into a name of a program, a tool or a version.
pub(super) fn identifier(text: &str, most: usize) -> String {
    let is_allowed = |c: &char| c.is_ascii_alphanumeric() || "_-.:".contains(*c);
    start_of(text, most).chars().filter(is_allowed).collect()
}

/// All texts of an answer, safe to show.
pub(super) fn shown(value: &Value) -> Value {
    with_texts(value, clean_lines)
}

/// A text for an agent, without characters that could hide something from the
/// user. Tabs stay, since they matter in code.
pub(super) fn readable(text: &str) -> String {
    let parts = text.split('\t').map(clean_lines);
    parts.collect::<Vec<_>>().join("\t")
}

/// As much of the start as fits, in bytes.
pub(crate) fn start_of(text: &str, most: usize) -> &str {
    let mut end = text.len().min(most);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_words_stay_and_the_rest_is_counted() {
        let mut words = Words::default();

        assert_eq!(words.add(" First.\n"), "First.");
        words.add(&"ä".repeat(MOST_WORDS));
        words.add("Last.");

        let text = words.text();
        assert!(text.starts_with("First.\n\nää"), "{}", &text[..20]);
        // Of 131,077 bytes there was room for 65,528.
        assert!(text.ends_with("ä\n\n[65549 more bytes left out]"));
        assert!(text.len() < MOST_WORDS + 100);
    }

    #[test]
    fn words_cannot_control_the_terminal() {
        let mut words = Words::default();

        let shown = words.add("a\u{1b}[31m\u{202e}\nb");

        assert_eq!(shown, "a[31m\nb");
        assert_eq!(words.text(), shown);
    }

    #[test]
    fn a_name_is_one_short_line() {
        assert_eq!(name("Read\n\u{1b}]0;x"), "Read ]0;x");
        assert_eq!(name(&"ü".repeat(500)), format!("{}…", "ü".repeat(100)));
    }

    #[test]
    fn an_agent_gets_tabs_but_nothing_hidden() {
        let shown = readable("+\tif a {\u{200b}\n+\t\tb");

        assert_eq!(shown, "+\tif a {\n+\t\tb");
    }
}
