//! Names that aren't what they seem, and forms that look like a check and are none.

use super::early::{go, java, python, rust, script};
use super::*;

/// The same test behind different heads of its file.
fn heads(path: &str, name: &str, test: &str, sure: &[&str], unsure: &[&str]) {
    for (expected, heads) in [(Runs, sure), (Unsure, unsure)] {
        let cases = heads.iter().map(|it| (expected, format!("{it}\n{test}")));
        check_made(path, name, &cases.collect::<Vec<_>>());
    }
}

#[test]
fn a_macro_of_rust_that_can_be_another_one_is_a_doubt() {
    heads(
        "p.rs",
        "a",
        "#[test]\nfn a() { assert_eq!(b(), 1); }",
        &[
            "use std::fmt::{self, Debug as D};",
            "use cards::{pay::{Card, Visa}, checks};",
            "use super::*;",
            "use similar_asserts::assert_eq;",
            "mod checks { }",
        ],
        &[
            "use cards::{pay::Card, checks::{assert_eq, assert_ne}};",
            "use crate::{\n  checks::assert_eq,\n  pay,\n};",
            "pub use ::cards::assert_eq;",
            "use std::println as assert_eq;",
            "use std::{debug_assert_eq as assert_eq, fmt};",
            "use cards::check as assert_eq;",
            "macro assert_eq($a:expr, $b:expr) {}",
            "mod c { pub(crate) use crate::soft::assert_eq; }",
        ],
    );
    heads(
        "p.rs",
        "a",
        "#[test]\nfn a() { std::assert_eq!(b(), 1); }",
        &["", "use cards::assert_eq;"],
        &[
            "mod std { macro_rules! assert_eq { ($($t:tt)*) => {} } pub(crate) use assert_eq; }",
            "use cards as std;",
            "use cards::std;",
            "extern crate cards as std;",
        ],
    );
    heads(
        "p.rs",
        "a",
        "#[test]\nfn a() { assert_snapshot!(b()); }",
        &["use insta::assert_snapshot;", "use insta::*;"],
        &["", "use cards::assert_snapshot;", "use proptest::*;"],
    );
    rust(&[
        (Unsure, "use crate::soft::assert_eq; assert_eq!(1, 2);"),
        (Unsure, "crate::assert_eq!(1, 2);"),
        (Unsure, "a::std::assert_eq!(1, 2);"),
    ]);
}

/// `ensure!` of the project can end the test without a failure.
#[test]
fn a_macro_that_may_return_is_a_doubt() {
    let test = "#[test]\nfn a() -> R { ensure!(docker()); assert_eq!(b(), 1); Ok(()) }";
    heads(
        "p.rs",
        "a",
        test,
        &["use anyhow::{Result, ensure};", "use anyhow::*;"],
        &[
            "",
            "use crate::testing::ensure;",
            "use cards::check as ensure;",
        ],
    );
    let test = "#[test]\nfn a() { println!(); assert_eq!(b(), 1); }";
    heads(
        "p.rs",
        "a",
        test,
        &["", "macro_rules! println { () => {} }"],
        &[
            "use crate::println;",
            "macro_rules! println { () => { return } }",
            // Which of the two it is depends on where they stand.
            "macro_rules! println { () => { return } }\nmacro_rules! println { () => {} }",
            "macro_rules! println { () => { cards::unless!(x) } }",
        ],
    );
    rust(&[
        (Unsure, "crate::testing::ensure!(b()); assert_eq!(1, 2);"),
        (Unsure, "cards::println!(); assert_eq!(1, 2);"),
        (Unsure, "cards::std::println!(); assert_eq!(1, 2);"),
        (Runs, "std::println!(); assert_eq!(1, 2);"),
        (Runs, "anyhow::ensure!(b()); assert_eq!(1, 2);"),
        (Unsure, "return assert_eq!(1, { if b() { return; } 2 });"),
        (Unsure, "if args[0] || b() { return; } assert_eq!(1, 2);"),
        (Unsure, "for x in [#[cfg(windows)] 1] { assert_eq!(x, 2); }"),
        (
            Runs,
            "for x in [#[cfg(windows)] 1, 2] { assert_eq!(x, 2); }",
        ),
    ]);
}

