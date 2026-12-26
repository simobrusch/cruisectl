//! The plain forms of a check, a failure and a skip that surely belong to the test they
//! stand in. The lists are closed: whatever isn't in them is none.

use super::super::scan::{Scan, Tongue, without_quotes};
use super::early::Own;
use super::inner::end_of_function;
use super::runs::{Range, on_level};

/// Macros of Rust that check something, and the crates they may come from.
const MACROS: [&str; 14] = [
    "assert",
    "assert_debug_snapshot",
    "assert_eq",
    "assert_json_snapshot",
    "assert_matches",
    "assert_ne",
    "assert_snapshot",
    "assert_yaml_snapshot",
    "panic",
    "prop_assert",
    "prop_assert_eq",
    "prop_assert_ne",
    "unimplemented",
    "unreachable",
];
const CRATES: [&str; 8] = [
    "assert_matches",
    "core",
    "insta",
    "pretty_assertions",
    "proptest",
    "similar_asserts",
    "std",
    "test_log",
];
/// The checks of `unittest`, behind `self.`.
const OF_UNITTEST: [&str; 31] = [
    "assertAlmostEqual",
    "assertCountEqual",
    "assertDictEqual",
    "assertEqual",
    "assertFalse",
    "assertGreater",
    "assertGreaterEqual",
    "assertIn",
    "assertIs",
    "assertIsInstance",
    "assertIsNone",
    "assertIsNot",
    "assertIsNotNone",
    "assertLess",
    "assertLessEqual",
    "assertListEqual",
    "assertMultiLineEqual",
    "assertNotAlmostEqual",
    "assertNotEqual",
    "assertNotIn",
    "assertNotIsInstance",
    "assertNotRegex",
    "assertRaises",
    "assertRaisesRegex",
    "assertRegex",
    "assertSequenceEqual",
    "assertSetEqual",
    "assertTrue",
    "assertTupleEqual",
    "assertWarns",
    "fail",
];
/// The checks of `JUnit` and `TestNG`.
const OF_JUNIT: [&str; 17] = [
    "assertArrayEquals",
    "assertEquals",
    "assertFalse",
    "assertInstanceOf",
    "assertIterableEquals",
    "assertLinesMatch",
    "assertNotEquals",
    "assertNotNull",
    "assertNotSame",
    "assertNull",
    "assertSame",
    "assertThat",
    "assertThrows",
    "assertThrowsExactly",
    "assertTrue",
    "expectThrows",
    "fail",
];
/// Packages of Java whose checks these are.
const PACKAGES: [&str; 6] = [
    "org.junit",
    "org.testng",
    "org.assertj",
    "org.hamcrest",
    "junit.framework",
    "com.google.common.truth",
];
/// Where `expect` and `assert` of JavaScript come from.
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
/// The checks of `assert` in Node and Chai.
const OF_ASSERT: [&str; 34] = [
    "deepEqual",
    "deepStrictEqual",
    "doesNotMatch",
    "equal",
    "exists",
    "fail",
    "ifError",
    "include",
    "instanceOf",
    "isAbove",
    "isAtLeast",
    "isAtMost",
    "isBelow",
    "isDefined",
    "isFalse",
    "isNotNull",
    "isNotOk",
    "isNull",
    "isOk",
    "isTrue",
    "isUndefined",
    "lengthOf",
    "match",
    "notDeepEqual",
    "notDeepStrictEqual",
    "notEqual",
    "notInclude",
    "notStrictEqual",
    "ok",
    "property",
    "rejects",
    "sameMembers",
    "strictEqual",
    "throws",
];
/// The checks of Chai behind `expect`. Those of the others begin with `to`.
const OF_CHAI: [&str; 24] = [
    "a",
    "above",
    "an",
    "below",
    "closeTo",
    "contain",
    "contains",
    "eq",
    "eql",
    "equal",
    "equals",
    "include",
    "includes",
    "instanceof",
    "keys",
    "least",
    "lengthOf",
    "match",
    "members",
    "most",
    "property",
    "string",
    "throw",
    "within",
];
/// How the checks behind `assertThat(paid)` begin. `as` and `usingComparator` are none.
const OF_CHAIN: [&str; 7] = [
    "contains",
    "doesNot",
    "endsWith",
    "has",
    "is",
    "matches",
    "startsWith",
];
/// What Chai checks without a call: `expect(paid).to.be.true`.
const WITHOUT_CALL: [&str; 8] = [
    "NaN",
    "empty",
    "exist",
    "false",
    "null",
    "ok",
    "true",
    "undefined",
];
/// Failures of a test of Go.
const FAILURES: [&str; 6] = ["Error", "Errorf", "Fail", "FailNow", "Fatal", "Fatalf"];

