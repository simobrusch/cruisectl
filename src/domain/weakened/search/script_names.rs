//! Which names of a file of JavaScript stand for something of its own.

use std::collections::HashSet;

use super::super::aliases::{Aliases, is_library};
use super::super::call::{Base, SKIPS};
use super::super::scan::Scan;

/// How many brackets around a name can belong to what a function is given.
const MAX_BRACKETS: usize = 4;

/// The names that are declared, given to a function, or get another value. What is
/// known as another name for a function of a library is none.
pub(super) fn redefined<'a>(scan: &Scan<'a>, aliases: &Aliases<'a>) -> HashSet<&'a str> {
    let names = (0..scan.tokens.len()).filter(|&i| scan.is_word(i) && scan.before(i) != ".");
    let names = names.filter(|&i| !aliases.is_defined_at(i) && is_redefined(scan, i));
    let names = names.map(|i| scan.code(i));
    names.chain(of_other_files(scan)).collect()
}

/// The names that the file imports from something else than a library for tests, and
/// those that stand for something else of such a library.
fn of_other_files<'a>(scan: &Scan<'a>) -> Vec<&'a str> {
    let mut names = Vec::new();
    let mut i = 0;
    while i < scan.tokens.len() {
        let start = i;
        i += 1;
        if scan.code(start) != "import" || matches!(scan.code(i), "(" | ".") {
            continue;
        }
        // `import it, { check as test } from './fake'`
        while scan.is_word(i) || matches!(scan.code(i), "{" | "}" | "," | "*") {
            i += 1;
        }
        if scan.before(i) == "from" {
            let is_library = is_library(scan.text(i));
            // `import { bench as it } from 'vitest'`
            let is_other = |i: usize| {
                let first = scan.code(i.saturating_sub(2));
                let is_test = Base::of(first).is_some() || SKIPS.contains(&first);
                scan.before(i) == "as" && !is_test && first != "default"
            };
            let is_new = |i: &usize| {
                matches!(scan.code(i + 1), "," | "}" | "from") && (!is_library || is_other(*i))
            };
            names.extend((start + 1..i - 1).filter(is_new).map(|i| scan.code(i)));
        }
    }
    names
}

fn is_redefined(scan: &Scan, i: usize) -> bool {
    let sign = scan.code(i + 1);
    let gets_value = sign == "=" && !matches!(scan.code(i + 2), "=" | ">");
    if matches!(scan.before(i), "function" | "class") {
        return true;
    }
    if gets_value {
        return !is_extended(scan, i + 2);
    }
    let is_given = sign == "=" && scan.code(i + 2) == ">";
    is_given || matches!(sign, "," | "}" | ")" | "]" | ":") && is_in_head(scan, i)
}

/// `base.extend({ ... })` is still a function that makes tests.
fn is_extended(scan: &Scan, from: usize) -> bool {
    scan.is_word(from) && scan.code(from + 1) == "." && scan.code(from + 2) == "extend"
}

/// Whether a name is in the brackets before the code of a function, or in
/// `const { it } = ...`.
fn is_in_head(scan: &Scan, i: usize) -> bool {
    let around = std::iter::successors(scan.outer(i), |&i| scan.outer(i));
    for open in around.take(MAX_BRACKETS) {
        let end = scan.skip(open);
        match scan.code(open) {
            "{" | "[" if matches!(scan.before(open), "const" | "let" | "var") => return true,
            "(" => {
                let is_arrow = (scan.code(end), scan.code(end + 1)) == ("=", ">");
                let is_named = scan.code(open.saturating_sub(2)) == "function";
                return is_arrow || is_named || scan.before(open) == "function";
            }
            "{" | "[" => {}
            _ => return false,
        }
    }
    false
}
