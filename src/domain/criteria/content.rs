//! What in a section is a criterion.

use super::page::Line;
use super::titles::{Kind, is_bold, text_of};
use crate::domain::{
    Block, Entries, FILE, IMAGE, LINK, Missing, Span, SpanKind, valid_line, valid_row,
};

/// What people write where nothing is decided yet, without signs around it.
const OPEN: [&str; 3] = ["tbd", "todo", "tba"];
/// The same where nothing belongs.
const NOTHING: [&str; 2] = ["n/a", "none"];
/// The titles of the column with the criteria, in lowercase.
const CRITERIA: [&str; 8] = [
    "criterion",
    "criteria",
    "acceptance criterion",
    "acceptance criteria",
    "kriterium",
    "kriterien",
    "akzeptanzkriterium",
    "akzeptanzkriterien",
];
/// The titles of other columns.
const COLUMNS: [&str; 26] = [
    "scenario",
    "szenario",
    "expected",
    "expected result",
    "result",
    "description",
    "status",
    "done",
    "owner",
    "id",
    "no",
    "nr",
    "comment",
    "notes",
    "erwartet",
    "erwartetes ergebnis",
    "ergebnis",
    "beschreibung",
    "erledigt",
    "nummer",
    "number",
    "priority",
    "priorität",
    "kommentar",
    "bemerkung",
    "verantwortlich",
];
/// In characters.
const LONGEST_COLUMN: usize = 30;
/// In a row with fewer cells, the others may say what the criterion is.
const FEWEST_COLUMNS: usize = 3;
/// In characters, of the name of a line.
const LONGEST_NAME: usize = 60;
/// The titles of columns with the steps of scenarios.
const STEPS: [&str; 7] = [
    "given",
    "when",
    "then",
    "angenommen",
    "gegeben",
    "wenn",
    "dann",
];

/// What some lines give.
#[derive(Default)]
pub(super) struct Found {
    pub criteria: Vec<String>,
    /// What says something and is no criterion, in order.
    pub left: Vec<Left>,
}

/// Something that isn't read as a criterion.
pub(super) struct Left {
    /// The number of its line.
    pub at: usize,
    pub names: Vec<String>,
    /// Whether it can hide a criterion, because of its form or because nobody
    /// can read it. Anything else is a remark.
    pub stops: bool,
}

/// The criteria in the lines below a title of this kind. Code that is no
/// scenario only counts without any others, and never in a bug, because there
/// it can also be a message or a program.
pub(super) fn read(lines: &[&Line], kind: Kind) -> Found {
    let found = Reader::read(lines, false);
    if found.has_text || kind == Kind::Expected {
        found.done()
    } else {
        Reader::read(lines, true).done()
    }
}

#[derive(Default)]
struct Reader {
    texts: Entries,
    left: Vec<Left>,
    is_after_list: bool,
    /// Whether there is a criterion outside of code.
    has_text: bool,
    does_code_count: bool,
}

impl Reader {
    fn read(lines: &[&Line], does_code_count: bool) -> Self {
        let mut reader = Self {
            does_code_count,
            ..Self::default()
        };
        for (at, line) in lines.iter().enumerate() {
            reader.is_after_list &= !starts_part(line);
            if !reader.takes(at, line, &lines[at + 1..]) {
                reader.left.extend(left_of(at, line));
            }
            reader.is_after_list |= line.joined.is_none() && is_list(line);
        }
        reader
    }

    fn done(self) -> Found {
        let criteria = self.texts.into_texts().filter(|text| counts(text));
        Found {
            criteria: criteria.collect(),
            left: self.left,
        }
    }

    /// Whether all of the line was read, or only leads to what comes next.
    fn takes(&mut self, at: usize, line: &Line, next: &[&Line]) -> bool {
        if let Some(joined) = &line.joined {
            if !line.is_quoted {
                self.has_text |= !joined.is_code && joined.has_result();
                joined.results().for_each(|text| self.texts.add(text));
            }
            return false;
        }
        match &*line.block {
            Block::Item {
                depth,
                marker,
                spans,
            } => {
                self.texts.add_item(*depth, marker, spans);
                let is_text = has_text_of(line);
                self.has_text |= is_text;
                is_text
            }
            Block::Table(rows) => {
                self.table(at, rows);
                true
            }
            Block::Paragraph(spans) if line.title.is_none() => {
                if is_lead(spans, next) {
                    return true;
                }
                let is_text = has_text_of(line) && !is_bold(spans);
                let is_text = is_text && !self.is_after_list && !line.is_quoted;
                if is_text {
                    self.has_text = true;
                    self.texts.add(&valid_line(spans));
                }
                is_text
            }
            Block::Code { text, .. } if self.does_code_count && !line.is_quoted => {
                self.texts.add(text);
                true
            }
            Block::Code { .. } | Block::Unknown(_) | Block::Label(_) => false,
            _ => true,
        }
    }

