//! Markers in comments, such as `// eslint-disable-line`.

use super::WeakKind;
use super::collector::Collector;
use super::reading::{About, Mark, OPEN, Start};
use super::scan::Comment;

/// A marker and what its rules look like.
pub(super) struct Marker {
    pub start: &'static str,
    pub kind: WeakKind,
    pub tool: &'static str,
    pub reach: Reach,
    pub rules: Rules,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// The code on its line, or on the next one.
    Line,
    /// Everything up to another comment, or to the end.
    Rest,
    /// The same if it starts its line, or else the code on it.
    RestIfAlone,
    /// The file, wherever it stands.
    File,
    /// It ends another one.
    End,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rules {
    /// It names none, or what follows is only a reason.
    None,
    /// `a, b` up to `--` or another comment.
    List,
    /// The same, but after `:`, `=` or in brackets. Without them it means all.
    Marked,
    /// Codes such as `E501` after `:`, with commas or only spaces between them.
    Codes,
    /// One word.
    Word,
    /// Words up to `--` or another comment.
    Words,
}

/// Adds a mark if this piece of a comment starts with one of the markers. The
/// first one that fits counts, so longer ones have to come first.
pub(super) fn marks_in(
    found: &mut Collector,
    piece: &str,
    markers: &[Marker],
    comment: &Comment,
    line: u32,
) {
    let Some((marker, rest)) = markers
        .iter()
        .find_map(|marker| Some((marker, after(piece, marker.start)?)))
    else {
        return;
    };
    let rules = rules(rest, marker.rules);
    // `istanbul ignore file` and `v8 ignore start`
    let reach = match (marker.reach, &rules[..]) {
        (_, ["file"]) => Reach::File,
        (Reach::Line, ["start"]) => Reach::Rest,
        (Reach::Line, ["stop" | "end"]) => Reach::End,
        (Reach::RestIfAlone, _) if found.scan.starts_line(comment) => Reach::Rest,
        (reach, _) => reach,
    };
    let size = match rules[..] {
        ["next"] => count_behind(rest, "next"),
        _ => 1,
    };
    let mark = Mark::new(marker.kind, marker.tool, line, piece).with_size(size);
    let at = comment.next;
    match reach {
        Reach::End => {
            let is_word = matches!(rules[..], ["stop" | "end"]);
            let rules = if is_word { &[] } else { &rules[..] };
            found.close((marker.kind, marker.tool), rules, at);
        }
        Reach::Rest | Reach::File => {
            let from = if reach == Reach::File { 0 } else { at };
            let mark = mark.at(at).with_range(Some((from, OPEN)));
            for mark in mark.for_each(&rules) {
                if reach == Reach::File {
                    found.mark(mark);
                } else {
                    found.open(mark);
                }
            }
        }
        Reach::Line | Reach::RestIfAlone => {
            let place = About::Code(found.scan.place_of(comment));
            let start = Start::Line(found.scan.start_beside(comment));
            // Behind the code on its line, it still belongs to that.
            let mark = mark
                .at(at.saturating_sub(usize::from(found.scan.is_behind_code(comment))))
                .about(place)
                .starting(start);
            for mark in mark.for_each(&rules) {
                found.mark(mark);
            }
        }
    }
}

/// What follows the marker, which has to end there. Upper case doesn't matter,
/// and a space may be any number of them.
fn after<'a>(piece: &'a str, marker: &str) -> Option<&'a str> {
    let mut rest = piece;
    for part in marker.split(' ') {
        rest = rest.trim_start();
        let start = rest.get(..part.len())?;
        if !start.eq_ignore_ascii_case(part) {
            return None;
        }
        rest = &rest[part.len()..];
    }
    let ends = |c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_'));
    rest.chars().next().is_none_or(ends).then_some(rest)
}

fn rules(rest: &str, form: Rules) -> Vec<&str> {
    let list = match form {
        Rules::None => return Vec::new(),
        Rules::Word => return first_word(rest).into_iter().collect(),
        Rules::Codes => return codes(rest),
        Rules::List => rest.trim_start_matches(':'),
        Rules::Words => rest,
        Rules::Marked => match rest.trim_start().chars().next() {
            Some('[') => rest.trim_start()[1..].split(']').next().unwrap_or(""),
            Some(':' | '=') => &rest.trim_start()[1..],
            _ => return Vec::new(),
        },
    };
    let end = [" --", "//", "#", "*/"]
        .iter()
        .filter_map(|end| list.find(end))
        .min();
    list[..end.unwrap_or(list.len())]
        .split(|c: char| c == ',' || form == Rules::Words && c.is_whitespace())
        .filter_map(first_word)
        .collect()
}

/// The number in `ignore next 3`.
fn count_behind(rest: &str, word: &str) -> usize {
    let number = rest.trim_start().strip_prefix(word).and_then(first_word);
    number.and_then(|number| number.parse().ok()).unwrap_or(1)
}

fn first_word(text: &str) -> Option<&str> {
    let word = text.split_whitespace().next()?.trim_end_matches(':');
    (!word.is_empty()).then_some(word)
}

fn codes(rest: &str) -> Vec<&str> {
    let Some(list) = rest.trim_start().strip_prefix(':') else {
        return Vec::new();
    };
    let is_code = |word: &&str| {
        word.starts_with(|c: char| c.is_ascii_uppercase())
            && word.ends_with(|c: char| c.is_ascii_digit())
    };
    list.split(|c: char| c == ',' || c.is_whitespace())
        .filter(is_code)
        .collect()
}

/// The lines of a comment without its frame of slashes and stars, each with its
/// number.
pub(super) fn lines<'a>(
    source: &'a str,
    comment: &Comment,
) -> impl Iterator<Item = (u32, &'a str)> {
    source[comment.start..comment.end]
        .split('\n')
        .zip(comment.line..)
        .map(|(text, line)| (line, trimmed(text)))
}

fn trimmed(text: &str) -> &str {
    let frame = |c: char| c.is_whitespace() || matches!(c, '/' | '*');
    text.trim_start_matches(frame)
        .trim_end()
        .trim_end_matches("*/")
        .trim_end()
}
