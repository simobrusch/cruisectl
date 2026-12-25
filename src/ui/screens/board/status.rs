//! The last lines of a card: the person and the facts, packed into few lines.

use ratatui::text::{Line, Span};

use super::facts::Fact;
use crate::ui::text::{fit, width, wrap};
use crate::ui::theme::Theme;

const USUAL_LINES: usize = 2;
const MOST_LINES: usize = 3;
const SEPARATOR: &str = " · ";
/// A person's name is never cut to less than this.
const LEAST_NAME_WIDTH: usize = 5;

/// To save lines, the name is shortened first. Then the least important facts
/// are left out, but never one that needs attention: rather than that, the card
/// grows. Without a person it says so in full.
pub(super) fn lines(
    person: Option<&str>,
    facts: &[Fact],
    theme: Theme,
    room: usize,
) -> Vec<Line<'static>> {
    let names = match person {
        Some(person) => {
            let first = person.split(' ').next().unwrap_or_default();
            // Some write "Weber, Maximilian".
            let first = first.trim_end_matches(',');
            vec![
                fit(person, room),
                fit(first, room),
                fit(first, LEAST_NAME_WIDTH.min(room)),
            ]
        }
        None => vec![fit("Unassigned", room)],
    };
    let packed = |name: &str, facts: &[Fact]| pack(name, facts, theme, room);
    let fitting = facts.iter().cloned().map(|fact| match fact.narrow {
        Some(narrow) if width(&fact.text) > room => Fact {
            text: narrow,
            narrow: None,
            ..fact
        },
        _ => fact,
    });
    let mut facts: Vec<Fact> = fitting.collect();
    loop {
        for limit in [USUAL_LINES, MOST_LINES] {
            let mut options = names.iter().map(|name| packed(name, &facts));
            if let Some(lines) = options.find(|lines| lines.len() <= limit) {
                return lines;
            }
        }
        match facts.iter().rposition(|fact| !fact.needs_attention) {
            Some(index) => facts.remove(index),
            None => {
                let shortest = names.last().map(String::as_str).unwrap_or_default();
                return packed(shortest, &facts);
            }
        };
    }
}

/// Puts each fact on the first line with room for it. One that is wider than
/// the card gets lines of its own, which it shares with no other fact.
fn pack(name: &str, facts: &[Fact], theme: Theme, room: usize) -> Vec<Line<'static>> {
    let name = Line::from(Span::styled(name.to_string(), theme.dim()));
    // The lines, and whether they may take another fact.
    let mut lines = vec![(name, true)];
    for fact in facts {
        let needed = width(SEPARATOR) + width(&fact.text);
        let has_room = |line: &Line| line.width() + needed <= room;
        match lines
            .iter_mut()
            .find(|(line, is_open)| *is_open && has_room(line))
        {
            Some((line, _)) => {
                line.push_span(Span::styled(SEPARATOR, theme.dim()));
                line.push_span(Span::styled(fact.text.clone(), fact.style));
            }
            None => {
                let parts = wrap(&fact.text, room);
                let is_whole = parts.len() == 1;
                let line = |part| (Line::from(Span::styled(part, fact.style)), is_whole);
                lines.extend(parts.into_iter().map(line));
            }
        }
    }
    lines.into_iter().map(|(line, _)| line).collect()
}
