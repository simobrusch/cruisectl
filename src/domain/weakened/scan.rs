//! A source text as words, signs and comments. That is all the rules need, and
//! it is far simpler than a parser.

use std::borrow::Cow;
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::lex::lex;
use super::reading::Excerpt;
use super::work;

/// Languages with the same strings and comments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tongue {
    Rust,
    Script,
    Python,
    Go,
    Java,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// A name, a keyword or a number.
    Word,
    /// A single character.
    Sign,
    /// A string, a character or a regular expression.
    Text,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Token {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
    pub line: u32,
    /// Whether it is the first one of a line. A line that Python continues with
    /// a backslash is no new one.
    pub is_first: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Comment {
    pub start: usize,
    pub end: usize,
    pub line: u32,
    /// The index of the next token.
    pub next: usize,
}

/// Where and why the scan gave up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Lost {
    pub line: u32,
    pub why: &'static str,
}

pub(super) struct Scan<'a> {
    pub source: &'a str,
    tongue: Tongue,
    pub tokens: Vec<Token>,
    pub comments: Vec<Comment>,
    /// For each bracket the index of its other half.
    partners: Vec<Option<usize>>,
    /// For each token the index of the bracket around it.
    outer: Vec<Option<usize>>,
    /// The first bracket without another half.
    pub unbalanced: Option<Lost>,
    /// How often somebody looked at a token.
    steps: Cell<usize>,
    /// How often anybody may do that.
    limit: Cell<usize>,
}

/// What leaves [`Scan::within`] once the steps are spent.
struct Spent;

/// How many bytes of a token or a text take one more step.
pub(super) const BYTES: usize = 16;
/// How much of a line is kept to recognize a place.
const MAX_PLACE_TOKENS: usize = 24;
const MAX_PLACE_BYTES: usize = 80;
/// How much of the source is kept to show a place.
const MAX_SHOWN: usize = 400;
/// How many tokens of a condition are read as they are.
pub(super) const MAX_PLAIN: usize = 256;
/// How many tokens a condition around some code may have.
const MAX_CONDITION: usize = 100;

impl<'a> Scan<'a> {
    pub(super) fn new(source: &'a str, tongue: Tongue) -> Result<Self, Lost> {
        let (tokens, comments) = lex(source, tongue)?;
        let mut scan = Self {
            source,
            tongue,
            partners: vec![None; tokens.len()],
            outer: Vec::with_capacity(tokens.len()),
            tokens,
            comments,
            unbalanced: None,
            steps: Cell::new(0),
            limit: Cell::new(usize::MAX),
        };
        scan.match_brackets();
        Ok(scan)
    }

    /// Every look at the tokens comes through here, and all other work that can grow
    /// with the file is added here. So nothing can go on beyond the limit of
    /// [`Self::within`], however the loops around it are written.
    pub(super) fn count(&self, steps: usize) {
        work::add(steps);
        self.steps.set(self.steps.get().saturating_add(steps));
        if self.steps.get() > self.limit.get() {
            // Unlike a panic, this prints nothing.
            resume_unwind(Box::new(Spent));
        }
    }

    pub(super) fn steps(&self) -> usize {
        self.steps.get()
    }

    /// Does some work, unless it takes more than so many steps, together with those that
    /// this scan has taken before.
    pub(super) fn within<T>(&self, steps: usize, work: impl FnOnce() -> T) -> Option<T> {
        self.limit.set(steps);
        // Whoever reads on here only finds how far it got.
        let done = catch_unwind(AssertUnwindSafe(work));
        self.limit.set(usize::MAX);
        match done {
            Ok(done) => Some(done),
            Err(why) if why.is::<Spent>() => None,
            Err(why) => resume_unwind(why),
        }
    }

    pub(super) fn tongue(&self) -> Tongue {
        self.tongue
    }

    /// How far a token is from the start of its line. A tab goes to the next
    /// multiple of eight, as in Python.
    pub(super) fn column(&self, i: usize) -> usize {
        let before = &self.source[..self.tokens[i].start];
        let start = before.rfind(['\n', '\r']).map_or(0, |at| at + 1);
        self.count(before.len() - start);
        before[start..].chars().fold(0, |column, c| match c {
            '\t' => (column / 8 + 1) * 8,
            '\u{feff}' | '\u{c}' => 0,
            _ => column + 1,
        })
    }

    pub(super) fn is_first(&self, i: usize) -> bool {
        self.tokens.get(i).is_some_and(|token| token.is_first)
    }

    /// Whether nothing is before a comment on its line, not even a space.
    pub(super) fn starts_line(&self, comment: &Comment) -> bool {
        let before = &self.source[..comment.start];
        before.is_empty() || before.ends_with(['\n', '\r'])
    }