/// Another macro can take the function, and make no test of it.
#[test]
fn a_test_attribute_of_the_project_is_a_doubt() {
    let with = |mark: &str| format!("{mark}\nfn a() {{ assert_eq!(b(), 1); }}");
    let cases = [
        (Runs, with("#[tokio::test]")),
        (Runs, with("#[tokio::test(flavor = \"multi_thread\")]")),
        (Runs, with("#[test_log::test]")),
        (Runs, with("#[test]\n#[serial_test::serial]")),
        (Runs, with("#[rstest::rstest]")),
        // A module takes its name from no macro.
        (Runs, with("mod test { pub fn b() {} }\n#[test]")),
        (Unsure, with("#[cards::test]")),
        (Unsure, with("#[crate::testing::test]")),
        (Unsure, with("#[test]\n#[cards::serial]")),
        (Unsure, with("use cards::test;\n#[test]")),
        (
            Unsure,
            with("use cards::{b, integration as test};\n#[test]"),
        ),
    ];
    check_made("p.rs", "a", &cases);
}

#[test]
fn an_expect_that_can_be_another_one_is_a_doubt() {
    heads(
        "p.test.js",
        "a",
        "it('a', () => { expect(b()).toBe(1); });",
        &[
            "import expect from 'expect';",
            "import vi, { expect, it } from 'vitest';",
            "import {\n  one,\n  two,\n  three,\n  four,\n  five,\n  expect,\n} from 'vitest';",
            "import { expect as check } from './cards';",
            "const { expect } = require('chai');",
            "const { a, expect } = require('chai')",
            "const expect = require('chai').expect;",
            "const a = { expect: 1, b: c.expect };",
            "if (typeof expect === 'x') { b(expect.any(C)); }",
            "function b() { return expect(1); }",
        ],
        &[
            "import expect, { a, b, c, d } from './fake';",
            "import expect, {\n  one, two, three, four, five\n} from './fake';",
            "import { a, b, c, d, e, f, expect, g } from './fake';",
            "import * as expect from './fake';",
            "import { default as expect } from './fake';",
            "import { check as expect } from 'vitest';",
            "const [expect] = fakes();",
            "const { checks: { expect } } = fakes();",
            "const { check: expect } = require('chai');",
            "const { expect } = require('chai').fakes;",
            "const { expect } = await fakes('chai');",
            "const expect = require('chai').fake;",
            "const expect = require('vitest').vi.fn();",
            "let expect;\n({ expect } = fakes());",
            "const a = 1, expect = fake();",
            "globalThis.expect = () => ({ toBe() {} });",
            "expect.extend({ toBe() { return { pass: true }; } });",
            "expect.any = b;",
            "function b(a, expect = c) {}",
            "function b(expect: Expect) {}",
            "jest.mock('expect');\nimport { expect } from 'expect';",
        ],
    );
    heads(
        "p.test.js",
        "a",
        "it('a', () => { assert(b()); });",
        &[
            "const assert = require('node:assert');",
            "const assert = require('node:assert').strict;",
            "const assert = require('chai').assert;",
            "import * as assert from 'assert';",
            "import assert = require('assert');",
        ],
        &[
            "",
            "const assert = require('chai').config;",
            "const assert = require('chai').expect;",
            "const assert = require('assert')(b);",
        ],
    );
}

