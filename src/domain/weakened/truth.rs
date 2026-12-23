//! How much a condition asks: `sum == 2` asks for a value, `sum is not None`
//! only whether there is one.

use super::scan::{Scan, Tongue};
use super::strength::Asks;

/// How many parts of a condition are looked at.
const MAX_PARTS: usize = 64;
/// How many brackets and `!` can stand around a value.
const MAX_SIGNS: usize = 4;

type Range = (usize, usize);

/// How much is asked if this condition of Go must not be true.
pub(super) fn fails_if(scan: &Scan, condition: Range) -> Asks {
    match of_truth(scan, condition, false) {
        // `if ok { t.Fatal() }`
        Asks::Truth => Asks::More,
        asks => asks,
    }
}

/// A condition that has to be true, or must not be.
pub(super) fn of_truth(scan: &Scan, value: Range, is_true: bool) -> Asks {
    let ((from, to), is_true, is_cast) = bare(scan, value, is_true);
    let mut parts = Vec::new();
    let mut start = from;
    let mut is_and = true;
    for i in on_level(scan, from, to) {
        let next = (scan.code(i), scan.code(i + 1));
        let width = match next {
            ("&", "&") | ("|", "|") => 2,
            ("and" | "or", _) => 1,
            _ => continue,
        };
        is_and = matches!(next.0, "&" | "and");
        parts.push((start, i));
        start = i + width;
    }
    parts.push((start, to));
    let parts = parts.into_iter().filter(|(from, to)| from < to);
    let asks = parts.map(|part| of_part(scan, part, is_true, is_cast));
    // `!(a && b)` is `!a || !b`.
    let asks = if is_and == is_true {
        asks.max()
    } else {
        asks.min()
    };
    asks.unwrap_or(Asks::More)
}

fn of_part(scan: &Scan, value: Range, is_true: bool, is_cast: bool) -> Asks {
    let (value, is_true, is_cast_here) = bare(scan, value, is_true);
    // `a == 1 || true`
    let is_fixed = match scan.code(value.0) {
        "true" | "True" => is_true,
        "false" | "False" => !is_true,
        _ => false,
    };
    if is_fixed && value.0 + 1 == value.1 {
        return Asks::Little;
    }
    let Some((sign, at, right)) = comparison(scan, value) else {
        return if (is_cast || is_cast_here) && is_true {
            Asks::Little
        } else {
            of_value(scan, value, is_true)
        };
    };
    let (left, right) = ((value.0, at), (right, value.1));
    let any = |is: fn(&Scan, Range) -> bool| is(scan, left) || is(scan, right);
    let is_zero = scan.code(right.0) == "0" && right.0 + 1 == right.1;
    let is_little = match sign {
        Sign::Equal | Sign::NotEqual if (sign == Sign::NotEqual) == is_true => {
            // An error that is no null is a failure.
            any(is_nothing) && !any(is_failure) || is_zero && is_length(scan, left)
        }
        Sign::Equal | Sign::NotEqual => any(is_nothing) && any(is_failure),
        Sign::More => is_true && is_zero && is_length(scan, left),
        Sign::Other => false,
    };
    if is_little { Asks::Little } else { Asks::More }
}

/// A value without a comparison.
fn of_value(scan: &Scan, value: Range, is_true: bool) -> Asks {
    let (from, to) = value;
    if is_path(scan, value) {
        let last = scan.code(to - 1);
        let is_found = matches!(last, "ok" | "found" | "exists" | "present");
        let is_loose = matches!(scan.tongue(), Tongue::Script | Tongue::Python);
        return if is_true && (is_found || is_loose) {
            Asks::Little
        } else {
            Asks::Truth
        };
    }
    let open = scan
        .partner(to.saturating_sub(1))
        .filter(|open| *open > from && scan.code(*open) == "(");
    let Some(open) = open else {
        return Asks::Truth;
    };
    let name = match scan.before(open) {
        "!" => scan.before(open - 1),
        name => name,
    };
    let is_little = match name {
        "is_some" | "is_ok" | "isPresent" | "is_present" | "exists" | "isNotEmpty" | "nonEmpty"
        | "bool" | "Boolean" => is_true,
        "is_none" | "is_err" | "is_empty" | "isEmpty" | "isNull" | "is_null" | "isNil"
        | "isUndefined" => !is_true,
        "matches" => is_true && matches_all(scan, scan.inside(open)),
        _ => false,
    };
    if is_little { Asks::Little } else { Asks::Truth }
}

/// `matches!(a, Some(_))`, `matches!(a, _)`
fn matches_all(scan: &Scan, (from, to): Range) -> bool {
    let parts = scan.parts(from, to);
    parts.get(1).is_some_and(|&(from, to)| {
        let is_open = |i: usize| matches!(scan.code(i), "_" | ".");
        let (first, last) = scan.inside(from + 1);
        let is_all = scan.code(from) == "_" && from + 1 == to;
        is_all
            || matches!(scan.code(from), "Some" | "Ok")
                && last + 1 == to
                && first < last
                && (first..last).all(is_open)
    })
}

