//! The words of an agent as Markdown that can't do anything.
//!
//! An agent can be led by what it has read, so its Markdown isn't passed on. It is read, and
//! what it says is written anew with nothing but paragraphs, lists and code. Every word that
//! means something to GitHub, such as a name, a number of an issue or an address, stands in
//! code. So nothing is hidden, nothing stays open, and no box is ticked.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::code::{fenced, span};
use super::confidential::{without_homes, without_secrets, without_tokens};
use super::part::without_marks;
use super::private::Private;
use super::quiet::quiet;
use crate::clean::clean_lines;

const CUT: &str = "The rest is too long to show here.";
/// How much is read, for each character that can be shown.
const READ: usize = 4;
/// Deeper lists look like this one.
const DEEPEST: usize = 6;
/// What programs look for at the start of a line in the message of a commit. Those for
/// releases make a new major version of the first two.
const FOOTERS: [&str; 5] = [
    "BREAKING CHANGE",
    "BREAKING-CHANGE",
    "Release-As",
    "skip-checks",
    "request-checks",
];

/// What is left of the words of an agent.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Said {
    Nothing,
    Words(String),
    /// Something private could still be read in them, so nobody gets them.
    Withheld,
}

/// At most `most` characters come back.
pub(super) fn said(text: &str, most: usize, private: &Private<'_>) -> Said {
    let end = text.char_indices().nth(most.saturating_mul(READ));
    let mut writer = Writer::new(private);
    writer.is_cut = end.is_some();
    // Half of a secret couldn't be known by its looks, so the last word goes too.
    let text = end.map_or(text, |(end, _)| {
        let end = text[..end].rfind(char::is_whitespace);
        &text[..end.unwrap_or_default()]
    });
    let text = clean_lines(&without_secrets(&private.without_folders(text)).replace('\t', "    "));
    let options = Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES;
    for event in Parser::new_ext(&text, options) {
        writer.take(event);
    }
    writer.end_line();
    match writer.written(most) {
        None => Said::Nothing,
        Some(words) if private.count_in(&words) > 0 => Said::Withheld,
        Some(words) => Said::Words(words),
    }
}

/// A paragraph or a block of code.
struct Block {
    /// What stands before its first line, and before all others.
    first: String,
    others: String,
    /// Whether it is the start of an item that can follow without an empty line.
    is_close: bool,
    /// The words of a paragraph, or the lines of code.
    parts: Vec<String>,
    is_code: bool,
}

impl Block {
    /// With only the first `count` parts.
    fn written(&self, count: usize) -> String {
        let mut parts = self.parts[..count].to_vec();
        if count < self.parts.len() {
            parts.push("…".into());
        }
        let text = if self.is_code {
            fenced("", &parts)
        } else {
            parts.join(" ")
        };
        let text = without_marks(&quiet(&without_homes(&without_tokens(&text))));
        let others = format!("\n{}", self.others);
        format!("{}{}", self.first, text.trim_end().replace('\n', &others))
    }
}

/// An item of a list that isn't over.
struct Item {
    marker: String,
    number: Option<u64>,
    is_written: bool,
}

struct List {
    /// The number of the next item, if it has numbers.
    number: Option<u64>,
    /// Whether one of its items is written.
    has_items: bool,
}

enum Piece {
    Text(String),
    Code(String),
    /// Of a link. A reader on GitHub doesn't see it between the words.
    Address(String),
}

impl Piece {
    fn text(&self) -> &str {
        match self {
            Self::Text(text) | Self::Code(text) | Self::Address(text) => text,
        }
    }
}

struct Writer<'a> {
    private: &'a Private<'a>,
    blocks: Vec<Block>,
    items: Vec<Item>,
    lists: Vec<List>,
    /// The paragraph so far.
    line: Vec<Piece>,
    /// The addresses of links and pictures that aren't over, and where their words start.
    links: Vec<(String, usize)>,
    /// The block of code or HTML so far.
    code: Option<String>,
    /// The table so far, and the cells of the row that isn't over.
    rows: Vec<String>,
    cells: Vec<String>,
    is_cut: bool,
}

