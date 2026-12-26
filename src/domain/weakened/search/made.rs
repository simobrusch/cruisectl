//! Names of tests that only a run shows in full, such as `` `takes ${card}` ``.

use std::collections::{HashMap, HashSet};

use super::super::names::parts;
use super::super::said::said;
use super::super::scan::{BYTES, Scan, Tongue};
use super::runs::Range;

/// What a title says for sure, and where anything can stand.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Pattern {
    /// The title as it is written, if it is one text.
    title: Option<String>,
    /// The parts that stand there. Between two of them, anything can.
    texts: Vec<String>,
}

pub(super) struct Made {
    tongue: Tongue,
    patterns: Vec<Pattern>,
    /// The texts of the file in small letters, without those of the titles.
    texts: String,
    /// The parts of all its names, in small letters.
    words: HashSet<String>,
}

impl Made {
    /// `titles` are the tokens of the names that a run fills. `plain` are those of the
    /// names that stand there.
    pub(super) fn new(scan: &Scan, titles: &[Range], plain: &HashSet<usize>) -> Self {
        // A file can have the same title a thousand times. They stay in their order, so
        // that a search takes the same steps each time.
        let mut seen = HashSet::new();
        let patterns = titles.iter().map(|title| Pattern::of(scan, *title));
        let patterns = patterns.filter(|pattern| seen.insert(pattern.clone()));
        let mut made = Self {
            tongue: scan.tongue(),
            patterns: patterns.collect(),
            texts: String::new(),
            words: HashSet::new(),
        };
        let is_open = |i: usize| matches!(scan.code(i + 1), "." | "[");
        let mut titles = titles.iter().peekable();
        let mut end = 0;
        for i in 0..scan.tokens.len() {
            while let Some(title) = titles.next_if(|title| title.0 <= i) {
                end = end.max(title.1);
            }
            if !scan.is_text(i) {
                if scan.is_word(i) && i >= end {
                    let words = parts(scan.code(i)).into_iter();
                    made.words.extend(words.map(str::to_lowercase));
                }
            } else if !plain.contains(&i) || is_open(i) {
                let text = said(scan.text(i), scan.tongue());
                made.texts.push('\n');
                made.texts.push_str(&text.to_lowercase());
            }
        }
        made
    }

    /// Whether a run may give this name to a test.
    pub(super) fn may_have(&self, scan: &Scan, name: &str) -> bool {
        let mut answers = HashMap::new();
        let mut known = |word: &str| {
            let look = || {
                scan.count(self.texts.len() / BYTES);
                let word = word.to_lowercase();
                self.words.contains(&word) || self.texts.contains(&word)
            };
            scan.count(1 + word.len() / BYTES);
            *answers.entry(word.to_string()).or_insert_with(look)
        };
        let mut is_one = |pattern: &Pattern| {
            let each = pattern
                .texts
                .iter()
                .map(|text| 1 + (text.len() + name.len()) / BYTES);
            scan.count(each.sum());
            let filled = pattern.filled(name, self.tongue);
            // Where a part of the title stands there, the table can be in another file.
            // Without one it could be any name, so the words have to be in this one.
            pattern.title.as_deref() != Some(name)
                && filled.is_some_and(|filled| {
                    pattern.says_something() || super::words(&filled).all(&mut known)
                })
        };
        self.patterns.iter().any(&mut is_one)
    }
}

impl Pattern {
    fn of(scan: &Scan, (from, to): Range) -> Self {
        let tongue = scan.tongue();
        // `fmt.Sprintf("takes %s", card)`
        let is_format = scan.code(from + 2) == "Sprintf" && scan.is_text(from + 4);
        let first = if is_format { from + 4 } else { from };
        // `'visa'.toUpperCase()` can be anything.
        let is_text = scan.is_text(first)
            && (is_format || first + 1 == to || !matches!(scan.code(first + 1), "." | "["));
        if !is_text {
            return Self {
                title: None,
                texts: vec![String::new(), String::new()],
            };
        }
        let is_whole = first + 1 == to;
        let mut texts = Vec::new();
        let mut i = first;
        loop {
            let text = said(scan.text(i), tongue);
            texts.extend(cut(&text));
            let hole = i + 1;
            let is_template = scan.text(i).ends_with('$') && scan.code(hole) == "{";
            let next = scan.skip(hole);
            if !is_template || next >= to || !scan.is_text(next) {
                break;
            }
            i = next;
        }
        if !is_format && i + 1 < to {
            // `'takes ' + card`
            texts.push(String::new());
        }
        Self {
            title: is_whole.then(|| said(scan.text(first), tongue)),
            texts,
        }
    }

    fn says_something(&self) -> bool {
        let mut texts = self.texts.iter();
        texts.any(|text| text.contains(char::is_alphanumeric))
    }

    /// What stands in the holes, if the name fits.
    fn filled(&self, name: &str, tongue: Tongue) -> Option<String> {
        // A run of Go writes `_` for each space.
        let plain = |text: &str| match tongue {
            Tongue::Go => text.replace(char::is_whitespace, "_"),
            _ => text.to_string(),
        };
        let name = plain(name);
        let (first, rest) = self.texts.split_first()?;
        let mut name = name.strip_prefix(&plain(first))?;
        let mut filled = String::new();
        for (at, text) in rest.iter().enumerate() {
            let text = plain(text);
            let is_last = at + 1 == rest.len();
            let found = if is_last {
                name.strip_suffix(&text).map(|before| (before, ""))
            } else {
                name.split_once(&text)
            };
            let (before, after) = found?;
            filled.push_str(before);
            filled.push(' ');
            name = after;
        }
        name.is_empty().then_some(filled)
    }
}

/// The parts of a text around `%s`, `$card` and `{0}`, which a table fills.
fn cut(text: &str) -> Vec<String> {
    let mut texts = vec![String::new()];
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        let next = rest.peek().copied().unwrap_or(' ');
        let is_hole = match c {
            '%' => next.is_alphanumeric() || matches!(next, '#' | '$' | '.' | '+' | '-'),
            '$' => next.is_alphabetic() || matches!(next, '_' | '#' | '{'),
            '{' => next.is_alphanumeric(),
            _ => false,
        };
        if !is_hole {
            if let Some(last) = texts.last_mut() {
                last.push(c);
            }
            continue;
        }
        match c {
            '%' => while rest.next().is_some_and(|c| !c.is_alphabetic() && c != '#') {},
            '{' => while rest.next().is_some_and(|c| c != '}') {},
            _ => {
                while rest
                    .next_if(|c| c.is_alphanumeric() || "_.#{}".contains(*c))
                    .is_some()
                {}
            }
        }
        texts.push(String::new());
    }
    texts
}