    /// Rows that nobody has filled in yet, or can read, are named.
    fn table(&mut self, at: usize, rows: &[Vec<Vec<Span>>]) {
        let mut names = Vec::new();
        for row in &rows[usize::from(has_titles(rows))..] {
            let text = valid_row(row);
            if has_words(row) {
                self.has_text = true;
                self.texts.add(&text);
            } else if is_open(&text) || row.iter().any(|cell| is_missing(cell)) {
                names.push(short(&text));
            }
        }
        let stops = true;
        if !names.is_empty() {
            self.left.push(Left { at, names, stops });
        }
    }
}

/// What stays unread of a line, if it says anything.
fn left_of(at: usize, line: &Line) -> Option<Left> {
    let stops = stops(line)?;
    let names = names(line);
    (!names.is_empty()).then_some(Left { at, names, stops })
}

/// Whether a line that isn't read stops the story. `None` if it says nothing.
pub(super) fn stops(line: &Line) -> Option<bool> {
    if let Some(joined) = line.joined.as_ref().filter(|joined| !joined.is_between) {
        return (!joined.scenarios.is_empty()).then_some(true);
    }
    let text = match &*line.block {
        Block::Paragraph(spans) | Block::Item { spans, .. } => {
            let text = valid_line(spans);
            if is_open(&text) || is_missing(spans) {
                return Some(true);
            }
            text
        }
        Block::Unknown(text) => return is_filled(text).then_some(true),
        // Our own words can also say that the text is too long.
        Block::Label(text) => return is_label(text).then_some(true),
        _ => return has_text_of(line).then(|| is_list(line)),
    };
    if [IMAGE, FILE, LINK].contains(&text.trim()) {
        return Some(false);
    }
    counts(text.trim()).then(|| is_list(line))
}

pub(super) fn is_list(line: &Line) -> bool {
    match &line.joined {
        Some(joined) => !joined.scenarios.is_empty(),
        None => matches!(*line.block, Block::Item { .. } | Block::Table(_)),
    }
}

/// Whether text can stand below it again, even after a list.
fn starts_part(line: &Line) -> bool {
    if line.joined.is_some() {
        return false;
    }
    match *line.block {
        Block::Heading(..) => true,
        Block::Paragraph(_) => line.is_title(),
        _ => false,
    }
}

/// Whether this only announces what comes next.
fn is_lead(spans: &[Span], next: &[&Line]) -> bool {
    let is_shown = |line: &&Line| {
        let is_code = matches!(*line.block, Block::Code { .. });
        is_list(line) || is_code || starts_part(line)
    };
    text_of(spans).trim_end().ends_with(':') && next.first().is_some_and(is_shown)
}

/// Whether the text says anything that can be read.
pub(super) fn counts(text: &str) -> bool {
    ![IMAGE, FILE, LINK].contains(&text) && !is_label(text) && is_filled(text)
}

fn is_label(text: &str) -> bool {
    Missing::ALL.iter().any(|missing| missing.label() == text)
}

fn is_missing(spans: &[Span]) -> bool {
    let mut kinds = spans.iter().map(|span| span.kind);
    kinds.any(|kind| matches!(kind, SpanKind::Missing(_)))
}

/// Whether there is more than signs and what stands for nothing.
fn is_filled(text: &str) -> bool {
    let words = bare(text);
    !words.is_empty() && !OPEN.contains(&&*words) && !NOTHING.contains(&&*words)
}

/// Whether somebody still has to write what belongs here. In a row, numbers
/// can stand beside it.
pub(super) fn is_open(text: &str) -> bool {
    let cells = text.split(" | ").map(bare);
    let mut words = cells
        .filter(|cell| cell.contains(char::is_alphabetic))
        .peekable();
    words.peek().is_some() && words.all(|cell| OPEN.contains(&&*cell))
}