impl<'a> Writer<'a> {
    fn new(private: &'a Private<'a>) -> Self {
        Self {
            private,
            blocks: Vec::new(),
            items: Vec::new(),
            lists: Vec::new(),
            line: Vec::new(),
            links: Vec::new(),
            code: None,
            rows: Vec::new(),
            cells: Vec::new(),
            is_cut: false,
        }
    }

    fn take(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) | Event::Html(text) if self.code.is_some() => {
                self.code.get_or_insert_default().push_str(&text);
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                self.line.push(Piece::Text(text.to_string()));
            }
            Event::Code(text) => self.line.push(Piece::Code(text.to_string())),
            Event::SoftBreak | Event::HardBreak => self.line.push(Piece::Text(" ".into())),
            Event::TaskListMarker(is_ticked) => {
                let sign = if is_ticked { "[x]" } else { "[ ]" };
                let sign = Piece::Code(sign.into());
                self.line.extend([sign, Piece::Text(" ".into())]);
            }
            Event::Rule => self.end_line(),
            // Nobody asked the parser for them.
            Event::InlineMath(_) | Event::DisplayMath(_) | Event::FootnoteReference(_) => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => {
                self.links.push((dest_url.to_string(), self.line.len()));
                return;
            }
            Tag::Emphasis | Tag::Strong => return,
            _ => self.end_line(),
        }
        match tag {
            Tag::List(number) => self.lists.push(List {
                number,
                has_items: false,
            }),
            Tag::Item => self.start_item(),
            Tag::CodeBlock(_) | Tag::HtmlBlock => self.code = Some(String::new()),
            _ => {}
        }
    }

    fn start_item(&mut self) {
        let next = self.lists.last_mut().and_then(|list| list.number.as_mut());
        let number = next.as_deref().copied();
        if let Some(next) = next {
            *next += 1;
        }
        self.items.push(Item {
            // Other signs than most templates have, so that no list of theirs goes on.
            marker: number.map_or("* ".into(), |number| format!("{number}) ")),
            number,
            is_written: false,
        });
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Link | TagEnd::Image => {
                let Some((address, start)) = self.links.pop() else {
                    return;
                };
                let words: String = self.line[start..].iter().map(Piece::text).collect();
                if words != address {
                    self.line.push(Piece::Address(address));
                }
            }
            TagEnd::Emphasis | TagEnd::Strong => {}
            TagEnd::CodeBlock | TagEnd::HtmlBlock => {
                let code = self.code.take().unwrap_or_default();
                let code = self.private.taken_out(&code);
                let lines = code.trim_end().split('\n').map(code_line);
                self.add(lines.collect(), true);
            }
            TagEnd::TableCell => {
                let line = self.public_line();
                let cell: String = line.iter().map(Piece::text).collect();
                self.cells.push(cell);
            }
            TagEnd::TableHead => {
                let columns = self.cells.len();
                self.end_row();
                self.rows.push(format!("|{}", "---|".repeat(columns)));
            }
            TagEnd::TableRow => self.end_row(),
            // In a real table, names and numbers would still do something.
            TagEnd::Table => {
                let rows = std::mem::take(&mut self.rows);
                self.add(rows, true);
            }
            TagEnd::List(_) => {
                self.end_line();
                self.lists.pop();
            }
            TagEnd::Item => {
                self.end_line();
                self.items.pop();
            }
            _ => self.end_line(),
        }
    }

    fn end_row(&mut self) {
        let cells = std::mem::take(&mut self.cells);
        let row = format!("| {} |", cells.join(" | "));
        self.rows.push(code_line(&self.private.taken_out(&row)));
    }

    /// The words so far without what is private. If there was something, the rest loses its
    /// code, since the private words can begin and end anywhere.
    fn public_line(&mut self) -> Vec<Piece> {
        let line = std::mem::take(&mut self.line);
        let (addresses, words): (Vec<_>, Vec<_>) = line
            .iter()
            .partition(|piece| matches!(piece, Piece::Address(_)));
        let all: String = words.into_iter().map(Piece::text).collect();
        let public = self.private.taken_out(&all);
        let pieces = if public == all {
            line
        } else {
            let addresses = addresses.into_iter().map(Piece::text);
            let addresses = addresses.map(|address| Piece::Address(address.into()));
            std::iter::once(Piece::Text(public))
                .chain(addresses)
                .collect()
        };
        let written = pieces.into_iter().flat_map(|piece| match piece {
            Piece::Address(address) => vec![
                Piece::Text(" (".into()),
                Piece::Code(self.private.taken_out(&address)),
                Piece::Text(")".into()),
            ],
            piece => vec![piece],
        });
        written.collect()
    }

    /// The paragraph is over.
    fn end_line(&mut self) {
        let words = words(self.public_line());
        if !words.is_empty() {
            self.add(words, false);
        }
    }

    fn add(&mut self, parts: Vec<String>, is_code: bool) {
        let depth = self.items.len().min(DEEPEST);
        let (mut first, mut others) = (String::new(), String::new());
        let mut is_close = None;
        // Each item belongs to the list of the same depth.
        for (at, (item, list)) in self.items.iter_mut().zip(&mut self.lists).enumerate() {
            if at == depth {
                break;
            }
            let space = " ".repeat(item.marker.len());
            if item.is_written {
                first += &space;
            } else {
                first += &item.marker;
                // Only a list without numbers, or from one on, can follow words directly.
                let can_begin = at > 0 && item.number.is_none_or(|number| number == 1);
                is_close.get_or_insert(list.has_items || can_begin);
            }
            others += &space;
            item.is_written = true;
            list.has_items = true;
        }
        let is_close = is_close.unwrap_or_default();
        self.blocks.push(Block {
            first,
            others,
            is_close,
            parts,
            is_code,
        });
    }

    fn written(self, most: usize) -> Option<String> {
        if self.blocks.is_empty() {
            return None;
        }
        let end = CUT.chars().count() + "\n\n".len();
        let most = most.saturating_sub(end);
        let mut text = String::new();
        let mut size = 0;
        let mut is_cut = self.is_cut;
        for block in &self.blocks {
            let gap = match text.is_empty() {
                true => "",
                false if block.is_close => "\n",
                false => "\n\n",
            };
            let left = most.saturating_sub(size + gap.len());
            let fits = |count: usize| block.written(count).chars().count() <= left;
            let all = block.parts.len();
            let count = if fits(all) {
                all
            } else {
                is_cut = true;
                // The longest start that fits.
                let counts: Vec<usize> = (1..all).collect();
                counts.partition_point(|count| fits(*count))
            };
            if count > 0 {
                let written = format!("{gap}{}", block.written(count));
                size += written.chars().count();
                text += &written;
            }
            if is_cut && count < all {
                break;
            }
        }
        if is_cut {
            let gap = if text.is_empty() { "" } else { "\n\n" };
            text = format!("{text}{gap}{CUT}");
        }
        Some(text)
    }
}