/// What the file says about the names of its checks.
pub(super) struct Sure<'a> {
    scan: &'a Scan<'a>,
    /// The checks that surely are what they are called.
    names: Vec<&'a str>,
    /// Checks of `expect` only count once somebody waits for them.
    has_to_wait: bool,
}

impl<'a> Sure<'a> {
    pub(super) fn new(scan: &'a Scan<'a>) -> Self {
        let mut sure = Self {
            scan,
            names: Vec::new(),
            has_to_wait: false,
        };
        match scan.tongue() {
            Tongue::Rust => sure.names = of_rust(scan),
            Tongue::Script => {
                for name in ["expect", "assert"] {
                    let from = origins(scan, name);
                    let is_known = |it: Option<&str>| it.is_some_and(|it| LIBRARIES.contains(&it));
                    // Most runners have an `expect` that nobody has to import.
                    if from.iter().copied().all(is_known) && (name == "expect" || !from.is_empty())
                    {
                        sure.names.push(name);
                    }
                    sure.has_to_wait |= from.iter().flatten().any(|it| it.contains("playwright"));
                }
            }
            Tongue::Python => sure.names = of_python(scan),
            Tongue::Go => sure.names = of_go(scan),
            Tongue::Java => sure.names = of_java(scan),
        }
        if matches!(scan.tongue(), Tongue::Go | Tongue::Python) {
            sure.names.retain(|name| !is_given_away(scan, name));
        }
        sure
    }

    /// Whether a whole statement is a check that fails the test around it.
    pub(super) fn is_check(&self, (from, to): Range, is_given_back: bool, own: Own) -> bool {
        let scan = self.scan;
        let to = to - usize::from(to > from && scan.code(to - 1) == ";");
        match scan.tongue() {
            Tongue::Rust => self.rust((from, to)),
            Tongue::Script => self.script((from, to), is_given_back),
            Tongue::Python => self.python((from, to)),
            Tongue::Go => {
                let is_known = scan.code(from + 1) == "."
                    && self.names.contains(&scan.code(from))
                    && scan.code(from + 3) == "("
                    && scan.skip(from + 3) == to;
                let of_test = || own(scan.code(from + 4)) && scan.code(from + 5) == ",";
                is_known && of_test() || self.is_failure((from, to), own)
            }
            Tongue::Java => self.java((from, to)),
        }
    }

    /// `t.Error(got)`
    pub(super) fn is_failure(&self, code: Range, own: Own) -> bool {
        self.is_own_call(code, &FAILURES, own)
    }

    /// Whether a run shows what this statement does to the test around it.
    pub(super) fn is_shown(&self, code: Range, own: Own) -> bool {
        match self.scan.tongue() {
            Tongue::Go => {
                let skips = ["Skip", "SkipNow", "Skipf"];
                self.is_failure(code, own) || self.is_own_call(code, &skips, own)
            }
            Tongue::Script => self.is_own_call(code, &["skip"], own),
            _ => false,
        }
    }

    fn is_own_call(&self, (from, to): Range, words: &[&str], own: Own) -> bool {
        let scan = self.scan;
        let to = to - usize::from(to > from && scan.code(to - 1) == ";");
        own(scan.code(from))
            && scan.code(from + 1) == "."
            && words.contains(&scan.code(from + 2))
            && scan.code(from + 3) == "("
            && scan.skip(from + 3) == to
    }