/// In lowercase, without signs around it.
fn bare(text: &str) -> String {
    let words = text.trim_matches(|c: char| !c.is_alphanumeric());
    words.to_lowercase()
}

/// Whether the block has a text that can be read.
fn has_text_of(line: &Line) -> bool {
    match &*line.block {
        Block::Paragraph(spans) | Block::Item { spans, .. } => counts(valid_line(spans).trim()),
        Block::Table(rows) => rows.iter().any(|row| has_words(row)),
        Block::Code { text, .. } => counts(text.trim()),
        _ => false,
    }
}

/// What to call the line, or the scenarios in it that aren't criteria.
pub(super) fn names(line: &Line) -> Vec<String> {
    let Some(joined) = line.joined.as_ref().filter(|joined| !joined.is_between) else {
        return vec![name(line)];
    };
    let scenarios = joined.scenarios.iter();
    let unread = scenarios.filter(|scenario| line.is_quoted || !scenario.has_result);
    let first_lines = unread.filter_map(|scenario| scenario.text.lines().next());
    first_lines.map(short).collect()
}

/// The start of the text, to name the line.
pub(super) fn name(line: &Line) -> String {
    short(&text(line))
}

pub(super) fn text(line: &Line) -> String {
    match &*line.block {
        Block::Heading(_, spans) | Block::Paragraph(spans) | Block::Item { spans, .. } => {
            text_of(spans)
        }
        Block::Expand { title, .. } => title.clone(),
        Block::Table(rows) => rows.iter().map(|row| valid_row(row) + " ").collect(),
        Block::Code { text, .. } | Block::Unknown(text) | Block::Label(text) => text.clone(),
        _ => String::new(),
    }
}

fn short(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    let text = words.join(" ");
    let text = text.trim_end_matches([':', ' ']);
    if text.chars().count() <= LONGEST_NAME {
        return text.into();
    }
    let start = text.chars().take(LONGEST_NAME - 1);
    start.chain(['…']).collect()
}

/// Whether there is more than numbers.
fn has_words(row: &[Vec<Span>]) -> bool {
    let cells = row.iter().map(|cell| valid_line(cell));
    let mut cells = cells.filter(|cell| counts(cell.trim()));
    cells.any(|cell| cell.contains(char::is_alphabetic))
}

/// Whether the first row names the columns.
pub(super) fn has_titles(rows: &[Vec<Vec<Span>>]) -> bool {
    let Some((first, others)) = rows.split_first() else {
        return false;
    };
    let is_row_bold = |row: &[Vec<Span>]| is_bold(&row.concat());
    let is_blank = |row: &[Vec<Span>]| text_of(&row.concat()).trim().is_empty();
    let mut filled = others.iter().filter(|row| !is_blank(row)).peekable();
    let are_others_bold = filled.peek().is_some() && filled.all(|row| is_row_bold(row));
    let is_head = !others.is_empty() && is_row_bold(first) && !are_others_bold;
    is_head || names_columns(first) || has_criteria_column(first, others)
}

/// Whether one of several short cells is the title of the criteria. If a further
/// row says it too, it names only its own row.
fn has_criteria_column(first: &[Vec<Span>], others: &[Vec<Vec<Span>>]) -> bool {
    let names = |row: &[Vec<Span>]| row.iter().any(|cell| CRITERIA.contains(&&*column(cell)));
    let is_short = |cell: &Vec<Span>| column(cell).chars().count() <= LONGEST_COLUMN;
    let has_many = first.len() >= FEWEST_COLUMNS && first.iter().all(is_short);
    has_many && names(first) && !others.is_empty() && !others.iter().any(|row| names(row))
}

/// The text of a cell as the title of a column.
fn column(cell: &[Span]) -> String {
    let text = text_of(cell).trim().to_lowercase();
    text.trim_end_matches([':', '.']).into()
}

/// Whether all cells say what is below them, or have only a sign such as `#`.
fn names_columns(row: &[Vec<Span>]) -> bool {
    let names = row.iter().map(|cell| column(cell));
    let mut names = names.filter(|name| name.contains(char::is_alphanumeric));
    names.all(|name| {
        let known = [&CRITERIA[..], &COLUMNS, &STEPS];
        known.iter().any(|names| names.contains(&&*name))
    })
}
