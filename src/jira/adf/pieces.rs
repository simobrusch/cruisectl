//! Collects the pieces of one line of Markdown: styles, links, placeholders.

use pulldown_cmark::LinkType;

use super::line::{is_address, normal};
use super::placeholder::{Shelf, first_lookalike};
use super::tree::{Inline, Link, Style};

/// A piece of the line that is being read.
enum Piece {
    /// `escaped` is for a brace after a backslash, which starts no placeholder.
    Text {
        text: String,
        style: Style,
        escaped: bool,
    },
    Break,
}

/// A link or picture that is open.
struct Open {
    link: Option<Link>,
    /// Shown behind the text when there is no text, or when it isn't a link.
    tail: String,
    /// How many pieces the line had before it.
    start: usize,
}

#[derive(Default)]
pub(super) struct LineReader<'a> {
    shelf: Option<&'a Shelf>,
    /// What looks like a placeholder but isn't one of ours.
    pub unknown: Vec<String>,
    pieces: Vec<Piece>,
    /// How many of each are open.
    pub strong: usize,
    pub em: usize,
    pub strike: usize,
    links: Vec<Open>,
}

impl<'a> LineReader<'a> {
    pub fn new(shelf: Option<&'a Shelf>) -> Self {
        Self {
            shelf,
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    fn style(&self) -> Style {
        Style {
            strong: self.strong > 0,
            em: self.em > 0,
            strike: self.strike > 0,
            code: false,
            link: self.links.iter().find_map(|open| open.link.clone()),
        }
    }

    pub fn plain(&mut self, text: &str) {
        self.push(text, self.style());
    }

    fn push(&mut self, text: &str, style: Style) {
        self.pieces.push(Piece::Text {
            text: text.into(),
            style,
            escaped: false,
        });
    }

    pub fn hard_break(&mut self) {
        self.pieces.push(Piece::Break);
    }

    /// Code goes together with a link only.
    pub fn code(&mut self, text: &str) {
        let style = Style {
            code: true,
            link: self.style().link,
            ..Style::default()
        };
        self.push(text, style);
    }

    /// `escaped` if a backslash stands before the text.
    pub fn text(&mut self, text: &str, escaped: bool) {
        match text.strip_prefix('{').filter(|_| escaped) {
            Some(rest) => {
                self.pieces.push(Piece::Text {
                    text: "{".into(),
                    style: self.style(),
                    escaped,
                });
                self.plain(rest);
            }
            None => self.plain(text),
        }
    }

    pub fn open_link(&mut self, kind: LinkType, target: &str, title: &str) {
        let href = match kind {
            LinkType::Email if !target.starts_with("mailto:") => format!("mailto:{target}"),
            _ => target.to_string(),
        };
        let pointed = matches!(kind, LinkType::Autolink | LinkType::Email);
        let (start, end) = if pointed {
            ("<", ">".to_string())
        } else {
            ("[", written_target(target, title))
        };
        self.open_target(&href, title, start, end);
    }

    /// Jira needs pictures as uploaded files, so an address becomes a link.
    pub fn open_image(&mut self, target: &str, title: &str) {
        self.open_target(target, title, "![", written_target(target, title));
    }

    fn open_target(&mut self, href: &str, title: &str, start: &str, end: String) {
        let link = is_address(href).then(|| Link {
            title: title.into(),
            ..Link::to(href)
        });
        let tail = if link.is_some() {
            href.into()
        } else {
            self.plain(start);
            end
        };
        self.links.push(Open {
            link,
            tail,
            start: self.pieces.len(),
        });
    }

    pub fn close_link(&mut self) {
        let Some(open) = self.links.last() else {
            return;
        };
        // A placeholder can't be a link, so it doesn't show the address.
        let is_text = |piece: &Piece| match piece {
            Piece::Text { text, .. } => {
                let text = text.trim();
                let held = self.shelf.and_then(|shelf| shelf.find(text));
                !text.is_empty() && held.is_none()
            }
            Piece::Break => false,
        };
        let empty = !self.pieces.iter().skip(open.start).any(is_text);
        if open.link.is_none() || empty {
            let tail = open.tail.clone();
            self.plain(&tail);
        }
        self.links.pop();
    }

    pub fn take(&mut self) -> Vec<Inline> {
        let mut words = Vec::new();
        let mut run: Option<(String, Style)> = None;
        for piece in std::mem::take(&mut self.pieces) {
            match (&mut run, piece) {
                (
                    Some((before, style)),
                    Piece::Text {
                        text,
                        style: same,
                        escaped: false,
                    },
                ) if *style == same => {
                    before.push_str(&text);
                }
                (
                    _,
                    Piece::Text {
                        text,
                        style,
                        escaped,
                    },
                ) => {
                    words.extend(self.with_held(run.take()));
                    if escaped {
                        words.push(Inline::Text(text, style));
                    } else {
                        run = Some((text, style));
                    }
                }
                (_, Piece::Break) => {
                    words.extend(self.with_held(run.take()));
                    words.push(Inline::Break);
                }
            }
        }
        words.extend(self.with_held(run));
        normal(words)
    }

    /// The text with the placeholders found in it.
    fn with_held(&mut self, run: Option<(String, Style)>) -> Vec<Inline> {
        let Some((text, style)) = run else {
            return Vec::new();
        };
        let Some(shelf) = self.shelf.filter(|_| !style.code) else {
            return vec![Inline::Text(text, style)];
        };
        let mut out = Vec::new();
        let mut rest = text.as_str();
        while let Some(range) = first_lookalike(rest) {
            let found = &rest[range.clone()];
            out.push(Inline::Text(rest[..range.start].into(), style.clone()));
            match shelf.find(found) {
                Some(place) => out.push(Inline::Held(place)),
                None => {
                    self.unknown.push(found.into());
                    out.push(Inline::Text(found.into(), style.clone()));
                }
            }
            rest = &rest[range.end..];
        }
        out.push(Inline::Text(rest.into(), style));
        out
    }
}

/// The end of a link that we don't make, as it stood in the text.
fn written_target(target: &str, title: &str) -> String {
    if title.is_empty() {
        format!("]({target})")
    } else {
        format!("]({target} \"{title}\")")
    }
}