    /// `assert_eq!(paid, 1)` or `insta::assert_snapshot!(page)`
    fn rust(&self, (from, to): Range) -> bool {
        let scan = self.scan;
        let has_crate = [1, 2].map(|i| scan.code(from + i)) == [":", ":"];
        let at = from + if has_crate { 3 } else { 0 };
        let is_known = if has_crate {
            CRATES.contains(&scan.code(from)) && MACROS.contains(&scan.code(at))
        } else {
            self.names.contains(&scan.code(at))
        };
        is_known && scan.code(at + 1) == "!" && scan.skip(at + 2) == to
    }

    /// `expect(paid).toBe(1)`, `await expect(paid).resolves.toBe(1)`, `assert.equal(a, b)`
    fn script(&self, (from, to): Range, is_given_back: bool) -> bool {
        let scan = self.scan;
        let is_awaited = scan.code(from) == "await";
        let from = from + usize::from(is_awaited);
        let is_awaited = is_awaited || is_given_back;
        let name = scan.code(from);
        if !self.names.contains(&name) {
            return false;
        }
        let mut words = Vec::new();
        let mut i = from + 1;
        if scan.code(i) == "(" {
            i = scan.skip(i);
            if name == "assert" {
                return i == to;
            }
        } else if name == "expect" {
            return false;
        }
        let mut is_call = false;
        while i < to {
            is_call = false;
            if scan.code(i) != "." || !scan.is_word(i + 1) {
                return false;
            }
            words.push(scan.code(i + 1));
            i += 2;
            if scan.code(i) == "(" {
                is_call = true;
                i = scan.skip(i);
            }
        }
        let is_later = |word: &&str| {
            matches!(
                *word,
                "resolves" | "rejects" | "eventually" | "toMatchFileSnapshot"
            )
        };
        let Some(last) = words.last() else {
            return false;
        };
        let is_known = if name == "assert" {
            words.len() == 1 && is_call && OF_ASSERT.contains(last)
        } else if is_call {
            // `toBe`, and not `then` or `withContext`.
            let is_matcher = |it: &str| it.starts_with(|c: char| c.is_ascii_uppercase());
            last.strip_prefix("to").is_some_and(is_matcher) || OF_CHAI.contains(last)
        } else {
            WITHOUT_CALL.contains(last)
        };
        let is_caught = words.iter().any(|it| matches!(*it, "then" | "catch"));
        let has_to_wait = self.has_to_wait || words.iter().any(is_later);
        is_known && !is_caught && (is_awaited || !has_to_wait)
    }

    fn python(&self, (from, to): Range) -> bool {
        let scan = self.scan;
        if scan.code(from) == "assert" {
            // `assert (paid, "why")` is always true.
            let is_pair = scan.code(from + 1) == "("
                && scan.skip(from + 1) == to
                && on_level(scan, scan.inside(from + 1)).any(|i| scan.code(i) == ",");
            return !is_pair;
        }
        let has_block = scan.code(from) == "with";
        let from = from + usize::from(has_block);
        let word = scan.code(from + 2);
        let is_known = scan.code(from + 1) == "."
            && match scan.code(from) {
                "self" => OF_UNITTEST.contains(&word) && self.names.contains(&"self"),
                owner => self.names.contains(&owner) && matches!(word, "raises" | "fail"),
            };
        if !is_known || scan.code(from + 3) != "(" {
            return false;
        }
        let end = scan.skip(from + 3);
        let is_raise =
            word == "raises" || word.starts_with("assertRaises") || word == "assertWarns";
        if has_block {
            // `with pytest.raises(NoMoney) as why:`
            let end = end + if scan.code(end) == "as" { 2 } else { 0 };
            return is_raise && scan.code(end) == ":";
        }
        let (first, last) = scan.inside(from + 3);
        // `pytest.raises(NoMoney, match="card")` alone does nothing.
        let given = scan.parts(first, last);
        let is_called = given
            .get(1)
            .is_some_and(|part| scan.code(part.0 + 1) != "=");
        end == to && (!is_raise || is_called)
    }

