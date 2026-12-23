//! How much an assertion asks: a certain value, or only that there is one.

use super::chain::Chain;
use super::checks::{Call, owner};
use super::scan::{Scan, Tongue};
use super::truth::{is_failure, is_length, is_nothing, is_path, of_truth};

/// How many words of a matcher are looked at.
const MAX_WORDS: usize = 64;

type Range = (usize, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Asks {
    /// That something exists, is no null, is true in some way, or doesn't fail.
    Little,
    /// That something is true, whatever that says.
    Truth,
    More,
}

/// Assertions that ask for little, in lower case and without a sign.
const LITTLE: &str = "\
    assertisnotnone assertnotnull assertdoesnotthrow assertthatnoexception doesnotthrow \
    doesnotreject notnull isnotnull isnotundefined exists isdefined iferror notnil noerror \
    noerr notempty isnotempty notpanics";
const TRUE: &str = "assert debugassert asserttrue ok isok istrue true";
const EQUAL: &str = "\
    asserteq debugasserteq assertequal assertequals equal strictequal deepequal \
    deepstrictequal";
const NOT_EQUAL: &str = "\
    assertne debugassertne assertnotequal assertnotequals assertisnot assertnotsame notequal \
    notstrictequal notdeepequal";

/// Words of a chain that ask for little by themselves, and those that do so
/// behind a `not`.
const LITTLE_LINKS: &str = "\
    toBeDefined toBeTruthy toExist exist ok toBeInTheDocument toBePresent isNotNull \
    isPresent isNotEmpty isNotBlank exists doesNotThrow doesNotThrowAnyException anything";
const LITTLE_WITH_NOT: &str = "\
    toBeNull toBeUndefined toBeFalsy toBeNil toBeEmpty toThrow toThrowError throw null \
    undefined empty";
const EQUAL_LINKS: &str = "toBe toEqual toStrictEqual equal equals eq eql isEqualTo isSameAs";
/// Words that only join the others, or say something about them.
const NEUTRAL: &str = "\
    not to be been is that which and has have with of same but does still also resolves deep \
    eventually as describedAs withFailMessage overridingErrorMessage extracting \
    usingRecursiveComparison";

fn has(names: &str, name: &str) -> bool {
    names.split(' ').any(|it| it == name)
}

/// `None` if it asks for nothing at all, such as `expect(a)`.
pub(super) fn asks(scan: &Scan, call: &Call) -> Option<Asks> {
    let first = call.values.first().copied();
    let is_whole = scan.code(call.at + 1) == "(";
    if Chain::needs_more(scan, call.at) && (is_whole || !call.chain.links.is_empty()) {
        // `assertThat(a, is(b))`
        let has_matcher = call.chain.links.is_empty() && call.values.len() > 1;
        return if has_matcher {
            Some(of_matcher(scan, call.values[1]))
        } else {
            of_chain(scan, first, &call.chain)
        };
    }
    let word = match scan.code(call.at) {
        "assert" if scan.code(call.at + 1) == "." => scan.code(call.at + 2),
        word => word,
    };
    let name = word.replace('_', "").to_ascii_lowercase();
    let is_of_go = matches!(owner(scan, call.at), "assert" | "require" | "is");
    let name = name.strip_suffix('f').filter(|_| is_of_go).unwrap_or(&name);
    let is_in = |names| has(names, name);
    let is_error = |value: &Range| is_failure(scan, *value);
    Some(
        if is_in(LITTLE) || name == "nil" && call.values.iter().any(is_error) {
            Asks::Little
        } else if is_in(TRUE) {
            let is_path = first.is_some_and(|value| is_path(scan, value));
            // `assert.ok(a)` takes whatever is no `false`.
            let is_loose = matches!(scan.tongue(), Tongue::Script | Tongue::Python);
            match first {
                Some(_) if is_path && is_loose => Asks::Little,
                Some(value) => of_truth(scan, value, true),
                None => Asks::More,
            }
        } else if is_in(NOT_EQUAL) && call.values.iter().any(|value| is_nothing(scan, *value)) {
            Asks::Little
        } else if is_in(EQUAL) {
            of_equal(scan, &call.values)
        } else {
            Asks::More
        },
    )
}

/// `assert_eq!(a.is_some(), true)`
fn of_equal(scan: &Scan, values: &[Range]) -> Asks {
    let flag = |value: Range| flag(scan, value);
    let (value, is_true) = match *values {
        [a, b, ..] if flag(b).is_some() => (a, flag(b)),
        [a, b, ..] => (b, flag(a)),
        _ => return Asks::More,
    };
    is_true.map_or(Asks::More, |is_true| of_flag(scan, value, is_true))
}

/// A value that has to be exactly `true`, or exactly `false`.
fn of_flag(scan: &Scan, value: Range, is_true: bool) -> Asks {
    if is_path(scan, value) {
        Asks::More
    } else {
        of_truth(scan, value, is_true)
    }
}

fn flag(scan: &Scan, (from, to): Range) -> Option<bool> {
    match scan.code(from) {
        "true" | "True" if from + 1 == to => Some(true),
        "false" | "False" if from + 1 == to => Some(false),
        _ => None,
    }
}

fn of_chain(scan: &Scan, subject: Option<Range>, chain: &Chain) -> Option<Asks> {
    // `expect(a).toBe;` calls nothing.
    let last = chain.links.last().filter(|(word, args)| {
        let is_call = !matches!(scan.code(word + 1), "<") && !scan.is_text(word + 1);
        args.is_none() && is_call && has(EQUAL_LINKS, scan.code(*word))
    });
    if last.is_some() {
        return None;
    }
    let words = || chain.links.iter().map(|(word, _)| scan.code(*word));
    let is_negated = words().any(|word| word == "not");
    let links = chain.links.iter();
    let links = links.filter(|(word, _)| !has(NEUTRAL, scan.code(*word)));
    links
        .map(|(word, args)| of_link(scan, subject, scan.code(*word), *args, is_negated))
        .max()
}

fn of_link(
    scan: &Scan,
    subject: Option<Range>,
    word: &str,
    args: Option<Range>,
    is_negated: bool,
) -> Asks {
    let about = |is_true: bool| {
        subject.map_or(Asks::More, |value| {
            of_flag(scan, value, is_true != is_negated)
        })
    };
    let is_little = if is_negated {
        has(LITTLE_WITH_NOT, word)
    } else {
        has(LITTLE_LINKS, word)
    };
    let asks_nothing = args.is_some_and(|value| is_nothing(scan, value));
    if is_little || word == "isNotEqualTo" && asks_nothing {
        return Asks::Little;
    }
    if matches!(word, "true" | "isTrue") {
        return about(true);
    }
    if matches!(word, "false" | "isFalse") {
        return about(false);
    }
    if matches!(word, "toBeGreaterThan" | "above" | "isGreaterThan") {
        let is_of_length = subject.is_some_and(|value| is_length(scan, value));
        let is_zero = args.is_some_and(|(from, to)| from + 1 == to && scan.code(from) == "0");
        return if is_of_length && is_zero {
            Asks::Little
        } else {
            Asks::More
        };
    }
    let Some(value) = args.filter(|_| has(EQUAL_LINKS, word)) else {
        return Asks::More;
    };
    let is_anything = [0, 1, 2].map(|i| scan.code(value.0 + i)) == ["expect", ".", "anything"];
    match flag(scan, value) {
        _ if is_negated && asks_nothing || is_anything => Asks::Little,
        Some(is_true) => about(is_true),
        None => Asks::More,
    }
}

/// `is(notNullValue())` and `not(nullValue())`
fn of_matcher(scan: &Scan, (from, to): Range) -> Asks {
    let words = (from..to.min(from + MAX_WORDS)).filter(|&i| scan.is_word(i));
    let words: Vec<_> = words
        .map(|i| scan.code(i))
        .filter(|word| *word != "is")
        .collect();
    if matches!(words[..], ["notNullValue"] | ["not", "nullValue"]) {
        Asks::Little
    } else {
        Asks::More
    }
}
