//! The plain forms of a check, a failure and a skip that surely belong to the test they
//! stand in. The lists are closed: whatever isn't in them is none.

use super::super::scan::{Scan, Tongue};
use super::early::Own;
use super::known::{Classes, Globals, Known, Macros, Modules, Packages};
use super::runs::{Range, on_level};

/// Macros of Rust that check something.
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
/// The checks of Jest, Vitest, Jasmine and `jest-dom` behind `expect` that are done at
/// once. Any other one that begins with `to` could need an `await`.
const OF_EXPECT: [&str; 65] = [
    "toBe",
    "toBeCalled",
    "toBeCalledTimes",
    "toBeCalledWith",
    "toBeChecked",
    "toBeCloseTo",
    "toBeDefined",
    "toBeDisabled",
    "toBeEmptyDOMElement",
    "toBeEnabled",
    "toBeFalse",
    "toBeFalsy",
    "toBeGreaterThan",
    "toBeGreaterThanOrEqual",
    "toBeInTheDocument",
    "toBeInstanceOf",
    "toBeInvalid",
    "toBeLessThan",
    "toBeLessThanOrEqual",
    "toBeNaN",
    "toBeNull",
    "toBeRequired",
    "toBeTrue",
    "toBeTruthy",
    "toBeTypeOf",
    "toBeUndefined",
    "toBeValid",
    "toBeVisible",
    "toContain",
    "toContainElement",
    "toContainEqual",
    "toContainHTML",
    "toEqual",
    "toHaveAccessibleDescription",
    "toHaveAccessibleName",
    "toHaveAttribute",
    "toHaveBeenCalled",
    "toHaveBeenCalledOnce",
    "toHaveBeenCalledTimes",
    "toHaveBeenCalledWith",
    "toHaveBeenLastCalledWith",
    "toHaveBeenNthCalledWith",
    "toHaveClass",
    "toHaveDisplayValue",
    "toHaveFocus",
    "toHaveFormValues",
    "toHaveLastReturnedWith",
    "toHaveLength",
    "toHaveNthReturnedWith",
    "toHaveProperty",
    "toHaveReturned",
    "toHaveReturnedTimes",
    "toHaveReturnedWith",
    "toHaveStyle",
    "toHaveTextContent",
    "toHaveValue",
    "toMatch",
    "toMatchInlineSnapshot",
    "toMatchObject",
    "toMatchSnapshot",
    "toStrictEqual",
    "toThrow",
    "toThrowError",
    "toThrowErrorMatchingInlineSnapshot",
    "toThrowErrorMatchingSnapshot",
];
/// The checks of Chai behind `expect`.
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
/// The checks of Testify that are given the test. Each can have an `f` at its end.
const OF_TESTIFY: [&str; 45] = [
    "Contains",
    "DirExists",
    "ElementsMatch",
    "Empty",
    "Equal",
    "EqualError",
    "EqualExportedValues",
    "EqualValues",
    "Error",
    "ErrorAs",
    "ErrorContains",
    "ErrorIs",
    "Exactly",
    "Fail",
    "FailNow",
    "False",
    "FileExists",
    "Greater",
    "GreaterOrEqual",
    "Implements",
    "InDelta",
    "InEpsilon",
    "IsType",
    "JSONEq",
    "Len",
    "Less",
    "LessOrEqual",
    "Negative",
    "Nil",
    "NoError",
    "NoFileExists",
    "NotContains",
    "NotEmpty",
    "NotEqual",
    "NotErrorIs",
    "NotNil",
    "NotPanics",
    "NotRegexp",
    "NotSame",
    "NotZero",
    "Panics",
    "Positive",
    "Regexp",
    "Same",
    "Subset",
];
/// Failures of a test of Go.
const FAILURES: [&str; 6] = ["Error", "Errorf", "Fail", "FailNow", "Fatal", "Fatalf"];

/// The checks of one file.
pub(super) struct Sure<'a> {
    scan: &'a Scan<'a>,
    known: Known<'a>,
}

impl<'a> Sure<'a> {
    pub(super) fn new(scan: &'a Scan<'a>) -> Self {
        let known = Known::of(scan);
        Self { scan, known }
    }

    /// Whether the file gives a name another meaning: `use cards::test`.
    pub(super) fn is_other(&self, name: &str) -> bool {
        match &self.known {
            Known::Rust(macros) => macros.is_other(name),
            Known::Java(classes) => classes.is_other(name),
            _ => false,
        }
    }

    /// Whether the only base of a class of Python is one of `unittest`.
    pub(super) fn is_case(&self, class: usize) -> bool {
        matches!(&self.known, Known::Python(modules) if modules.is_case(self.scan, class))
    }

    /// Whether this is the package `testing` of Go.
    pub(super) fn is_testing(&self, name: &str) -> bool {
        name == "testing" && matches!(&self.known, Known::Go(packages) if packages.has(name))
    }

    /// Whether this word calls a macro of Rust that could have a `return` in it.
    pub(super) fn is_leaving_macro(&self, i: usize) -> bool {
        matches!(&self.known, Known::Rust(macros) if macros.may_leave(self.scan, i))
    }