/// The words of a paragraph, each ready to be written.
fn words(line: Vec<Piece>) -> Vec<String> {
    let mut words: Vec<Vec<Piece>> = vec![Vec::new()];
    let last = |words: &mut Vec<Vec<Piece>>, piece| {
        if let Some(word) = words.last_mut() {
            word.push(piece);
        }
    };
    for piece in line {
        match piece {
            Piece::Code(code) | Piece::Address(code) => last(&mut words, Piece::Code(code)),
            Piece::Text(text) => {
                for (at, part) in text.split(char::is_whitespace).enumerate() {
                    if at > 0 {
                        words.push(Vec::new());
                    }
                    if !part.is_empty() {
                        last(&mut words, Piece::Text(part.into()));
                    }
                }
            }
        }
    }
    words.retain(|word| !word.is_empty());
    let first = |count: usize| {
        let words = words.iter().take(count);
        let words = words.map(|word| word.iter().map(Piece::text).collect::<String>());
        words.collect::<Vec<_>>().join(" ")
    };
    let order = [1, 2].map(|count| (count, first(count)));
    let order = order
        .iter()
        .find(|(_, start)| is_command(start) || footer(start).is_some());
    let (done, order) = order.map_or((0, None), |(count, start)| (*count, Some(span(start))));
    let rest = words.iter().enumerate().skip(done);
    let rest = rest.map(|(at, word)| written(word, at == 0));
    order.into_iter().chain(rest).collect()
}

