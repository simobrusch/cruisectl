//! `expect` and `assert` of JavaScript.

use super::super::super::scan::{Scan, without_quotes};
use super::is_set;

/// Where they come from.
const LIBRARIES: [&str; 11] = [
    "@jest/globals",
    "@playwright/test",
    "assert",
    "assert/strict",
    "bun:test",
    "chai",
    "expect",
    "node:assert",
    "node:assert/strict",
    "playwright/test",
    "vitest",
];

/// What a place says about a name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// It comes from the library with the name in this text.
    From(usize),
    /// It keeps its meaning.
    Used,
    Other,
}

pub(in super::super) struct Globals {
    names: Vec<&'static str>,
    /// Checks of `expect` only count once somebody waits for them.
    pub(in super::super) has_to_wait: bool,
}

impl Globals {
    pub(super) fn of(scan: &Scan) -> Self {
        let mut globals = Self {
            names: Vec::new(),
            has_to_wait: false,
        };
        let all = 0..scan.tokens.len();
        // `jest.mock('expect')`
        let is_mocked = |i: usize| {
            library(scan, i).is_some()
                && scan.before(i) == "("
                && scan.before(i - 1).to_lowercase().contains("mock")
        };
        if all.clone().any(is_mocked) {
            return globals;
        }
        for name in ["expect", "assert"] {
            let mut is_kept = true;
            let mut is_given = false;
            for i in all.clone().filter(|&i| scan.code(i) == name) {
                match place(scan, i) {
                    Place::From(text) => {
                        let library = library(scan, text);
                        is_kept &= library.is_some();
                        is_given = true;
                        globals.has_to_wait |= library.is_some_and(|it| it.contains("playwright"));
                    }
                    Place::Used => {}
                    Place::Other => is_kept = false,
                }
            }
            // Most runners have an `expect` that nobody has to import.
            if is_kept && (is_given || name == "expect") {
                globals.names.push(name);
            }
        }
        globals
    }

    pub(in super::super) fn has(&self, name: &str) -> bool {
        self.names.contains(&name)
    }
}

fn library<'a>(scan: &Scan<'a>, i: usize) -> Option<&'a str> {
    let text = without_quotes(scan.text(i));
    (scan.is_text(i) && LIBRARIES.contains(&text)).then_some(text)
}

fn place(scan: &Scan, i: usize) -> Place {
    let (before, next) = (scan.before(i), scan.code(i + 1));
    if before == "." {
        // `globalThis.expect = fake`
        return if is_set(scan, i) {
            Place::Other
        } else {
            Place::Used
        };
    }
    let around = scan.outer(i).filter(|&open| scan.code(open) == "{");
    // `{ expect: check }` and `import { expect as check }` name something else.
    let is_key = matches!(before, "{" | ",") && around.is_some();
    if is_key && matches!(next, ":" | "as") {
        return Place::Used;
    }
    if let Some(text) = imported(scan, i, around).or_else(|| required(scan, i, around)) {
        return Place::From(text);
    }
    let is_new = matches!(
        before,
        "function" | "class" | "*" | "const" | "let" | "var" | "as"
    );
    // `expect.extend({ ... })` can replace any of its checks.
    let is_changed = next == "." && (scan.code(i + 2) == "extend" || is_set(scan, i + 2));
    let is_use = matches!(next, "." | "(") || before == "typeof";
    if is_use && !is_new && !is_changed {
        Place::Used
    } else {
        Place::Other
    }
}

/// `import expect from 'expect'`, `import { a, expect } from 'vitest'`,
/// `import * as assert from 'assert'`
fn imported(scan: &Scan, i: usize, around: Option<usize>) -> Option<usize> {
    let is_all = scan.before(i) == "as" && i > 1 && scan.code(i - 2) == "*";
    let is_name = match around {
        Some(_) => matches!(scan.before(i), "{" | ",") && matches!(scan.code(i + 1), "," | "}"),
        None => is_all || scan.before(i) == "import",
    };
    let start = match around {
        Some(open) => open,
        None => i - if is_all { 2 } else { 0 },
    };
    // `import vi, { expect } from 'vitest'`
    let has_other = around.is_some() && scan.before(start) == ",";
    let start = if has_other {
        start.checked_sub(2)?
    } else {
        start
    };
    let mut end = around.map_or(i + 1, |open| scan.skip(open));
    if around.is_none() && scan.code(end) == "," && scan.code(end + 1) == "{" {
        end = scan.skip(end + 1);
    }
    let is_import = is_name && scan.before(start) == "import";
    (is_import && scan.code(end) == "from" && scan.is_text(end + 1)).then_some(end + 1)
}

/// `const { expect } = require('chai')`, `const assert = require('chai').assert`
fn required(scan: &Scan, i: usize, around: Option<usize>) -> Option<usize> {
    let is_name = around.is_none()
        || matches!(scan.before(i), "{" | ",") && matches!(scan.code(i + 1), "," | "}");
    let start = around.unwrap_or(i);
    let end = around.map_or(i + 1, |open| scan.skip(open));
    // `import assert = require('assert')`
    let is_value = matches!(scan.before(start), "const" | "let" | "var" | "import");
    let call = [0, 1, 2].map(|next| scan.code(end + next));
    if !is_name || !is_value || call != ["=", "require", "("] || !scan.is_text(end + 3) {
        return None;
    }
    let mut last = scan.skip(end + 2);
    if around.is_none()
        && scan.code(last) == "."
        && (scan.code(last + 1) == scan.code(i) || scan.code(last + 1) == "strict")
    {
        last += 2;
    }
    let is_whole = scan.is_first(last) || matches!(scan.code(last), ";" | "");
    is_whole.then_some(end + 3)
}
