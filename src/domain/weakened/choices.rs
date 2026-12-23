//! What a fixed value leaves out in JavaScript: `false && a`, `true || a` and
//! `false ? a : b`.

use super::scan::Scan;
use super::statements::{Fixed, ends_line, fixed};

/// How many `!` can stand before a value.
const MAX_SIGNS: usize = 4;

/// Code that never runs, and how many tokens were read to find its end.
pub(super) struct Dead {
    pub range: Option<(usize, usize)>,
    pub searched: usize,
}

impl Dead {
    pub(super) const NONE: Self = Self {
        range: None,
        searched: 0,
    };

    pub(super) fn block(range: (usize, usize)) -> Self {
        Self {
            range: Some(range),
            searched: 0,
        }
    }

    /// Its end was searched word by word.
    pub(super) fn searched(from: usize, to: usize) -> Self {
        Self {
            range: Some((from, to)),
            searched: (to - from.min(to)).max(1),
        }
    }

    pub(super) fn end(&self) -> usize {
        self.range.map_or(0, |(_, to)| to)
    }
}

/// `false && ...` and `true || ...`
pub(super) fn behind_value(scan: &Scan, i: usize) -> Dead {
    let sign = scan.code(i);
    if scan.code(i + 1) != sign || scan.before(i) == sign {
        return Dead::NONE;
    }
    let is_dead = if sign == "&" {
        Fixed::False
    } else {
        Fixed::True
    };
    if value_before(scan, i) != Some(is_dead) {
        return Dead::NONE;
    }
    Dead::searched(i + 2, expression_end(scan, i + 2, sign))
}

/// `false ? ... : a` and `true ? a : ...`
pub(super) fn behind_choice(scan: &Scan, i: usize) -> Dead {
    // `a?.b` and `a ?? b` are no choices.
    if matches!(scan.code(i + 1), "." | "?") || scan.before(i) == "?" {
        return Dead::NONE;
    }
    let Some(value) = value_before(scan, i) else {
        return Dead::NONE;
    };
    let colon = expression_end(scan, i + 1, "?");
    if scan.code(colon) != ":" {
        return Dead {
            range: None,
            searched: colon - i,
        };
    }
    if value != Fixed::True {
        return Dead::searched(i + 1, colon);
    }
    let end = expression_end(scan, colon + 1, "?");
    Dead {
        searched: end - i,
        ..Dead::searched(colon + 1, end)
    }
}

/// The value that ends before a sign, if it is always the same and nothing else
/// belongs to it.
fn value_before(scan: &Scan, sign: usize) -> Option<Fixed> {
    let last = sign.checked_sub(1)?;
    let mut from = match scan.code(last) {
        ")" => scan.partner(last)?,
        _ => last,
    };
    for _ in 0..MAX_SIGNS {
        if scan.before(from) == "!" {
            from -= 1;
        }
    }
    starts_value(scan, from).then(|| fixed(scan, from, sign))?
}

/// Whether a value starts here, and is no part of a longer one.
fn starts_value(scan: &Scan, i: usize) -> bool {
    let sign = i.checked_sub(2).map_or("", |i| scan.code(i));
    match scan.before(i) {
        "" => !scan.is_text(i.saturating_sub(1)) || i == 0 || scan.is_first(i),
        ";" | "{" | "}" | "(" | ")" | "[" | "," | ":" | "return" | "else" => true,
        // `a ?? b` and `a == b` are longer values.
        "?" => sign != "?",
        "=" => !matches!(sign, "=" | "!" | "<" | ">"),
        ">" => sign == "=",
        "]" => scan.is_first(i),
        _ => scan.is_word(i - 1) && scan.is_first(i),
    }
}

/// Where the part ends that starts at `from`: behind `&&`, `||` or in a choice.
fn expression_end(scan: &Scan, from: usize, sign: &str) -> usize {
    let len = scan.tokens.len();
    let mut choices = 0_usize;
    let mut i = from;
    while i < len {
        let next = (scan.code(i), scan.code(i + 1));
        match next.0 {
            ")" | "]" | "}" | "," | ";" => return i,
            "?" if matches!(next.1, "." | "?") => {
                i += 2;
                continue;
            }
            // `a && b ? c : d` chooses by both.
            "?" if sign != "?" => return i,
            "?" => choices += 1,
            ":" if choices == 0 => return i,
            ":" => choices -= 1,
            "|" if sign == "&" && next.1 == "|" => return i,
            _ => {}
        }
        i = scan.skip(i);
        if i < len && ends_line(scan, from, i) {
            return i;
        }
    }
    len
}
