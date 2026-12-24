//! What to ask before something happens with a terminal.
//!
//! Texts and addresses come from programs, so the user sees all of them, with a
//! name for each sign that would be hidden.

use uuid::Uuid;

use super::pane_input::{amount, judged};
use super::questions::{Answer, Question};
use crate::terminal::{link_host, shown_paste};
use crate::ui::text::clean;

impl Question {
    /// For a program that would take each line for Enter, or a text with signs
    /// that nobody can see.
    pub fn paste(text: String) -> Self {
        let shown = shown_paste(&text);
        let lines: Vec<String> = shown.lines().map(clean).collect();
        let is_odd = shown.contains("<U+");
        let first = match (lines.len(), is_odd) {
            (_, true) => "Paste this text? It has hidden signs, shown as <U+...>.".into(),
            (lines, _) => format!("Paste {lines} lines? The program may run each of them at once."),
        };
        Self::new(with_text(first, lines), Answer::Paste(text))
            .needs_reading(is_odd)
            .after_no("Nothing was pasted.")
    }

    pub fn copy(session: Uuid, name: &str, text: String) -> Self {
        let (lines, is_odd) = judged(&text);
        let first = format!(
            "May {name} put texts into your clipboard until it ends? The first has {}:",
            amount(&text)
        );
        Self::new(with_text(first, lines), Answer::Copy(session, text))
            .needs_reading(is_odd)
            .after_no("The clipboard stays as it is.")
    }

    /// `None` if it isn't an address of the web.
    pub fn link(address: String) -> Option<Self> {
        let host = link_host(&address)?;
        let (lines, _) = judged(&address);
        let mut paragraphs = vec![format!("Open a page of {} in the browser?", clean(&host))];
        paragraphs.push(String::new());
        paragraphs.extend(lines);
        Some(Self::new(paragraphs, Answer::Link(address)))
    }

    pub fn stop(session: Uuid, name: &str) -> Self {
        let paragraphs = vec![
            format!("Stop {name}?"),
            "Everything that it has started ends as well.".into(),
        ];
        Self::new(paragraphs, Answer::Stop(session)).needs_reading(false)
    }
}

fn with_text(first: String, lines: Vec<String>) -> Vec<String> {
    let mut paragraphs = vec![first, String::new()];
    paragraphs.extend(lines);
    paragraphs
}
