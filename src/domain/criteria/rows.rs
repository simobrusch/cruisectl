//! The lines of a text as far as they matter for scenarios.

use super::content::has_titles;
use super::page::Line;
use super::steps::{Step, Word, is_skipped, word, word_in_code};
use super::titles::{Kind, text_of};
use crate::domain::{Block, Span, valid_line, valid_row};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowKind {
    Title(Word),
    Step(Step),
    Text,
    Table,
    Code,
    /// Nothing goes on after it.
    Stop,
}

pub(super) struct Row {
    /// The line it is in.
    pub at: usize,
    pub frame: usize,
    pub kind: RowKind,
    pub text: String,
    /// Of an entry of a list.
    pub depth: Option<u8>,
    /// Whether it belongs to the paragraph, entry or code of the row before.
    pub goes_on: bool,
}

pub(super) fn rows_of(line: &Line, at: usize, frame: usize) -> Vec<Row> {
    let row = |kind, text: String| Row {
        at,
        frame,
        kind,
        text,
        depth: None,
        goes_on: false,
    };
    let title = |text: String| match word(&text) {
        Some(word) if !matches!(word, Word::Step(_)) => row(RowKind::Title(word), text),
        _ => row(RowKind::Stop, text),
    };
    match &*line.block {
        Block::Heading(_, spans) => vec![title(text_of(spans))],
        Block::Expand { title: name, .. } => vec![title(name.clone())],
        Block::Paragraph(spans) => match line.title {
            None => texts(&row(RowKind::Text, valid_line(spans))),
            Some(Kind::Unknown) => {
                let text = text_of(spans);
                let is_known = word(&text).is_some();
                let kind = if is_known {
                    RowKind::Text
                } else {
                    RowKind::Stop
                };
                texts(&row(kind, text))
            }
            Some(_) => vec![title(text_of(spans))],
        },
        Block::Item {
            depth,
            marker,
            spans,
        } => texts(&Row {
            depth: Some(*depth),
            goes_on: marker.is_empty(),
            ..row(RowKind::Text, valid_line(spans))
        }),
        Block::Table(cells) => {
            if let Some(steps) = steps_of(cells) {
                let row = |(number, (kind, text))| Row {
                    goes_on: number > 0,
                    ..row(kind, text)
                };
                return steps.into_iter().enumerate().map(row).collect();
            }
            let rows = cells.iter().map(|cells| valid_row(cells));
            let rows: Vec<_> = rows.filter(|text| !text.is_empty()).collect();
            vec![row(RowKind::Table, rows.join("\n"))]
        }
        Block::Code { text, .. } => vec![row(RowKind::Code, text.trim().into())],
        _ => vec![row(RowKind::Stop, String::new())],
    }
}

/// The rows of a table that has one step or title of a scenario in each.
fn steps_of(rows: &[Vec<Vec<Span>>]) -> Option<Vec<(RowKind, String)>> {
    let text = |row: &Vec<Vec<Span>>| {
        let cells = row.iter().map(|cell| valid_line(cell));
        let cells = cells.filter(|cell| !cell.trim().is_empty());
        // The first one can have a number.
        let cells = cells.skip_while(|cell| !cell.contains(char::is_alphabetic));
        cells.collect::<Vec<_>>().join(" ")
    };
    let rows = &rows[usize::from(has_titles(rows))..];
    let texts = rows.iter().map(text).filter(|text| !text.is_empty());
    let steps: Option<Vec<_>> = texts
        .map(|text| match word(&text)? {
            Word::Step(step) => Some((RowKind::Step(step), text)),
            Word::Scenario => Some((RowKind::Title(Word::Scenario), text)),
            _ => None,
        })
        .collect();
    steps.filter(|steps| !steps.is_empty())
}

/// One row for each line of the text in this one.
fn texts(whole: &Row) -> Vec<Row> {
    let lines = whole.text.lines().map(str::trim);
    let lines = lines.filter(|line| !line.is_empty()).enumerate();
    let rows = lines.map(|(number, line)| Row {
        at: whole.at,
        frame: whole.frame,
        kind: match word(line) {
            _ if whole.kind != RowKind::Text => whole.kind,
            Some(Word::Step(step)) => RowKind::Step(step),
            Some(word) => RowKind::Title(word),
            None => RowKind::Text,
        },
        text: line.into(),
        depth: whole.depth,
        goes_on: whole.goes_on || number > 0,
    });
    rows.collect()
}

/// The rows of a block of code, which keep their space at the start.
pub(super) fn rows_of_code(text: &str, at: usize) -> Vec<Row> {
    let mut is_quoted = false;
    let lines = text.lines().filter(|line| !is_skipped(line));
    let rows = lines.map(|line| {
        let is_mark = ["\"\"\"", "```"]
            .iter()
            .any(|mark| line.trim().starts_with(mark));
        let kind = match word_in_code(line) {
            _ if is_quoted || is_mark => RowKind::Text,
            Some(Word::Step(step)) => RowKind::Step(step),
            Some(word) => RowKind::Title(word),
            None if line.trim_start().starts_with('|') => RowKind::Table,
            None => RowKind::Text,
        };
        is_quoted ^= is_mark;
        Row {
            at,
            frame: 0,
            kind,
            text: line.trim_end().into(),
            depth: None,
            goes_on: true,
        }
    });
    rows.collect()
}