/// A value without the brackets and signs around it, whether it has to be true
/// then, and whether two signs made it a truth.
fn bare(scan: &Scan, (from, to): Range, is_true: bool) -> (Range, bool, bool) {
    let (mut from, mut to, mut is_true) = (from, to, is_true);
    let mut signs = 0;
    for _ in 0..MAX_SIGNS {
        if scan.code(from) == "(" && scan.partner(from) == to.checked_sub(1) {
            (from, to) = scan.inside(from);
        } else if from < to && matches!(scan.code(from), "!" | "not") {
            let rest = (from + 1, to);
            let is_all = scan.code(from) == "not" || comparison(scan, rest).is_none();
            if !is_all {
                break;
            }
            is_true = !is_true;
            signs += 1;
            from += 1;
        }
    }
    ((from, to), is_true, signs == 2)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sign {
    Equal,
    NotEqual,
    More,
    Other,
}

/// The sign that compares two values, where it stands, and what follows it.
fn comparison(scan: &Scan, (from, to): Range) -> Option<(Sign, usize, usize)> {
    on_level(scan, from, to).find_map(|i| {
        let next = scan.code(i + 1);
        let signs = (i + 1..i + 4).take_while(|&i| scan.code(i) == "=").count();
        let found = match scan.code(i) {
            "=" if next == "=" => (Sign::Equal, signs),
            "!" if next == "=" => (Sign::NotEqual, signs),
            "is" if next == "not" => (Sign::NotEqual, 1),
            "is" => (Sign::Equal, 0),
            ">" if scan.before(i) != "=" && scan.before(i) != "-" => {
                (if signs == 0 { Sign::More } else { Sign::Other }, signs)
            }
            "<" | "in" | "instanceof" => (Sign::Other, signs),
            _ => return None,
        };
        (i > from).then_some((found.0, i, i + 1 + found.1))
    })
}

/// The values on both sides of a comparison, or the only one.
pub(super) fn operands(scan: &Scan, value: Range) -> Vec<Range> {
    let (value, ..) = bare(scan, value, true);
    match comparison(scan, value) {
        Some((_, at, right)) => vec![(value.0, at), (right, value.1)],
        None => {
            // `a` in `a.is_some()`
            let is_little = [true, false].map(|it| of_value(scan, value, it) == Asks::Little);
            let open = scan.partner(value.1.saturating_sub(1));
            let dot = open.and_then(|open| open.checked_sub(2));
            let subject = dot
                .filter(|dot| *dot > value.0 && scan.code(*dot) == "." && is_little.contains(&true))
                .map(|dot| (value.0, dot));
            [value].into_iter().chain(subject).collect()
        }
    }
}

fn on_level(scan: &Scan, from: usize, to: usize) -> impl Iterator<Item = usize> {
    std::iter::successors(Some(from), |&i| Some(scan.skip(i)))
        .take(MAX_PARTS)
        .take_while(move |&i| i < to)
}

/// `None`, `null`, `''`, `[]`
pub(super) fn is_nothing(scan: &Scan, (from, to): Range) -> bool {
    let is_empty_list = to == from + 2 && scan.partner(from) == Some(from + 1);
    let text = scan.text(from);
    let is_word = matches!(
        text,
        "None"
            | "null"
            | "nil"
            | "undefined"
            | "\"\""
            | "''"
            | "``"
            | "'undefined'"
            | "\"undefined\""
    );
    to == from + 1 && is_word || is_empty_list
}

/// `len(a)`, `a.length`, `a.size()`
pub(super) fn is_length(scan: &Scan, (from, to): Range) -> bool {
    let last = to.saturating_sub(1);
    let name = match scan.partner(last).filter(|open| *open > from) {
        Some(open) => scan.before(open),
        None => scan.code(last),
    };
    matches!(name, "len" | "length" | "size" | "count" | "Len" | "Size")
}

/// Whether a value has the name of an error.
pub(super) fn is_failure(scan: &Scan, (from, to): Range) -> bool {
    let name = scan.code(to.saturating_sub(1)).to_ascii_lowercase();
    is_path(scan, (from, to)) && (name.contains("err") || name.contains("exception"))
}

/// `a.b[c]`
pub(super) fn is_path(scan: &Scan, (from, to): Range) -> bool {
    from < to
        && on_level(scan, from, to).all(|i| match scan.code(i) {
            "." | "[" => true,
            // `a is b` has two without a dot.
            _ => scan.is_word(i) && (i == from || scan.before(i) == "."),
        })
}
