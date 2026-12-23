//! What keeps an edited text from being saved, in words for the user.

use thiserror::Error;

use super::placeholder::Placeholder;

/// Why an edited text can't be saved as it is.
#[derive(Clone, Debug, Default, Error, PartialEq, Eq)]
#[error("{}", self.message())]
pub struct EditProblem {
    /// Gone from the text. The user can confirm that.
    pub missing: Vec<Placeholder>,
    /// Changed or made up.
    pub unknown: Vec<String>,
    pub doubled: Vec<Placeholder>,
    /// The lines of table rows with more cells than the first row, counted
    /// from 1. Markdown drops such cells.
    pub wide_rows: Vec<usize>,
    /// The lines of tables that would become plain text, each the one below the
    /// head. There are too many cells.
    pub flat_tables: Vec<usize>,
}

/// How many lines with a problem a message names.
const MOST_NAMED_LINES: usize = 3;

impl EditProblem {
    /// Whether [`super::Editable::close_without`] can solve it.
    pub fn can_be_confirmed(&self) -> bool {
        self.unknown.is_empty()
            && self.doubled.is_empty()
            && self.wide_rows.is_empty()
            && self.flat_tables.is_empty()
    }

    fn message(&self) -> String {
        let names = |all: &[Placeholder]| all.iter().map(ToString::to_string).collect::<Vec<_>>();
        let parts = [
            ("Missing", names(&self.missing)),
            ("Unknown", self.unknown.clone()),
            ("More than once", names(&self.doubled)),
        ];
        let told = parts.iter().filter(|(_, names)| !names.is_empty());
        let mut told: Vec<_> = told
            .map(|(what, names)| format!("{what}: {}.", names.join(", ")))
            .collect();
        if let Some(first) = self.unknown.first() {
            told.push(format!(
                "To keep one as text, put a backslash in front: \\{first}."
            ));
        }
        told.extend(self.wide_row_messages());
        told.extend(self.flat_table_message());
        told.join(" ")
    }

    /// Names the first lines and only counts the others.
    fn wide_row_messages(&self) -> Vec<String> {
        let named = self.wide_rows.iter().take(MOST_NAMED_LINES);
        let named = named
            .map(|line| format!("Line {line} has more cells than the first row of its table."));
        let others = match self.wide_rows.len().saturating_sub(MOST_NAMED_LINES) {
            0 => None,
            1 => Some("So does 1 more line.".into()),
            count => Some(format!("So do {count} more lines.")),
        };
        let hint =
            (!self.wide_rows.is_empty()).then(|| "For a sign inside a cell, write \\|.".into());
        named.chain(others).chain(hint).collect()
    }

    fn flat_table_message(&self) -> Option<String> {
        let named = self.flat_tables.iter().take(MOST_NAMED_LINES);
        let named: Vec<_> = named.map(ToString::to_string).collect();
        let named = named.join(", ");
        let tables = match self.flat_tables.len() {
            0 => return None,
            1 => format!("The table in line {named}"),
            count if count > MOST_NAMED_LINES => {
                let others = count - MOST_NAMED_LINES;
                format!("The tables in lines {named} and {others} more")
            }
            _ => format!("The tables in lines {named}"),
        };
        Some(format!(
            "{tables} would become plain text, because there are too many cells. \
             Split a large table, or shorten long lines of |."
        ))
    }
}