    /// `assertEquals(1, paid)` or `Assertions.assertEquals(1, paid)`
    fn java(&self, (from, to): Range) -> bool {
        let scan = self.scan;
        let has_owner = scan.code(from + 1) == ".";
        let at = from + if has_owner { 2 } else { 0 };
        let word = scan.code(at);
        let is_known = OF_JUNIT.contains(&word) && self.names.contains(&scan.code(from));
        if !is_known || scan.code(at + 1) != "(" {
            return false;
        }
        let end = scan.skip(at + 1);
        if word != "assertThat" {
            return end == to;
        }
        // `assertThat(paid)` alone checks nothing.
        let (first, last) = scan.inside(at + 1);
        if end == to {
            return scan.parts(first, last).len() > 1;
        }
        let mut chain = on_level(scan, (end, to));
        let is_chain = |i: usize| scan.is_word(i) || matches!(scan.code(i), "." | "(");
        let open = scan.partner(to - 1).filter(|open| *open > end + 1);
        let last = open.map_or("", |open| scan.code(open - 1));
        scan.code(end) == "."
            && chain.all(is_chain)
            && OF_CHAIN.iter().any(|it| last.starts_with(it))
    }
}

/// The macros that no other one of the same name hides.
fn of_rust<'a>(scan: &Scan<'a>) -> Vec<&'a str> {
    let mut names = MACROS.to_vec();
    for i in 0..scan.tokens.len() {
        let name = scan.code(i);
        if !names.contains(&name) || scan.code(i + 1) == "!" {
            continue;
        }
        // `use pretty_assertions::{assert_eq, assert_ne};`
        let is_list = |open: &usize| scan.code(*open) == "{" && scan.before(*open) == ":";
        let list = scan.outer(i).filter(is_list);
        let start = scan.start_of_statement(list.unwrap_or(i));
        let is_use = scan.code(start) == "use";
        let is_known = is_use && CRATES.contains(&scan.code(start + 1));
        if (is_use || scan.before(i) == "!") && !is_known {
            names.retain(|it| *it != name);
        }
    }
    names
}

fn of_python<'a>(scan: &Scan<'a>) -> Vec<&'a str> {
    let all = 0..scan.tokens.len();
    let imports = all
        .clone()
        .filter(|&i| scan.code(i) == "import" && scan.code(i + 1) == "pytest" && scan.is_first(i));
    let mut names: Vec<&str> = imports
        .map(|i| {
            if scan.code(i + 2) == "as" {
                scan.code(i + 3)
            } else {
                "pytest"
            }
        })
        .collect();
    let is_own = |i: usize| scan.before(i) == "def" && OF_UNITTEST.contains(&scan.code(i));
    if !all.clone().any(is_own) {
        names.push("self");
    }
    names
}

/// `assert` and `require` of Testify.
fn of_go<'a>(scan: &Scan<'a>) -> Vec<&'a str> {
    let texts = (0..scan.tokens.len()).filter(|&i| scan.is_text(i));
    let mut names = Vec::new();
    for i in texts {
        let name = match without_quotes(scan.text(i)) {
            "github.com/stretchr/testify/assert" => "assert",
            "github.com/stretchr/testify/require" => "require",
            _ => continue,
        };
        if scan.is_first(i) || scan.before(i) == "import" {
            names.push(name);
        }
    }
    names
}

/// The names of checks, and of classes with checks, that come from a known package.
fn of_java<'a>(scan: &Scan<'a>) -> Vec<&'a str> {
    let mut names: Vec<&str> = Vec::new();
    let mut others: Vec<&str> = Vec::new();
    let all = 0..scan.tokens.len();
    for i in all
        .clone()
        .filter(|&i| scan.code(i) == "import" && scan.is_first(i))
    {
        let is_static = scan.code(i + 1) == "static";
        let from = i + 1 + usize::from(is_static);
        let Some(end) = (from..scan.tokens.len()).find(|&i| scan.code(i) == ";") else {
            break;
        };
        let path = scan.slice(from, end);
        let last = scan.code(end.saturating_sub(1));
        let is_known = PACKAGES.iter().any(|it| path.starts_with(it));
        let gives: &[&str] = match last {
            "*" if is_static => &OF_JUNIT,
            "*" => &["Assert", "Assertions"],
            _ => &[last],
        };
        let list = if is_known { &mut names } else { &mut others };
        // What `import cards.*;` gives hides no name that is imported by itself.
        if is_known || is_static || last != "*" {
            list.extend(gives.iter().copied());
        }
    }
    let is_old = all
        .clone()
        .any(|i| scan.before(i) == "extends" && scan.code(i) == "TestCase");
    if is_old {
        names.extend(OF_JUNIT);
    }
    let is_own = |i: &usize| {
        scan.code(i + 1) == "("
            && scan.is_word(i.saturating_sub(1))
            && !matches!(scan.before(*i), "return" | "else")
    };
    others.extend(all.filter(is_own).map(|i| scan.code(i)));
    names.retain(|it| !others.contains(it));
    names
}