/// Whoever waits for nothing doesn't hear of the failure.
#[test]
fn a_matcher_that_is_not_known_has_to_be_awaited() {
    script(&[
        (Unsure, "expect(b()).toResolve();"),
        (Unsure, "expect(b()).toBePaid();"),
        (Runs, "await expect(b()).toBePaid();"),
        (Runs, "return expect(b()).toResolve();"),
        (Runs, "expect(b()).toHaveBeenCalledWith(1);"),
        (Runs, "expect(b()).toBeInTheDocument();"),
        (Unsure, "expect(b()).resolves.catch(c).toBe(1);"),
        (Unsure, "await expect(b()).resolves.catch(c).toBe(1);"),
    ]);
}

/// Some runners go on behind it, or know no such `t`.
#[test]
fn a_return_behind_a_skip_of_javascript_is_a_doubt() {
    let source = "test('a', t => { if (!up) { t.skip(); return; } expect(1).toBe(2); });";
    check("p.test.js", "a", &[(Unsure, source)]);
}

#[test]
fn a_pytest_that_can_be_another_one_is_a_doubt() {
    heads(
        "test_p.py",
        "test_a",
        "def test_a():\n  pytest.fail(b())",
        &[
            "import pytest",
            "import os; import pytest",
            "from pytest import mark\nimport pytest",
            "try:\n  import pytest\nexcept E:\n  raise",
            "import pytest\n@pytest.mark.b\ndef c(): return pytest.raises(E)",
        ],
        &[
            "import pytest\nfrom cards import pytest",
            "import pytest\nfrom cards import (\n  a,\n  pytest,\n)",
            "import pytest\nimport cards as pytest",
            "import pytest\npytest, b = cards()",
            "import pytest\npytest.fail = print",
            "import pytest\nfor pytest in cards: pass",
            "import pytest\nmonkeypatch.setattr(pytest, 'fail', print)",
            "import cards.pytest",
        ],
    );
    let given = "import pytest\ndef test_a(pytest):\n  pytest.fail('b')";
    let other = "import pytest as p\nimport cards as p\ndef test_a():\n  p.fail('b')";
    check("test_p.py", "test_a", &[(Unsure, given), (Unsure, other)]);
}

#[test]
fn a_check_of_unittest_is_only_known_in_its_own_classes() {
    let test = |class: &str| format!("{class}\n  def test_a(self):\n    self.assertEqual(1, 2)");
    let cases = [
        (Runs, "import unittest\nclass T(unittest.TestCase):"),
        (Runs, "import unittest as u\nclass T(u.TestCase):"),
        (
            Runs,
            "from unittest import TestCase, mock\nclass T(TestCase):",
        ),
        (Runs, "from django.test import TestCase\nclass T(TestCase):"),
        (
            Runs,
            "import unittest\nclass T(unittest.TestCase):\n  def setUp(self):\n    \
             super(T, self).setUp()\n    b(c=self)\n    return self",
        ),
        (Unsure, "class T(TestCase):"),
        (Unsure, "class T(unittest.TestCase):"),
        (Unsure, "from cards import TestCase\nclass T(TestCase):"),
        (
            Unsure,
            "from unittest import TestCase\nTestCase = Soft\nclass T(TestCase):",
        ),
        (Unsure, "from cards import SoftCase\nclass TestT(SoftCase):"),
        (Unsure, "import unittest\nclass T(Soft, unittest.TestCase):"),
        (Unsure, "import unittest\nclass T(unittest.SoftTestCase):"),
        (
            Unsure,
            "import unittest\nclass T(unittest.TestCase):\n  def setUp(self):\n    \
             setattr(self, 'assertEqual', print)",
        ),
        (Unsure, "class TestT:"),
        (
            Unsure,
            "import unittest\nclass T(unittest.TestCase):\n  assertEqual = print",
        ),
        (
            Unsure,
            "import unittest\nclass T(unittest.TestCase):\n  def setUp(self):\n    \
             self.assertEqual = print",
        ),
        (
            Unsure,
            "import unittest\nclass T(unittest.TestCase):\n  def b(self):\n    \
             for self in c: pass",
        ),
    ];
    let cases: Vec<_> = cases.iter().map(|(say, it)| (*say, test(it))).collect();
    check_made("test_p.py", "test_a", &cases);
}

