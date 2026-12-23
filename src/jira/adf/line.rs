//! One form for each line of text, however it was written: pieces of the same
//! style are joined, bare addresses are links, and spaces at the edge of a
//! style don't have it, because Markdown can't say that.

use super::tree::{Inline, Link, Style};
use crate::clean::clean;

pub(super) fn normal(raw: Vec<Inline>) -> Vec<Inline> {
    let lines = joined(raw.into_iter().flat_map(split_lines));
    let linked = joined(lines.into_iter().flat_map(find_links));
    trimmed(joined(spaces(linked)))
}

/// Whether we make a link to it: only web and mail addresses, and none that
/// hides something.
pub(super) fn is_address(href: &str) -> bool {
    let after = |scheme| strip_scheme(href, scheme).is_some_and(|rest| !rest.is_empty());
    let known = after("https://") || after("http://") || after("mailto:");
    known && !href.contains(char::is_whitespace) && clean(href) == href
}

fn strip_scheme<'a>(text: &'a str, scheme: &str) -> Option<&'a str> {
    let start = text.get(..scheme.len())?;
    start
        .eq_ignore_ascii_case(scheme)
        .then(|| &text[scheme.len()..])
}

/// Joins neighbors of the same style and drops empty pieces.
fn joined(pieces: impl IntoIterator<Item = Inline>) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    for piece in pieces {
        match (out.last_mut(), piece) {
            (_, Inline::Text(text, _)) if text.is_empty() => {}
            (Some(Inline::Text(before, style)), Inline::Text(text, same)) if *style == same => {
                before.push_str(&text);
            }
            (_, piece) => out.push(piece),
        }
    }
    out
}

/// A line break inside a text is one of its own.
fn split_lines(piece: Inline) -> Vec<Inline> {
    let Inline::Text(text, style) = piece else {
        return vec![piece];
    };
    let mut out = Vec::new();
    for (at, line) in text.split('\n').enumerate() {
        if at > 0 {
            out.push(Inline::Break);
        }
        let line = if style.code {
            line.to_string()
        } else {
            line.replace('\t', " ")
        };
        out.push(Inline::Text(line, style.clone()));
    }
    out
}

fn find_links(piece: Inline) -> Vec<Inline> {
    let (text, style) = match piece {
        Inline::Text(text, style) if !style.code && style.link.is_none() => (text, style),
        other => return vec![other],
    };
    let mut out = Vec::new();
    let mut rest = text.as_str();
    while let Some((start, end)) = first_address(rest) {
        let href = &rest[start..end];
        let linked = Style {
            link: Some(Link::to(href)),
            ..style.clone()
        };
        out.push(Inline::Text(rest[..start].into(), style.clone()));
        out.push(Inline::Text(href.into(), linked));
        rest = &rest[end..];
    }
    out.push(Inline::Text(rest.into(), style));
    out
}

/// Where the first bare web address starts and ends.
pub(super) fn first_address(text: &str) -> Option<(usize, usize)> {
    let mut before = ' ';
    for (start, c) in text.char_indices() {
        if matches!(c, 'h' | 'H') && !before.is_alphanumeric() {
            let rest = &text[start..];
            if let Some(length) = address_length(rest) {
                return Some((start, start + length));
            }
        }
        before = c;
    }
    None
}

fn address_length(text: &str) -> Option<usize> {
    let host = strip_scheme(text, "https://").or_else(|| strip_scheme(text, "http://"))?;
    host.chars().next().filter(|c| c.is_alphanumeric())?;
    let end = text.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`'));
    let address = without_punctuation(&text[..end.unwrap_or(text.len())]);
    is_address(address).then_some(address.len())
}

/// Leaves out what belongs to the sentence around an address.
fn without_punctuation(address: &str) -> &str {
    let count = |bracket: char| address.matches(bracket).count();
    let mut round = count(')').saturating_sub(count('('));
    let mut square = count(']').saturating_sub(count('['));
    address.trim_end_matches(|c: char| {
        let extra = match c {
            ')' => &mut round,
            ']' => &mut square,
            _ => {
                return matches!(
                    c,
                    '.' | ',' | ':' | ';' | '!' | '?' | '\'' | '*' | '_' | '~'
                );
            }
        };
        let trim = *extra > 0;
        *extra = extra.saturating_sub(1);
        trim
    })
}

/// Gives each space the style that the text on both sides shares.
fn spaces(pieces: Vec<Inline>) -> Vec<Inline> {
    let mut parts: Vec<Inline> = Vec::new();
    let mut blank: Vec<bool> = Vec::new();
    for piece in pieces.into_iter().flat_map(split_spaces) {
        let is_blank = matches!(&piece, Inline::Text(text, style) if is_blank(text, style));
        match (parts.last_mut(), piece) {
            (Some(Inline::Text(before, _)), Inline::Text(text, _))
                if is_blank && blank.last() == Some(&true) =>
            {
                before.push_str(&text);
            }
            (_, piece) => {
                parts.push(piece);
                blank.push(is_blank);
            }
        }
    }
    let style_at = |at: Option<usize>| match at.and_then(|at| parts.get(at)) {
        Some(Inline::Text(_, style)) => style.clone(),
        _ => Style::default(),
    };
    let restyled = parts.iter().enumerate().map(|(at, part)| match part {
        Inline::Text(text, _) if blank[at] => {
            let (left, right) = (style_at(at.checked_sub(1)), style_at(Some(at + 1)));
            Inline::Text(text.clone(), left.shared(&right))
        }
        other => other.clone(),
    });
    restyled.collect()
}

fn is_blank(text: &str, style: &Style) -> bool {
    !style.code && text.chars().all(char::is_whitespace)
}

/// Pieces of only spaces and pieces without any at the edges.
fn split_spaces(piece: Inline) -> Vec<Inline> {
    let (text, style) = match piece {
        Inline::Text(text, style) if !style.code => (text, style),
        other => return vec![other],
    };
    let inner = text.trim_start();
    let start = text.len() - inner.len();
    let end = start + inner.trim_end().len();
    [&text[..start], &text[start..end], &text[end..]]
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(|part| Inline::Text(part.into(), style.clone()))
        .collect()
}

/// Without spaces at the start and end of each line, and without breaks at the
/// end of all.
fn trimmed(pieces: Vec<Inline>) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    for piece in pieces {
        match piece {
            Inline::Text(text, style) if !style.code && at_line_start(&out) => {
                out.push(Inline::Text(text.trim_start_matches(' ').into(), style));
            }
            Inline::Break => {
                trim_end(&mut out);
                out.push(Inline::Break);
            }
            other => out.push(other),
        }
    }
    trim_end(&mut out);
    while out.last() == Some(&Inline::Break) {
        out.pop();
    }
    joined(out)
}

fn at_line_start(line: &[Inline]) -> bool {
    match line.last() {
        None | Some(Inline::Break) => true,
        Some(Inline::Text(text, _)) => text.is_empty(),
        Some(Inline::Held(_)) => false,
    }
}

fn trim_end(line: &mut Vec<Inline>) {
    while let Some(Inline::Text(text, style)) = line.last_mut() {
        if !style.code {
            text.truncate(text.trim_end_matches(' ').len());
        }
        if !text.is_empty() {
            break;
        }
        line.pop();
    }
}