/// A line of code that no program takes for an order.
fn code_line(text: &str) -> String {
    let mut line = super::code::line(text);
    if is_command(&line) {
        line.insert(0, ' ');
    }
    if let Some(at) = footer(&line) {
        line.insert(at, ' ');
    }
    line
}

/// Whether bots read this start of a line as an order, such as `/cc anna`.
fn is_command(line: &str) -> bool {
    let name = line.strip_prefix('/');
    name.is_some_and(|name| name.starts_with(|c: char| c.is_ascii_alphabetic()))
}

/// Where one of the [`FOOTERS`] at the start of this line can be broken up.
fn footer(line: &str) -> Option<usize> {
    // Some programs look behind these signs too.
    let rest = line.trim_start_matches([' ', '|', '*']);
    let found = FOOTERS.iter().find(|footer| {
        let start = rest.get(..footer.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(footer))
            && !rest[footer.len()..].starts_with(char::is_alphanumeric)
    })?;
    let gap = found.find([' ', '-'])? + 1;
    Some(line.len() - rest.len() + gap)
}

fn written(word: &[Piece], is_first: bool) -> String {
    let all: String = word.iter().map(Piece::text).collect();
    let is_code = |piece: &Piece| matches!(piece, Piece::Code(_));
    if !word.iter().any(is_code) {
        return if is_first && starts_block(&all) {
            span(&all)
        } else {
            with_code(&all)
        };
    }
    let is_apart = !word.windows(2).any(|pair| pair.iter().all(is_code));
    let is_plain = |piece: &Piece| is_code(piece) || !is_active(piece.text());
    if !is_apart || !word.iter().all(is_plain) {
        return span(&all);
    }
    let parts = word.iter().map(|piece| match piece {
        Piece::Text(text) => text.clone(),
        Piece::Code(code) | Piece::Address(code) => span(code),
    });
    parts.collect()
}

/// The word, in code if it would do something. The signs around it stay outside.
fn with_code(word: &str) -> String {
    if !is_active(word) {
        return word.into();
    }
    let core = word.trim_start_matches(['(', '"', '\'']);
    let before = &word[..word.len() - core.len()];
    let core = core.trim_end_matches([')', ',', '.', ';', ':', '!', '?', '"', '\'']);
    let after = &word[before.len() + core.len()..];
    format!("{before}{}{after}", span(core))
}

/// Whether Markdown or GitHub makes something else of the word than its text.
fn is_active(word: &str) -> bool {
    let small = word.to_ascii_lowercase();
    let has_number = |sign: &str| {
        let mut parts = small.split(sign).skip(1);
        parts.any(|part| part.starts_with(|c: char| c.is_ascii_digit()))
    };
    word.contains(|c| "`\\*_[]<>&~|$@".contains(c))
        || ["://", "www."].iter().any(|sign| small.contains(sign))
        || ["#", "gh-"].iter().any(|sign| has_number(sign))
}

/// Whether a line that starts with this word becomes a heading, a list or a line.
fn starts_block(word: &str) -> bool {
    let is_only = |signs: &str| word.chars().all(|c| signs.contains(c));
    let number = word.strip_suffix(['.', ')']);
    let is_number = |number: &str| number.chars().all(|c| c.is_ascii_digit());
    is_only("#") || is_only("-") || is_only("=") || word == "+" || number.is_some_and(is_number)
}

#[cfg(test)]
#[path = "said_tests.rs"]
mod tests;