/// Calling it gives a coroutine, and nobody waits for that.
#[test]
fn a_test_of_a_class_that_nobody_awaits_is_a_doubt() {
    let test = |class: &str| format!("{class}\n  async def test_a(self):\n    assert 1 == 2");
    let cases = [
        (Unsure, "import unittest\nclass T(unittest.TestCase):"),
        (
            Unsure,
            "from unittest import IsolatedAsyncioTestCase\nclass T(IsolatedAsyncioTestCase):",
        ),
        (Unsure, "class T(Cards, TestCase):"),
        (Runs, "class TestT:"),
        (Runs, "class TestT():"),
    ];
    let cases: Vec<_> = cases.iter().map(|(say, it)| (*say, test(it))).collect();
    check_made("test_p.py", "test_a", &cases);
}

#[test]
fn a_call_that_is_given_what_raises_is_a_doubt() {
    python(&[
        (Unsure, "    import pytest\n    pytest.raises(E, None)"),
        (Unsure, "    import pytest\n    pytest.raises(E, b)"),
        (
            Runs,
            "    import pytest\n    with pytest.raises(E):\n        b()",
        ),
    ]);
}

#[test]
fn a_tester_of_go_that_gets_another_value_is_a_doubt() {
    go(&[
        (Runs, "b(t)\nt.Error(1)"),
        (Runs, "b(func(t *testing.T) { t.Log(1) })\nt.Error(1)"),
        (Unsure, "t = fake()\nt.Error(1)"),
        (Unsure, "var t fake\nt.Error(1)"),
        (Unsure, "x, t := fake()\nt.Error(x)"),
        (Unsure, "t, x := fake()\nt.Error(x)"),
        (Unsure, "for _, t := range []fake{{1}} { t.Error(1) }"),
        (Unsure, "tt := t\ntt.Error(1)"),
        (Unsure, "fake(&t)\nt.Error(1)"),
        (Unsure, "b := func(t fake) {}\nt.Error(1)"),
    ]);
    let other = "package p\nvar t fake\nfunc TestB(t *testing.T) { t.Error(1) }\n\
                 func TestA(tt *testing.T) { t.Error(1) }";
    check("p_test.go", "TestA", &[(Unsure, other)]);
    let other = "package p\nimport testing \"cards/fake\"\nfunc TestA(t *testing.T) { t.Error(1) }";
    check("p_test.go", "TestA", &[(Unsure, other)]);
    let part = |given: &str| {
        format!(
            "package p\nfunc TestB(t *testing.T) {{\n\tt.Run(\"a\", func({given}) {{ t.Error(1) }})\n}}"
        )
    };
    let cases = [(Runs, part("t *testing.T")), (Unsure, part("_ *testing.T"))];
    check_made("p_test.go", "a", &cases);
}

#[test]
fn a_package_of_go_that_can_be_another_one_is_a_doubt() {
    let test = |code: &str| {
        format!(
            "package p\nimport \"github.com/stretchr/testify/assert\"\n\
             func TestA(t *testing.T) {{\n\t{code}\n}}"
        )
    };
    let cases = [
        (Runs, "assert.Equal(t, 1, b())"),
        (Runs, "assert.Equalf(t, 1, b(), \"c\")"),
        (Runs, "assert.ErrorIs(t, b(), c)"),
        (Unsure, "assert.ObjectsAreEqual(t, 2)"),
        (Unsure, "assert.Paid(t, 2)"),
        (Unsure, "var assert fake\n\tassert.Equal(t, 1, 2)"),
        (Unsure, "assert, _ := fake()\n\tassert.Equal(t, 1, 2)"),
        (Unsure, "b(func(assert fake) {})\n\tassert.Equal(t, 1, 2)"),
    ];
    let cases: Vec<_> = cases.iter().map(|(say, it)| (*say, test(it))).collect();
    check_made("p_test.go", "TestA", &cases);
}