    /// Whether there is code before a comment on its line.
    pub(super) fn is_behind_code(&self, comment: &Comment) -> bool {
        let before = comment.next.checked_sub(1);
        before.is_some_and(|i| self.tokens[i].line == comment.line)
    }

    fn match_brackets(&mut self) {
        let mut open: Vec<usize> = Vec::new();
        for i in 0..self.tokens.len() {
            let is_sign = self.tokens[i].kind == Kind::Sign;
            let sign = if is_sign { self.text(i) } else { "" };
            let opening = match sign {
                ")" => "(",
                "]" => "[",
                "}" => "{",
                _ => "",
            };
            if !opening.is_empty() {
                match open.last() {
                    Some(&last) if self.text(last) == opening => {
                        open.pop();
                        self.partners[last] = Some(i);
                        self.partners[i] = Some(last);
                    }
                    _ => self.note_unbalanced(i),
                }
            }
            self.outer.push(open.last().copied());
            if matches!(sign, "(" | "[" | "{") {
                open.push(i);
            }
        }
        if let Some(&last) = open.last() {
            self.note_unbalanced(last);
        }
    }

    fn note_unbalanced(&mut self, i: usize) {
        let lost = Lost {
            line: self.tokens[i].line,
            why: "a bracket has no other half",
        };
        self.unbalanced = self.unbalanced.or(Some(lost));
    }