    /// Whether a whole statement is a check that fails the test around it.
    pub(super) fn is_check(&self, (from, to): Range, is_given_back: bool, own: Own) -> bool {
        let scan = self.scan;
        let to = to - usize::from(to > from && scan.code(to - 1) == ";");
        let code = (from, to);
        match &self.known {
            Known::Rust(macros) => rust(scan, macros, code),
            Known::Script(globals) => script(scan, globals, code, is_given_back),
            Known::Python(modules) => python(scan, modules, code, own),
            Known::Go(packages) => go(scan, packages, code, own) || self.is_failure(code, own),
            Known::Java(classes) => java(scan, classes, code),
        }
    }

    /// `t.Error(got)`
    pub(super) fn is_failure(&self, code: Range, own: Own) -> bool {
        self.is_own_call(code, &FAILURES, own)
    }

    /// Whether a run shows what this statement does to the test around it.
    pub(super) fn is_shown(&self, code: Range, own: Own) -> bool {
        self.is_failure(code, own) || self.is_own_call(code, &["Skip", "SkipNow", "Skipf"], own)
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
}

/// `assert_eq!(paid, 1)` or `insta::assert_snapshot!(page)`
fn rust<'a>(scan: &Scan<'a>, macros: &Macros<'a>, (from, to): Range) -> bool {
    let has_crate = [1, 2].map(|i| scan.code(from + i)) == [":", ":"];
    let at = from + if has_crate { 3 } else { 0 };
    let name = macros.name(scan, at);
    name.is_some_and(|name| MACROS.contains(&name))
        && scan.code(at + 1) == "!"
        && scan.skip(at + 2) == to
}

/// `assert.Equal(t, 1, paid)`
fn go(scan: &Scan, packages: &Packages, (from, to): Range, own: Own) -> bool {
    let word = scan.code(from + 2);
    let is_known = OF_TESTIFY.contains(&word)
        || word
            .strip_suffix('f')
            .is_some_and(|it| OF_TESTIFY.contains(&it));
    let is_whole = scan.code(from + 1) == "."
        && scan.code(from + 3) == "("
        && scan.skip(from + 3) == to
        && own(scan.code(from + 4))
        && scan.code(from + 5) == ",";
    is_known && is_whole && scan.code(from) != "testing" && packages.has(scan.code(from))
}

/// `expect(paid).toBe(1)`, `await expect(paid).resolves.toBe(1)`, `assert.equal(a, b)`
fn script(scan: &Scan, globals: &Globals, (from, to): Range, is_given_back: bool) -> bool {
    let is_awaited = scan.code(from) == "await";
    let from = from + usize::from(is_awaited);
    let is_awaited = is_awaited || is_given_back;
    let name = scan.code(from);
    if !globals.has(name) {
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
    let Some(last) = words.last() else {
        return false;
    };
    let is_plain = OF_EXPECT.contains(last) || OF_CHAI.contains(last);
    let is_known = if name == "assert" {
        words.len() == 1 && is_call && OF_ASSERT.contains(last)
    } else if is_call {
        // `toBe`, and not `then` or `withContext`.
        let is_matcher = |it: &str| it.starts_with(|c: char| c.is_ascii_uppercase());
        is_plain || last.strip_prefix("to").is_some_and(is_matcher)
    } else {
        WITHOUT_CALL.contains(last)
    };
    let is_later = |word: &&str| matches!(*word, "resolves" | "rejects" | "eventually");
    let is_caught = words.iter().any(|it| matches!(*it, "then" | "catch"));
    let has_to_wait = globals.has_to_wait
        || words.iter().any(is_later)
        || name == "expect" && is_call && !is_plain;
    is_known && !is_caught && (is_awaited || !has_to_wait)
}

/// `assert paid`, `self.assertEqual(paid, 1)`, `with pytest.raises(NoMoney):`
fn python(scan: &Scan, modules: &Modules, (from, to): Range, own: Own) -> bool {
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
            "self" => own("self") && modules.has_check(word),
            owner => matches!(word, "raises" | "fail") && modules.is_pytest(owner),
        };
    if !is_known || scan.code(from + 3) != "(" {
        return false;
    }
    let end = scan.skip(from + 3);
    // What such a check is given as a call can be `None`, and then nothing is called.
    let is_raise = word == "raises" || word.starts_with("assertRaises") || word == "assertWarns";
    if has_block {
        // `with pytest.raises(NoMoney) as why:`
        let end = end + if scan.code(end) == "as" { 2 } else { 0 };
        return is_raise && scan.code(end) == ":";
    }
    end == to && !is_raise
}

/// `assertEquals(1, paid)`, `Assertions.assertEquals(1, paid)`, `assertThat(paid).isTrue()`
fn java(scan: &Scan, classes: &Classes, (from, to): Range) -> bool {
    let has_owner = scan.code(from + 1) == ".";
    let at = from + if has_owner { 2 } else { 0 };
    let word = scan.code(at);
    let owner = has_owner.then(|| scan.code(from));
    if !classes.has_check(owner, word) || scan.code(at + 1) != "(" {
        return false;
    }
    let end = scan.skip(at + 1);
    if word != "assertThat" {
        return end == to;
    }
    // `assertThat(paid)` alone checks nothing.
    let mut chain = on_level(scan, (end, to));
    let is_chain = |i: usize| scan.is_word(i) || matches!(scan.code(i), "." | "(");
    let open = scan.partner(to - 1).filter(|open| *open > end + 1);
    let last = open.map_or("", |open| scan.code(open - 1));
    scan.code(end) == "." && chain.all(is_chain) && OF_CHAIN.iter().any(|it| last.starts_with(it))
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
