//! The assertions of a file: what each one looks at, and how much it asks.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use super::chain::Chain;
use super::doubt::Doubts;
use super::scan::{Scan, Tongue};
use super::statements::fixed;
use super::strength::{Asks, asks};
use super::truth::{fails_if, operands};

/// How many tokens of an assertion are read at its start, and at its end.
const MAX_ASSERTION: usize = 64;
const MAX_END: usize = 32;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Check {
    /// The token at which it stands.
    pub at: usize,
    /// Equal assertions have an equal number, whatever their format, their
    /// comments and their message. It is never saved.
    pub number: u32,
    pub asks: Asks,
    /// A number for each value that it looks at.
    pub values: Vec<u32>,
    /// How many blocks around it may keep it from running, or from failing.
    pub doubts: usize,
    /// Outside of tests, the name of the function that it is in.
    pub home: Option<u32>,
    /// Where it stands in the source.
    pub bytes: (usize, usize),
}

type Range = (usize, usize);

/// An assertion before anybody asked how strict it is.
pub(super) struct Call {
    pub at: usize,
    /// The token behind it.
    pub end: usize,
    pub values: Vec<Range>,
    pub chain: Chain,
}

/// All assertions that say something, in the order of the file.
pub(super) fn checks(
    scan: &Scan,
    is_assertion: fn(&Scan, usize) -> bool,
    tests: &HashSet<usize>,
) -> Vec<Check> {
    let mut doubts = Doubts::new(scan, tests);
    let mut found = Vec::new();
    // Two messages of Go in the same block are one assertion.
    let mut last_block = None;
    for i in (0..scan.tokens.len()).filter(|&i| is_assertion(scan, i)) {
        let is_failure = is_failure(scan, i);
        let condition = scan.condition_range(i).filter(|_| is_failure);
        let condition = condition.filter(|(from, _)| scan.code(*from) == "if");
        let block = condition.and_then(|_| scan.outer(i));
        if block.is_some() && block == last_block {
            continue;
        }
        last_block = block;
        let check = match condition {
            _ if !is_failure => check(scan, i),
            Some((from, to)) => failure(scan, i, (from + 1, to)),
            None => Some(plain_failure(scan, i)),
        };
        // The condition of a failure is what it checks.
        let start = condition.map_or(i, |(from, _)| from);
        found.extend(check.map(|check| Check {
            doubts: doubts.around(start),
            ..check
        }));
    }
    found
}

/// `t.Fatal(...)`. The condition around it says what is checked.
fn is_failure(scan: &Scan, i: usize) -> bool {
    let names = ["Error", "Errorf", "Fatal", "Fatalf", "Fail", "FailNow"];
    scan.tongue() == Tongue::Go
        && names.contains(&scan.code(i))
        && !matches!(owner(scan, i), "assert" | "require" | "is")
}

/// A failure without a condition, as in a `case`. They only differ in what they
/// say.
fn plain_failure(scan: &Scan, i: usize) -> Check {
    let end = scan.tokens.get(scan.skip(i + 1) - 1);
    Check {
        at: i,
        number: print(scan, &[]),
        asks: Asks::More,
        values: Vec::new(),
        doubts: 0,
        home: None,
        bytes: (
            scan.tokens[i].start,
            end.map_or(scan.source.len(), |token| token.end),
        ),
    }
}

fn failure(scan: &Scan, i: usize, (from, to): Range) -> Option<Check> {
    // `if err := pay(); err != nil`
    let asked = (from..to).rev().find(|&i| scan.code(i) == ";");
    let asked = (asked.map_or(from, |at| at + 1), to);
    if compares_itself(scan, asked, "!") {
        return None;
    }
    let plain = plain_failure(scan, i);
    Some(Check {
        number: print(scan, &[(from, to)]),
        asks: fails_if(scan, asked),
        values: numbers(scan, &operands(scan, asked)),
        bytes: (scan.tokens[from - 1].start, plain.bytes.1),
        ..plain
    })
}

fn check(scan: &Scan, i: usize) -> Option<Check> {
    let call = call(scan, i);
    let compares = scan.code(i) == "then"
        || scan.code(i).to_ascii_lowercase().contains("assert")
        || scan.code(i) == "expect"
        || matches!(owner(scan, i), "assert" | "require");
    if compares && is_trivial(scan, &call.values) {
        return None;
    }
    let asks = asks(scan, &call)?;
    let end = call.end.min(scan.tokens.len()).max(i + 1);
    let values = match call.values[..] {
        [only] => operands(scan, only),
        _ => call.values.clone(),
    };
    Some(Check {
        at: i,
        number: print(scan, &content(scan, &call)) ^ u32::from(is_forgotten(scan, &call)),
        asks,
        values: numbers(scan, &values),
        doubts: 0,
        home: None,
        bytes: (scan.tokens[i].start, scan.tokens[end - 1].end),
    })
}

/// The name before the dot.
pub(super) fn owner<'a>(scan: &Scan<'a>, i: usize) -> &'a str {
    i.checked_sub(2).map_or("", |i| scan.code(i))
}

/// The numbers of some values. To compare with `true` says nothing about them.
fn numbers(scan: &Scan, values: &[Range]) -> Vec<u32> {
    let is_flag = |(from, to): &Range| {
        from + 1 == *to && matches!(scan.code(*from), "true" | "false" | "True" | "False")
    };
    if values.iter().any(is_flag) {
        return Vec::new();
    }
    // `2` and `"Ada"` say nothing about what is looked at.
    let is_name = |i: usize| scan.is_word(i) && !scan.code(i).starts_with(char::is_numeric);
    let has_name = |(from, to): &&Range| (*from..*to).any(is_name);
    let values = values.iter().filter(has_name);
    values.map(|value| print(scan, &[*value])).collect()
}

