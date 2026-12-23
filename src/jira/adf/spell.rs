//! Writes a line of text as Markdown.

use std::cmp::Reverse;

use super::escape::{Spot, escape, is_entity};
use super::line::first_address;
use super::placeholder::Shelf;
use super::tree::{Inline, Link, Style};

/// How carefully a line is written. The first way reads best, the others are
/// for lines that it doesn't get right.
#[derive(Clone, Copy, Debug)]
pub(super) struct Care {
    pub escape_all: bool,
    /// `_a_` instead of `*a*`.
    pub underscores: bool,
}

pub(super) const WAYS: [Care; 3] = [
    Care {
        escape_all: false,
        underscores: false,
    },
    Care {
        escape_all: true,
        underscores: false,
    },
    Care {
        escape_all: true,
        underscores: true,
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Strong,
    Em,
    Strike,
    Link,
}

const MARKS: [Mark; 4] = [Mark::Strong, Mark::Em, Mark::Strike, Mark::Link];

pub(super) struct Speller<'a> {
    pub shelf: &'a Shelf,
    pub care: Care,
    pub in_cell: bool,
}

/// A line while it is written.
struct Draft {
    styles: Vec<Style>,
    /// For each word, behind which word each of its marks ends.
    ends: Vec<[usize; 4]>,
    /// The marks that are open, the outermost first.
    open: Vec<Mark>,
    text: String,
}

impl Speller<'_> {
    pub fn line(&self, words: &[Inline]) -> String {
        let styles = styles(words);
        let mut draft = Draft {
            ends: ends(&styles),
            styles,
            open: Vec::new(),
            text: String::new(),
        };
        for (at, word) in words.iter().enumerate() {
            let bare = self.bare_address(words, at);
            let marks = MARKS
                .into_iter()
                .filter(|mark| has(&draft.styles[at], *mark));
            // A bare address is a link by itself.
            let marks: Vec<_> = marks
                .filter(|mark| bare.is_none() || *mark != Mark::Link)
                .collect();
            self.close(&mut draft, at, &marks);
            // Nothing opens in front of a space. It follows behind it.
            let (space, rest) = split_space(word);
            draft.text.push_str(space);
            let line_start = draft.text.is_empty() || draft.text.ends_with('\n');
            let opened = rest.is_some() && self.open(&mut draft, at, &marks);
            let written = match (bare, rest) {
                (Some(address), _) => address,
                (None, Some(text)) => self.text(text, &draft.styles[at], line_start && !opened),
                (None, None) => self.other(word),
            };
            draft.text.push_str(&written);
        }
        self.close(&mut draft, words.len(), &[]);
        draft.text
    }

    /// Closes the marks that don't go on in this word, and those inside them.
    fn close(&self, draft: &mut Draft, at: usize, marks: &[Mark]) {
        let Some(before) = at.checked_sub(1).and_then(|at| draft.styles.get(at)) else {
            return;
        };
        let goes_on = |mark: &&Mark| {
            let next = draft.styles.get(at).filter(|_| marks.contains(mark));
            next.is_some_and(|next| continues(before, next, **mark))
        };
        let kept = draft.open.iter().take_while(goes_on).count();
        for mark in draft.open.drain(kept..).rev() {
            draft.text.push_str(&self.closing(mark, before));
        }
    }

    /// Opens the marks that aren't open yet. What lasts longest goes outside.
    fn open(&self, draft: &mut Draft, at: usize, marks: &[Mark]) -> bool {
        let fresh = marks.iter().filter(|mark| !draft.open.contains(mark));
        let mut fresh: Vec<Mark> = fresh.copied().collect();
        fresh.sort_by_key(|mark| Reverse(draft.ends[at][*mark as usize]));
        for mark in &fresh {
            draft.text.push_str(self.opening(*mark));
        }
        let any = !fresh.is_empty();
        draft.open.extend(fresh);
        any
    }

    fn other(&self, word: &Inline) -> String {
        match word {
            Inline::Break => "\\\n".into(),
            Inline::Held(place) => {
                let placeholder = self.shelf.placeholder(*place);
                placeholder.map(ToString::to_string).unwrap_or_default()
            }
            Inline::Text(..) => String::new(),
        }
    }

    fn text(&self, text: &str, style: &Style, line_start: bool) -> String {
        if style.code {
            return self.for_cell(code(text));
        }
        let spot = Spot {
            line_start,
            in_link: style.link.is_some(),
            in_cell: self.in_cell,
        };
        escape(text, spot, self.care.escape_all)
    }

    fn opening(&self, mark: Mark) -> &'static str {
        match mark {
            Mark::Strong => "**",
            Mark::Em if self.care.underscores => "_",
            Mark::Em => "*",
            Mark::Strike => "~~",
            Mark::Link => "[",
        }
    }

    fn closing(&self, mark: Mark, style: &Style) -> String {
        match (mark, &style.link) {
            (Mark::Link, Some(link)) => self.for_cell(format!("]({})", target(link))),
            _ => self.opening(mark).into(),
        }
    }

    /// A table splits its cells at each `|`, even in code and addresses.
    fn for_cell(&self, text: String) -> String {
        if self.in_cell {
            text.replace('|', "\\|")
        } else {
            text
        }
    }

    /// How a link whose text is its own address is written: as it is if we
    /// would find it again, else in angle brackets.
    fn bare_address(&self, words: &[Inline], at: usize) -> Option<String> {
        let Inline::Text(text, style) = &words[at] else {
            return None;
        };
        let link = style.link.as_ref().filter(|_| !style.code)?;
        let web = first_address(text).is_some_and(|(start, _)| start == 0);
        if !web || link.href != *text || !link.title.is_empty() {
            return None;
        }
        let plain = Style {
            link: None,
            ..style.clone()
        };
        let same_style = |word: Option<&Inline>| match word {
            Some(Inline::Text(words, near)) if *near == plain => Some(words.clone()),
            _ => None,
        };
        let before = at.checked_sub(1).and_then(|at| same_style(words.get(at)));
        let after = same_style(words.get(at + 1)).unwrap_or_default();
        let free = before.is_none_or(|before| !before.ends_with(char::is_alphanumeric));
        let found = first_address(&format!("{text}{after}")) == Some((0, text.len()));
        if free && found && !self.care.escape_all && !has_signs(text) {
            return Some(text.clone());
        }
        Some(self.for_cell(format!("<{text}>")))
    }
}