/// Whether the file gives a name of a package another meaning: `assert := fake()`.
fn is_given_away(scan: &Scan, name: &str) -> bool {
    (0..scan.tokens.len()).any(|i| {
        let behind = [1, 2].map(|at| scan.code(i + at));
        let is_new = matches!(behind, ["=", next] if next != "=") || behind == [":", "="];
        scan.code(i) == name && scan.before(i) != "." && is_new
    })
}

/// Where a name of JavaScript comes from. Nothing stands for the file itself.
fn origins<'a>(scan: &Scan<'a>, name: &str) -> Vec<Option<&'a str>> {
    let mut all = Vec::new();
    for i in (0..scan.tokens.len()).filter(|&i| scan.code(i) == name && scan.before(i) != ".") {
        let around = scan.outer(i).filter(|&open| scan.code(open) == "{");
        let first = around.unwrap_or(i);
        let end = around.map_or(i + 1, |open| scan.skip(open));
        let from = |at: usize| scan.is_text(at).then(|| without_quotes(scan.text(at)));
        let is_import = around.is_some() && matches!(scan.before(first), "import" | "," | "type")
            || matches!(scan.before(i), "import" | "as" | ",");
        let mut behind = (end..end + 8).filter(|&i| scan.code(i) == "from");
        let is_value = matches!(scan.before(first), "const" | "let" | "var");
        if is_import
            && let Some(at) = behind
                .next()
                .filter(|_| around.is_some() || scan.before(i) != ",")
        {
            // `{ check as expect }`
            let is_other = around.is_some() && scan.before(i) == "as";
            all.push(from(at + 1).filter(|_| !is_other));
        } else if is_value && scan.code(end) == "=" {
            let is_required = scan.code(end + 1) == "require";
            all.push(from(end + 3).filter(|_| is_required));
        } else if matches!(scan.before(i), "function" | "class")
            || scan.code(i + 1) == "=" && scan.code(i + 2) != "="
            || is_value
            || is_given(scan, i)
        {
            all.push(None);
        }
    }
    all
}

/// Whether a function is given this name: `({ expect }) => ...`, `expect => ...`.
fn is_given(scan: &Scan, i: usize) -> bool {
    if scan.code(i + 1) == "=" && scan.code(i + 2) == ">" {
        return true;
    }
    let mut open = scan.outer(i);
    for _ in 0..3 {
        let Some(at) = open else {
            return false;
        };
        if scan.code(at) == "(" {
            let is_function = end_of_function(scan, at, (0, scan.tokens.len())).is_some();
            return is_function
                || scan.before(at) == "function"
                || at > 1 && scan.code(at - 2) == "function";
        }
        open = scan.outer(at);
    }
    false
}

/// Calls that end the whole program, or all of a test.
pub(super) fn is_plain_end(scan: &Scan, i: usize) -> bool {
    let word = scan.code(i);
    let owner = if scan.before(i) == "." {
        i.checked_sub(2).map_or("", |i| scan.code(i))
    } else {
        ""
    };
    if scan.code(i + 1) != "(" {
        return false;
    }
    match scan.tongue() {
        Tongue::Rust => word == "exit" && scan.before(i) != ".",
        Tongue::Go => matches!((owner, word), ("os", "Exit") | (_, "Goexit")),
        Tongue::Script => word == "exit" && owner == "process",
        Tongue::Python => match word {
            "exit" => matches!(owner, "" | "sys" | "pytest"),
            "_exit" | "quit" => true,
            _ => false,
        },
        Tongue::Java => matches!((owner, word), ("System", "exit") | (_, "halt")),
    }
}