/// How many values these compare. What follows is only a message.
fn compared(scan: &Scan, i: usize) -> Option<usize> {
    match (scan.tongue(), scan.code(i)) {
        (Tongue::Python, "assert") | (Tongue::Rust, "assert" | "debug_assert") => Some(1),
        (Tongue::Rust, "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne") => {
            Some(2)
        }
        _ => None,
    }
}

/// What counts of an assertion: all of it, but no message.
fn content(scan: &Scan, call: &Call) -> Vec<Range> {
    if compared(scan, call.at).is_none() || call.values.is_empty() {
        return vec![(call.at, call.end)];
    }
    let values = call.values.iter().copied();
    [(call.at, call.at + 1)].into_iter().chain(values).collect()
}

/// Of very long code, only the start, the end and the length count: assertions
/// can lie in each other, so reading all could take forever.
fn print(scan: &Scan, ranges: &[Range]) -> u32 {
    let mut hasher = DefaultHasher::new();
    for &(from, to) in ranges {
        let is_long = to.saturating_sub(from) > MAX_ASSERTION + MAX_END;
        let first = if is_long { from + MAX_ASSERTION } else { to };
        let last = if is_long { to - MAX_END } else { to };
        (from..first)
            .chain(last..to)
            .filter(|&i| !scan.is_last_comma(i))
            .for_each(|i| scan.content(i).hash(&mut hasher));
        is_long.then_some(to - from).hash(&mut hasher);
    }
    u32::try_from(hasher.finish() >> 32).unwrap_or(0)
}

fn call(scan: &Scan, i: usize) -> Call {
    let new = |values, end| Call {
        at: i,
        end,
        values,
        chain: Chain::default(),
    };
    if scan.tongue() == Tongue::Python && scan.code(i) == "assert" {
        let len = scan.tokens.len();
        let ends = |i: usize| i >= len || scan.is_first(i) || scan.code(i) == ";";
        let end = std::iter::successors(Some(i + 1), |&i| Some(scan.skip(i)))
            .take(MAX_ASSERTION)
            .find(|&i| ends(i))
            .unwrap_or(i + 1);
        let parts = scan.parts(i + 1, end.min(i + MAX_ASSERTION));
        return new(parts.into_iter().take(1).collect(), end);
    }
    let Some(open) = (i + 1..i + 6).find(|&i| matches!(scan.code(i), "(" | "[" | "{")) else {
        return new(Vec::new(), i + 1);
    };
    let (from, to) = scan.inside(open);
    let chain = Chain::behind(scan, i, to + 1);
    let end = chain.end;
    if to - from > MAX_ASSERTION {
        return Call {
            chain,
            ..new(Vec::new(), end)
        };
    }
    let mut values = scan.parts(from, to);
    if scan.tongue() == Tongue::Go && values.len() > 1 {
        // `assert.Equal(t, ...)`
        values.remove(0);
    }
    values.truncate(compared(scan, i).unwrap_or(values.len()));
    if let Some((from, to)) = chain.first_args().filter(|(a, b)| b - a <= MAX_ASSERTION) {
        values.extend(scan.parts(from, to));
    }
    Call {
        chain,
        ..new(values, end)
    }
}

/// `expect(a).rejects.toThrow()` without an `await`: nobody waits for it.
fn is_forgotten(scan: &Scan, call: &Call) -> bool {
    let mut links = call.chain.links.iter();
    let is_later = links.any(|(word, _)| matches!(scan.code(*word), "resolves" | "rejects"));
    is_later && !matches!(scan.before(call.at), "await" | "return" | ">")
}

/// `assert!(true)`, `assert_eq!(a, a)`, `assert a == a`, `assert (a, "text")`
fn is_trivial(scan: &Scan, values: &[Range]) -> bool {
    let text = |(from, to): Range| scan.plain(from, to);
    match values {
        [] => false,
        [a, b, ..] if text(*a) == text(*b) => true,
        [first, ..] => {
            values
                .iter()
                .all(|(from, to)| fixed(scan, *from, *to).is_some())
                || compares_itself(scan, *first, "=")
                || scan.tongue() == Tongue::Python && takes_anything(scan, values)
        }
    }
}

/// `(a == 1, "text")` is a filled tuple, and `mock.ANY` equals everything.
fn takes_anything(scan: &Scan, values: &[Range]) -> bool {
    let is_any = |(from, to): &Range| from < to && scan.code(to - 1) == "ANY";
    let (from, to) = values[0];
    let is_tuple = scan.partner(from) == Some(to - 1)
        && scan.code(from) == "("
        && scan.parts(from + 1, to - 1).len() > 1;
    is_tuple || values.iter().any(is_any) || operands(scan, values[0]).iter().any(is_any)
}

/// `a == a`, or `a != a` for the sign `!`.
fn compares_itself(scan: &Scan, (from, to): Range, sign: &str) -> bool {
    let on_level = std::iter::successors(Some(from), |&i| Some(scan.skip(i)));
    let Some(at) = on_level
        .take_while(|&i| i < to)
        .find(|&i| scan.code(i) == "is" || (scan.code(i), scan.code(i + 1)) == (sign, "="))
    else {
        return false;
    };
    let is_sign = |&i: &usize| scan.code(i) == "=";
    let right = (at..to).find(|i| !is_sign(i) && *i > at).unwrap_or(to);
    scan.plain(from, at) == scan.plain(right, to)
}