/// The spaces at the start of a text, and what follows them.
fn split_space(word: &Inline) -> (&str, Option<&str>) {
    match word {
        Inline::Text(text, style) if style.code => ("", Some(text)),
        Inline::Text(text, _) => {
            let rest = text.trim_start();
            let space = &text[..text.len() - rest.len()];
            (space, Some(rest).filter(|rest| !rest.is_empty()))
        }
        _ => ("", None),
    }
}

/// The style of each word. A break has what both sides share, so that it
/// doesn't end anything.
fn styles(words: &[Inline]) -> Vec<Style> {
    let own = |word: Option<&Inline>| match word {
        Some(Inline::Text(_, style)) => style.clone(),
        _ => Style::default(),
    };
    let style = |(at, word): (usize, &Inline)| match word {
        Inline::Break => {
            let before = at.checked_sub(1).and_then(|at| words.get(at));
            own(before).shared(&own(words.get(at + 1)))
        }
        word => own(Some(word)),
    };
    words.iter().enumerate().map(style).collect()
}

/// For each word, behind which word each of its marks ends.
fn ends(styles: &[Style]) -> Vec<[usize; 4]> {
    let mut all = vec![[0; 4]; styles.len()];
    for at in (0..styles.len()).rev() {
        for mark in MARKS {
            let next = styles.get(at + 1);
            let goes_on = next.is_some_and(|next| continues(&styles[at], next, mark));
            all[at][mark as usize] = if goes_on {
                all[at + 1][mark as usize]
            } else {
                at + 1
            };
        }
    }
    all
}

fn has(style: &Style, mark: Mark) -> bool {
    match mark {
        Mark::Strong => style.strong,
        Mark::Em => style.em,
        Mark::Strike => style.strike,
        Mark::Link => style.link.is_some(),
    }
}

fn continues(style: &Style, next: &Style, mark: Mark) -> bool {
    has(style, mark) && has(next, mark) && (mark != Mark::Link || style.link == next.link)
}

/// Whether Markdown would see more than an address in it.
fn has_signs(address: &str) -> bool {
    let bytes = address.as_bytes();
    let letter = |at: Option<usize>| {
        let byte = at.and_then(|at| bytes.get(at));
        byte.is_some_and(u8::is_ascii_alphanumeric)
    };
    address.char_indices().any(|(at, c)| match c {
        '_' => !letter(at.checked_sub(1)) || !letter(Some(at + 1)),
        '&' => is_entity(&address[at..]),
        c => "*~`\\[]|{".contains(c),
    })
}

fn target(link: &Link) -> String {
    let escaped = |text: &str, signs: &str| -> String {
        let mut out = String::new();
        for (at, c) in text.char_indices() {
            if signs.contains(c) || (c == '&' && is_entity(&text[at..])) {
                out.push('\\');
            }
            out.push(c);
        }
        out
    };
    let href = if link.href.contains(['(', ')', '<', '>']) {
        format!("<{}>", escaped(&link.href, "\\<>"))
    } else {
        escaped(&link.href, "\\")
    };
    if link.title.is_empty() {
        href
    } else {
        format!("{href} \"{}\"", escaped(&link.title, "\\\""))
    }
}

/// Code between enough backticks for those inside.
fn code(text: &str) -> String {
    let ticks = "`".repeat(longest_run(text, '`') + 1);
    let spaced = text.starts_with(' ') && text.ends_with(' ') && text.chars().any(|c| c != ' ');
    if spaced || text.starts_with('`') || text.ends_with('`') {
        format!("{ticks} {text} {ticks}")
    } else {
        format!("{ticks}{text}{ticks}")
    }
}

pub(super) fn longest_run(text: &str, sign: char) -> usize {
    let runs = text.split(|c| c != sign);
    runs.map(|run| run.chars().count()).max().unwrap_or(0)
}