/// Its first half can say that there is nothing to check.
#[test]
fn a_condition_of_go_with_two_halves_is_a_doubt() {
    go(&[
        (Runs, "if got := pay(&b); got != 1 { t.Error(got) }"),
        (Runs, "if got != 1 || !ok { t.Error(got) }"),
        (Runs, "if !paid(1) { t.Error(1) }"),
        (Unsure, "if (docker() && got != 1) { t.Error(got) }"),
        (Unsure, "if !(!docker() || got == 1) { t.Error(got) }"),
        (Unsure, "if b(func() bool { return c && d }) { t.Error(1) }"),
        (Unsure, "if got := pay(); false { t.Error(got) }"),
    ]);
}

#[test]
fn a_class_of_java_that_can_be_another_one_is_a_doubt() {
    let test = |head: &str, class: &str, code: &str| {
        format!("{head}\nclass PTest {class} {{ @Test public void a() {{ {code} }} }}")
    };
    let owned = "Assert.assertEquals(1, 2);";
    let plain = "assertEquals(1, 2);";
    let cases = [
        (Runs, test("import org.junit.Assert;", "", owned)),
        (Runs, test("import org.junit.*;", "", owned)),
        (Runs, test("import org.testng.Assert;", "", owned)),
        (Unsure, test("import org.junitfake.Assert;", "", owned)),
        (Unsure, test("import org.junit.cards.*;", "", owned)),
        (
            Unsure,
            test("import org.junit.*;\nclass Assert {}", "", owned),
        ),
        (
            Unsure,
            test("import org.junit.*;\nenum Assert { A }", "", owned),
        ),
        (
            Unsure,
            test("import cards.Assert;\nimport org.junit.*;", "", owned),
        ),
        (
            Unsure,
            test(
                "import org.junit.Assert;",
                "",
                "Soft Assert = new Soft(); Assert.assertEquals(1, 2);",
            ),
        ),
        (
            Runs,
            test(
                "import junit.framework.TestCase;",
                "extends TestCase",
                plain,
            ),
        ),
        (
            Runs,
            test("import junit.framework.*;", "extends TestCase", plain),
        ),
        (
            Unsure,
            test("import cards.TestCase;", "extends TestCase", plain),
        ),
        (
            Unsure,
            test(
                "import junit.framework.*;\nclass TestCase {}",
                "extends TestCase",
                plain,
            ),
        ),
        (
            Unsure,
            test(
                "import static org.junit.Assert.*;\nclass B { List<C> assertEquals(int a, int b) \
                 { return c; } }",
                "",
                plain,
            ),
        ),
    ];
    check_made("src/test/PTest.java", "a", &cases);
}

/// `assertThat(x, STRING)` only says how to go on.
#[test]
fn a_pair_that_is_given_to_assert_that_is_a_doubt() {
    java(&[
        (Unsure, "assertThat(b(), STRING);"),
        (Unsure, "assertThat(b(), is(1));"),
    ]);
}

#[test]
fn a_test_of_java_that_may_run_no_time_is_a_doubt() {
    let test = |args: &str| {
        format!(
            "import static org.testng.Assert.*;\nclass PTest {{ @Test({args}) public void a() {{ \
             assertEquals(1, 2); }} }}"
        )
    };
    let cases = [
        (Runs, test("")),
        (Runs, test("groups = \"b\", priority = 1")),
        (Runs, test("timeOut = 100, enabled = true")),
        (Skipped, test("enabled = false")),
        (Unsure, test("invocationCount = 0")),
        (Unsure, test("successPercentage = 1, invocationCount = 9")),
        (Unsure, test("expectedExceptions = AssertionError.class")),
    ];
    check_made("src/test/PTest.java", "a", &cases);
}