    /// The token's text, or nothing behind the end.
    pub(super) fn text(&self, i: usize) -> &'a str {
        let token = self.tokens.get(i);
        let text = token.map_or("", |token| &self.source[token.start..token.end]);
        // Whoever takes it reads it, too.
        self.count(1 + text.len() / BYTES);
        text
    }

    /// The same, but a string always has the same quotes, whatever it is written
    /// with.
    pub(super) fn content(&self, i: usize) -> Cow<'a, str> {
        let text = self.text(i);
        if !self.is_text(i) {
            return text.into();
        }
        let text = without_quotes(text);
        let escaped = ["\\'", "\\\"", "\\`"];
        let plain = escaped.iter().fold(Cow::Borrowed(text), |text, escape| {
            if text.contains(escape) {
                text.replace(escape, &escape[1..]).into()
            } else {
                text
            }
        });
        format!("\"{plain}\"").into()
    }

    /// The same, but nothing for a string, which could look like a word or sign.
    pub(super) fn code(&self, i: usize) -> &'a str {
        if self.is_text(i) { "" } else { self.text(i) }
    }

    pub(super) fn is_text(&self, i: usize) -> bool {
        self.count(1);
        self.tokens
            .get(i)
            .is_some_and(|token| token.kind == Kind::Text)
    }

    pub(super) fn is_word(&self, i: usize) -> bool {
        self.count(1);
        self.tokens
            .get(i)
            .is_some_and(|token| token.kind == Kind::Word)
    }

    /// The code before a token, or nothing at the start.
    pub(super) fn before(&self, i: usize) -> &'a str {
        i.checked_sub(1).map_or("", |i| self.code(i))
    }

    pub(super) fn line(&self, i: usize) -> u32 {
        let token = self.tokens.get(i).or(self.tokens.last());
        token.map_or(1, |token| token.line)
    }

    pub(super) fn partner(&self, i: usize) -> Option<usize> {
        self.count(1);
        self.partners.get(i).copied().flatten()
    }

    pub(super) fn outer(&self, i: usize) -> Option<usize> {
        self.count(1);
        self.outer.get(i).copied().flatten()
    }

    /// The next token on the same level: behind a bracket comes what follows
    /// its other half.
    pub(super) fn skip(&self, i: usize) -> usize {
        match self.partner(i) {
            Some(other) if other > i => other + 1,
            _ => i + 1,
        }
    }

    /// The source from the first to before the last token.
    pub(super) fn slice(&self, from: usize, to: usize) -> &'a str {
        match (self.tokens.get(from), to.checked_sub(1)) {
            (Some(first), Some(last)) if last >= from => {
                let end = self.tokens.get(last).map_or(self.source.len(), |t| t.end);
                &self.source[first.start..end]
            }
            _ => "",
        }
    }

    /// The tokens without spaces and comments, so that a new format is no change.
    /// Of very many tokens, only the first and the last ones and their number
    /// count: ranges can lie in each other, so reading all could take forever.
    pub(super) fn plain(&self, from: usize, to: usize) -> String {
        let count = to.saturating_sub(from);
        let first = from..to.min(from + MAX_PLAIN);
        let last = first.end.max(to.saturating_sub(MAX_PLAIN / 4))..to;
        let texts: Vec<_> = first
            .chain(last)
            .filter(|&i| !self.is_last_comma(i))
            .map(|i| self.content(i))
            .collect();
        let text = texts.join(" ");
        if count > MAX_PLAIN {
            format!("{text} ({count} parts)")
        } else {
            text
        }
    }

    /// Whether this is the comma before a closing bracket, which only depends on
    /// the format.
    pub(super) fn is_last_comma(&self, i: usize) -> bool {
        self.code(i) == "," && matches!(self.code(i + 1), ")" | "]" | "}")
    }

    /// The parts between commas, as ranges of tokens.
    pub(super) fn parts(&self, from: usize, to: usize) -> Vec<(usize, usize)> {
        let mut parts = Vec::new();
        let (mut start, mut i) = (from, from);
        while i < to {
            if self.code(i) == "," {
                parts.push((start, i));
                start = i + 1;
            }
            i = self.skip(i);
        }
        parts.push((start, to));
        parts.retain(|(start, end)| start < end);
        parts
    }

    /// What is between a bracket and its other half.
    pub(super) fn inside(&self, open: usize) -> (usize, usize) {
        match self.partner(open) {
            Some(close) if close > open => (open + 1, close),
            _ => (open + 1, open + 1),
        }
    }

    /// The start of the statement whose braces are around a token, such as
    /// `if windows`, if that is a condition.
    pub(super) fn condition_around(&self, i: usize) -> Option<String> {
        let (start, open) = self.condition_range(i)?;
        Some(self.short(start, open))
    }

    /// The same as tokens.
    pub(super) fn condition_range(&self, i: usize) -> Option<(usize, usize)> {
        let open = self.outer(i).filter(|open| self.code(*open) == "{")?;
        // Go writes `if err := try(); err != nil`, and no other semicolons.
        let is_start = |code: &str| match code {
            "if" | "else" | "func" | "{" | "}" => true,
            ";" => self.tongue != Tongue::Go,
            _ => false,
        };
        let start = (0..open)
            .rev()
            .take(MAX_CONDITION)
            .find(|&i| is_start(self.code(i)))?;
        matches!(self.code(start), "if" | "else").then_some((start, open))
    }

    /// The code from here to the end of the line, to recognize the place. A
    /// line goes on while a bracket is open.
    pub(super) fn place_at(&self, from: usize) -> Excerpt {
        let line = self.line(from);
        let is_opened = |open: Option<usize>| {
            open.is_some_and(|open| open >= from && matches!(self.code(open), "(" | "["))
        };
        let end = (from..self.tokens.len())
            .take(MAX_PLACE_TOKENS)
            .take_while(|&i| {
                let closes = matches!(self.code(i), ")" | "]") && is_opened(self.partner(i));
                self.tokens[i].line == line || closes || is_opened(self.outer(i))
            })
            .count();
        self.excerpt(from, from + end)
    }

    /// The start of the statement around a token: what follows a semicolon, a
    /// brace or an attribute.
    pub(super) fn start_of_statement(&self, i: usize) -> usize {
        let is_end = |i: usize| matches!(self.code(i), ";" | "{" | "}" | "]");
        let before = (0..i).rev().take(MAX_PLACE_TOKENS);
        i - before.take_while(|&i| !is_end(i)).count()
    }

    /// The code around a comment: before it on its line, or else what follows.
    pub(super) fn place_of(&self, comment: &Comment) -> Excerpt {
        let start = self.start_beside(comment);
        if start < comment.next {
            self.excerpt(start, comment.next)
        } else {
            self.place_at(comment.next)
        }
    }

    /// Where the line starts that a comment is for.
    pub(super) fn start_beside(&self, comment: &Comment) -> usize {
        let before = (0..comment.next).rev().take(MAX_PLACE_TOKENS);
        let on_line = before.take_while(|&i| self.tokens[i].line == comment.line);
        comment.next - on_line.count()
    }

    fn excerpt(&self, from: usize, to: usize) -> Excerpt {
        let shown = start_of(self.slice(from, to), MAX_SHOWN);
        let shown: Vec<_> = shown.split_whitespace().collect();
        Excerpt {
            words: self.short(from, to).into(),
            shown: shown.join(" ").into(),
        }
    }

    fn short(&self, from: usize, to: usize) -> String {
        let texts: Vec<_> = (from..to)
            .map(|i| start_of(self.text(i), MAX_PLACE_BYTES))
            .map(|text| {
                if text.starts_with(QUOTES) {
                    without_quotes(text)
                } else {
                    text
                }
            })
            .collect();
        texts.join(" ")
    }
}

const QUOTES: [char; 3] = ['\'', '"', '`'];

/// What a string or a name in quotes says.
pub(super) fn without_quotes(text: &str) -> &str {
    text.trim_matches(QUOTES)
}

/// At most this many bytes, without breaking a character.
pub(super) fn start_of(text: &str, bytes: usize) -> &str {
    let end = (0..=bytes.min(text.len()))
        .rev()
        .find(|&end| text.is_char_boundary(end));
    &text[..end.unwrap_or(0)]
}
