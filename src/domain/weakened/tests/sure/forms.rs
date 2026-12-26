//! Which forms of a check, a failure and a skip belong to the test for sure, and what
//! only looks like one of them.

use super::*;

/// All of them make a test certain or a doubt, as the only line of it.
fn lines(path: &str, name: &str, around: (&str, &str), sure: &[&str], unsure: &[&str]) {
    let test = |line: &&str| format!("{}{line}{}", around.0, around.1);
    for (expected, lines) in [(Runs, sure), (Unsure, unsure)] {
        let tests: Vec<_> = lines.iter().map(test).collect();
        let cases: Vec<_> = tests.iter().map(|it| (expected, it.as_str())).collect();
        check(path, name, &cases);
    }
}

#[test]
fn the_checks_of_rust_are_known() {
    let around = ("#[test]\nfn a() {\n b();\n ", "\n}");
    lines(
        "p.rs",
        "a",
        around,
        &[
            "assert!(b());",
            "assert_eq!(b(), 1);",
            "assert_eq!(b(), 1)",
            "assert_ne! { b(), 1 }",
            "std::assert_matches!(b(), Some(_));",
            "insta::assert_snapshot!(b());",
            "insta::assert_debug_snapshot!(b());",
            "pretty_assertions::assert_eq!(b(), 1);",
            "panic!(\"no\");",
            "unreachable!();",
        ],
        &[
            "check_card(b());",
            "assert_paid(b());",
            "assert_paid!(b());",
            // Without an import, it is one of the project.
            "assert_matches!(b(), Some(_));",
            "assert_debug_snapshot!(b());",
            "cards::assert_eq!(b(), 1);",
            "debug_assert!(b());",
            "let up = check_docker(); if up { assert_eq!(1, 2); }",
            "let x = b(|| assert!(c()));",
            "let x = X { run: Box::new(1), f: || { assert_eq!(1, 2); } };",
            "b(assert!(c()));",
            "assert!(b()).c();",
            "assert = (b());",
            "let () = assert!(b());",
            "b().unwrap();",
            "assert!(b(), \"{}\", if c() { return } else { 1 });",
        ],
    );
    let named = "fn assert() {}\n#[test]\nfn a() { assert!(b()); }\n";
    check("p.rs", "a", &[(Runs, named)]);
    let test = "#[test]\nfn a() { assert_eq!(b(), 1); }\n";
    let with = |line: &str| format!("{line}\n{test}");
    check(
        "p.rs",
        "a",
        &[
            (Runs, &with("use pretty_assertions::assert_eq;")),
            (
                Runs,
                &with("use pretty_assertions::{assert_eq, assert_ne};"),
            ),
            (Unsure, &with("use cards::assert_eq;")),
            (Unsure, &with("use cards::{b, assert_eq};")),
            (
                Unsure,
                &with("macro_rules! assert_eq { ($($t:tt)*) => {} }"),
            ),
            (Runs, &with("macro_rules! assert_paid { () => {} }")),
        ],
    );
}

/// Without a panic, a test with `should_panic` fails.
#[test]
fn a_return_only_fails_a_test_that_surely_has_to_panic() {
    let test = "fn a() { if !up() { return; } assert_eq!(1, 2); }";
    let with = |mark: &str| format!("#[test]\n{mark}\n{test}");
    check(
        "p.rs",
        "a",
        &[
            (Runs, &with("#[should_panic]")),
            (Unsure, &with("#[cfg_attr(windows, should_panic)]")),
        ],
    );
}

#[test]
fn the_checks_of_go_are_known() {
    let around = (
        "package p\nimport (\n\t\"testing\"\n\t\"github.com/stretchr/testify/assert\"\n\t\
         \"github.com/stretchr/testify/require\"\n)\nfunc TestA(t *testing.T) {\n\tb()\n\t",
        "\n}",
    );
    lines(
        "p_test.go",
        "TestA",
        around,
        &[
            "t.Error(1)",
            "t.Fatalf(\"%v\", 1)",
            "t.FailNow()",
            "if b() != 1 { t.Error(1) }",
            "if err := b(); err != nil {\n\t\tt.Log(1)\n\t\tt.Fatal(err)\n\t}",
            "if err := b(); err != nil {\n\t\tt.Error(err)\n\t\treturn\n\t}\n\tc()",
            "assert.Equal(t, 1, b())",
            "require.NoError(t, b())",
        ],
        &[
            "assertPay(t)",
            "log.Fatal(1)",
            "slog.Error(\"no docker\")",
            "log(err.Error())",
            "err.Error()",
            "x.t.Error(1)",
            "cards.Equal(t, 1, b())",
            "assert.Equal(c, 1, b())",
            "assert.Equal(t.c, 1, b())",
            "t, Error(1)",
            "assert.New(t)",
            "assert.Equal(t, 1, b()).c()",
            "t.Error(1).c()",
            "assert.ObjectsAreEqual(1, b())",
            "if docker() && b() != 1 { t.Error(1) }",
            "if false { t.Error(1) }",
            "if b() != 1 { c() }",
            "if b() != 1 { if c() { t.Error(1) } }",
            "if b() != 1 {\n\t\tif c() { return }\n\t\tt.Error(1)\n\t}",
            "if docker() { c() } else { t.Error(1) }",
            "switch x() {\n\tcase 1:\n\tdefault:\n\t\tassert.Equal(t, 1, b())\n\t}",
            "log(err.Error())\n\tif up() { assertPay(t) }",
            "assert := cards(t)\n\tassert.Equal(t, 1, b())",
        ],
    );
    // Without the import, it could be anything.
    let source = "func TestA(t *testing.T) {\n\tassert.Equal(t, 1, b())\n}";
    let with = |line: &str| format!("package p\n{line}\n{source}");
    check(
        "p_test.go",
        "TestA",
        &[
            (Unsure, &with("")),
            (Runs, &with("import \"github.com/stretchr/testify/assert\"")),
            (
                Unsure,
                &with("import other \"github.com/stretchr/testify/assert\""),
            ),
            (Unsure, &with("import \"cards/assert\"")),
        ],
    );
}

#[test]
fn the_checks_of_javascript_are_known() {
    let around = ("it('a', async () => {\n  b();\n  ", "\n});");
    lines(
        "p.test.js",
        "a",
        around,
        &[
            "expect(b()).toBe(1);",
            "expect(b()).toBe(1)",
            "expect(b()).not.toBe(1);",
            "expect(b()).to.equal(1);",
            "expect(b()).to.be.true;",
            "expect(b()).to.have.property('c').that.is.a('string');",
            "await expect(b()).toBePaid();",
            "await expect(b()).resolves.toBe(1);",
            "return expect(b()).rejects.toThrow();",
        ],
        &[
            "expect(b());",
            "expect(b()).toBePaid();",
            "expect(b()).to.be;",
            "expect(b()).to.equal;",
            "expect(b()).total(1);",
            "await expect(b()).total(1);",
            "expect(b()), toBe(1);",
            "expect(b()).withContext('c');",
            "expect(b()).resolves.toBe(1);",
            "expect(b()).resolves.toBe(1).catch(() => {});",
            "await expect(b()).resolves.toBe(1).catch(() => {});",
            "await expect(b()).resolves.toBe(1).then(() => {}, () => {});",
            "await expect(b()).toMatchSnapshot;",
            "expect.assertions(1);",
            "expect.hasAssertions();",
            "expect.anything();",
            "expect.soft(b()).toBe(1);",
            "c ?? expect(b()).toBe(1);",
            "c && expect(b()).toBe(1);",
            "c, expect(b()).toBe(1);",
            "void expect(b()).toBe(1);",
            "const c = expect(b()).toBe(1);",
            "assert.equal(1, b());",
            "assertPay(b());",
            "const run = () => { if (!up) return; expect(1).toBe(2); }; run();",
            "(async () => { await up(); expect(1).toBe(2); })();",
            "const all = [() => { expect(1).toBe(2); }];",
            "await pay().then(v => { expect(v).toBe(2); }).catch(() => {});",
            "await pay().then(v => { expect(v).toBe(2); }, () => {});",
            "await Promise.race([sleep(1), expect(p).resolves.toBe(2)]);",
            "await Promise.allSettled([expect(p).resolves.toBe(2)]);",
            "try { expect(1).toBe(2); } finally { return; }",
        ],
    );
}

#[test]
fn where_a_check_of_javascript_comes_from_counts() {
    let expects = |line: &str| format!("{line}\nit('a', () => {{ expect(b()).toBe(1); }});");
    let asserts = |line: &str| format!("{line}\nit('a', () => {{ assert.equal(b(), 1); }});");
    let calls = |line: &str| format!("{line}\nit('a', () => {{ assert(b()); }});");
    check(
        "p.test.js",
        "a",
        &[
            (Runs, &expects("import { expect, it } from 'vitest';")),
            (Runs, &expects("import { expect } from 'chai';")),
            (Runs, &expects("import expect from 'expect';")),
            (Runs, &expects("const { expect } = require('chai');")),
            (Unsure, &expects("import { expect } from './cards.js';")),
            (Unsure, &expects("import { check as expect } from 'chai';")),
            (Unsure, &expects("const { expect } = require('./cards');")),
            (Unsure, &expects("const { expect } = cards('chai');")),
            (Unsure, &expects("const expect = cards();")),
            (Unsure, &expects("expect = cards();")),
            (Unsure, &expects("const c = function (expect) {};")),
            (Unsure, &expects("function c(d, expect) {}")),
            (Unsure, &expects("const c = ({ expect }) => {};")),
            (Unsure, &expects("const c = expect => {};")),
            (Unsure, &expects("function expect() {}")),
            // Its checks only count once somebody waits for them.
            (
                Unsure,
                &expects("import { it, expect } from '@playwright/test';"),
            ),
            (Runs, &asserts("import assert from 'node:assert';")),
            (Runs, &asserts("import { assert } from 'chai';")),
            (Runs, &asserts("const assert = require('assert');")),
            (Unsure, &asserts("import assert from './cards.js';")),
            (Unsure, &asserts("import * as cards from 'node:assert';")),
            (Runs, &calls("import assert from 'node:assert';")),
            (Unsure, &calls("")),
        ],
    );
    let line = |line: &str| {
        format!("import assert from 'node:assert';\nit('a', async () => {{ {line} }});")
    };
    check(
        "p.test.js",
        "a",
        &[
            (Runs, &line("assert.throws(() => b());")),
            (Runs, &line("await assert.rejects(b());")),
            (Unsure, &line("assert.rejects(b());")),
            (Unsure, &line("assert.cards(b());")),
            (Unsure, &line("assert.equal(b(), 1).c();")),
            (Unsure, &line("assert.equal;")),
        ],
    );
}

#[test]
fn a_return_of_a_function_in_a_test_ends_only_that() {
    let script = ("it('a', () => {\n  ", "\n  expect(c()).toBe(1);\n});");
    let sure = [
        "const b = function* () { return; };",
        "const b = async () => { return; };",
    ];
    lines("p.test.js", "a", script, &sure, &["if (b) { return; }"]);
    let python = ("def test_a():\n    ", "\n    assert d()\n");
    let sure = "if a:\n        def b():\n            return 1\n        c(b)";
    let unsure = "if a:\n        def b():\n            return 1\n        return";
    lines("test_p.py", "test_a", python, &[sure], &[unsure]);
}

/// The reason tells where to look.
#[test]
fn a_doubt_says_whether_a_return_or_a_check_is_the_matter() {
    let why = |code: &str| {
        let text = Text::Whole(format!("#[test]\nfn a() {{ {code} }}"));
        let named = tests_named("p.rs", &text, &["a"], true, &mut Budget::default());
        named.unsure[0].why
    };
    let returns = "it may end before it checks anything";
    let unchecked = "no check that is known here surely runs in it";
    assert_eq!(why("if b() { return; } assert!(c());"), returns);
    assert_eq!(why("if b() { return; }"), returns);
    assert_eq!(why("check_card();"), unchecked);
    assert_eq!(why(""), unchecked);
}

/// Calling it runs none of its code.
#[test]
fn a_generator_that_nobody_asks_for_values_is_a_doubt() {
    check(
        "p.test.js",
        "a",
        &[
            (Runs, "it('a', function () { expect(b()).toBe(1); });"),
            (Unsure, "it('a', function* () { expect(b()).toBe(1); });"),
            (
                Unsure,
                "it('a', async function *b() { expect(b()).toBe(1); });",
            ),
        ],
    );
}

/// A run doesn't show that a group ended before its test.
#[test]
fn a_return_in_a_group_before_the_test_is_a_doubt() {
    let source = "describe('b', () => { if (!process.env.X) return; it('a', () => { \
                  expect(1).toBe(2); }); });";
    check("p.test.js", "a", &[(Unsure, source)]);
}

#[test]
fn the_checks_of_python_are_known() {
    let around = (
        "import pytest, unittest\nclass PTest(unittest.TestCase):\n  def test_a(self):\n    \
         b()\n    ",
        "\n",
    );
    lines(
        "test_p.py",
        "test_a",
        around,
        &[
            "assert b()",
            "assert b(), 'why'",
            "assert (b())",
            "assert (b(), 1) == c",
            "self.assertEqual(1, b())",
            "self.fail('no')",
            "pytest.fail('no')",
            "with pytest.raises(ValueError):\n        b()",
            "with pytest.raises(ValueError, match='c') as why:\n        b()",
            "with self.assertRaises(ValueError):\n        b()",
        ],
        &[
            "assert (b(), 'why')",
            "check_pay(b())",
            "check_pay() if docker() else None",
            "docker() and check_pay()",
            "[check_pay(c) for c in cards if c.up]",
            "f = lambda: check_pay()",
            "self.assertPaid(b())",
            "self.assertRaises(ValueError)",
            "cards.assertEqual(1, b())",
            "pytest.raises(ValueError)",
            // Without a `with`, the second one can be `None`.
            "pytest.raises(ValueError, b)",
            "pytest.raises(ValueError, match='c')",
            "self.assertRaises(ValueError, msg='c')",
            "pytest.approx(1)",
            "x = pytest.raises(ValueError, b)",
            "with b():\n        assert c",
            "with b(), pytest.raises(ValueError):\n        b()",
            "with pytest.raises(ValueError), b():\n        c()",
            "with pytest.warns(UserWarning):\n        b()",
            "with pytest.raises(ValueError):\n        if b(): return\n        c()",
        ],
    );
    let test = "def test_a():\n  pytest.fail(b())\n";
    let with = |before: &str| format!("{before}\n{test}");
    let own = "from unittest import TestCase\nclass TestB(TestCase):\n  def assertEqual(self, a, b):\n    pass\n  \
               def test_a(self):\n    self.assertEqual(1, 2)\n";
    check(
        "test_p.py",
        "test_a",
        &[
            (Runs, &with("import pytest")),
            (Unsure, &with("")),
            (Unsure, &with("from cards import pytest")),
            (Unsure, &with("import pytest\npytest = cards()")),
            (Runs, "import pytest as p\ndef test_a():\n  p.fail(b())\n"),
            (Unsure, own),
        ],
    );
}

#[test]
fn the_checks_of_java_are_known() {
    let around = (
        "import static org.assertj.core.api.Assertions.assertThat;\n\
         import static org.junit.jupiter.api.Assertions.*;\nimport org.junit.jupiter.api.\
         Assertions;\nclass PTest {\n @Test void a() {\n  b();\n  ",
        "\n }\n}",
    );
    lines(
        "src/test/PTest.java",
        "a",
        around,
        &[
            "assertEquals(1, b());",
            "Assertions.assertEquals(1, b());",
            "assertThrows(E.class, () -> b());",
            "fail(\"no\");",
            "assertThat(b()).isEqualTo(1);",
            "assertThat(b()).as(\"c\").hasSize(1).contains(2);",
            "if (c()) b(); else assertEquals(1, 2);\n  assertEquals(1, b());",
        ],
        &[
            "assertPaid(b());",
            "cards.assertEquals(1, b());",
            "Cards.assertEquals(1, b());",
            "assertThat(b());",
            "assertThat(b(), is(1));",
            "assertThat(b()).as(\"c\");",
            "assertThat(b()).c = d.isEmpty();",
            "assertThat(b()).usingRecursiveComparison();",
            "assertEquals(1, b()).c();",
            "verify(b).pay();",
            "assert b();",
            "Runnable c = () -> assertEquals(1, b());",
            "try { assertEquals(1, b()); } finally { return; }",
        ],
    );
    let with = |import: &str| {
        format!("{import}\nclass PTest {{ @Test void a() {{ assertEquals(1, b()); }} }}")
    };
    let own = "import static org.junit.Assert.*;\nclass PTest { @Test void a() { assertEquals(1, \
               b()); } void assertEquals(int a, int b) {} }";
    check(
        "src/test/PTest.java",
        "a",
        &[
            (Runs, &with("import static org.junit.Assert.assertEquals;")),
            (
                Runs,
                &with("import static org.testng.Assert.*;").replace("void", "public void"),
            ),
            (Unsure, &with("import static cards.Checks.assertEquals;")),
            (Unsure, &with("import static org.junit.Assert.assertTrue;")),
            (
                Unsure,
                &with("import static org.junit.Assert.*;\nimport static cards.Checks.*;"),
            ),
            (Unsure, &with("import java.util.List;")),
            (
                Unsure,
                &with(
                    "import static org.junit.Assert.*;\nimport static cards.Checks.assertEquals;",
                ),
            ),
            (
                Runs,
                &with("import junit.framework.TestCase;\nclass Cards extends TestCase {}"),
            ),
            (
                Runs,
                &with("import static org.junit.Assert.*;\nimport cards.*;"),
            ),
            (Unsure, own),
        ],
    );
}

/// What ends or skips something else hides no return.
#[test]
fn only_the_test_itself_can_skip_or_fail_before_a_return() {
    let rust = |line: &str| {
        format!("#[test]\nfn a() {{ if !docker() {{ {line} return; }} assert_eq!(1, 2); }}")
    };
    for line in ["server.abort();", "log(args().skip(1));", "assert!(up());"] {
        check("p.rs", "a", &[(Unsure, &rust(line))]);
    }
    let go = |line: &str| {
        format!(
            "package p\nfunc TestA(t *testing.T) {{\n\tif err := up(); err != nil \
             {{\n\t\t{line}\n\t\treturn\n\t}}\n\tt.Fatal(1)\n}}"
        )
    };
    for (expected, line) in [
        (Runs, "t.Skip(\"no docker\")"),
        (Runs, "t.Error(err)"),
        (Runs, "t.Skipf(\"%v\", err);"),
        (Unsure, "slog.Error(\"no docker\")"),
        (Unsure, "log.Print(fmt.Errorf(\"x: %w\", err))"),
        (Unsure, "log.Error(err)"),
        (Unsure, "x.t.Error(err)"),
        (Unsure, "if t.Skip(); c() {}"),
        (Unsure, "t.Log(err)"),
        (Unsure, "go t.Error(err)"),
    ] {
        check("p_test.go", "TestA", &[(expected, &go(line))]);
    }
    let script = |line: &str| {
        format!("test('a', t => {{ if (!up) {{ {line} return; }} expect(1).toBe(2); }});")
    };
    for (expected, line) in [
        (Unsure, "t.skip();"),
        (Unsure, "controller.abort();"),
        (Unsure, "cards.skip(1);"),
        (Unsure, "c.t.skip();"),
        (Unsure, "expect(1).toBe(1);"),
        (Unsure, "t: skip();"),
    ] {
        check("p.test.js", "a", &[(expected, &script(line))]);
    }
    // What a table gives, and another value of the name, are no tester.
    let skip = "if (!up) { t.skip(); return; } expect(1).toBe(2);";
    for source in [
        format!("it.each(cards)('a', t => {{ {skip} }});"),
        format!("it('a', t => {{ {{ const t = cards(); }} {skip} }});"),
        format!("it('a', (c, t) => {{ {skip} }});"),
    ] {
        check("p.test.js", "a", &[(Unsure, &source)]);
    }
    let python =
        "def test_a():\n  if not docker():\n    server.abort()\n    return\n  assert False";
    check("test_p.py", "test_a", &[(Unsure, python)]);
    let java = |line: &str| {
        format!("class PTest {{ @Test void a() {{ if (!up()) {{ {line} return; }} fail(); }} }}")
    };
    for line in ["in.skip(1);", "log.fail(\"no\");", "Assumptions.of(1);"] {
        check("src/test/PTest.java", "a", &[(Unsure, &java(line))]);
    }
}

/// One surely reached check is enough, whatever the rest of the test does.
#[test]
fn what_stands_beside_a_sure_check_changes_nothing() {
    let around = ("#[test]\nfn a() {\n ", "\n assert!(b());\n}");
    lines(
        "p.rs",
        "a",
        around,
        &[
            "if c() { assert!(d()); }",
            "for x in c() { if x { continue; } d(x); }",
            "loop { if c() { break; } }",
            "let x = c().map(|x| { if x { return 1; } 2 });",
            "let x = c().unwrap_or_else(|| 1) + 2;",
        ],
        &[
            // Its type stands between its head and its code.
            "let x = |x: u8| -> Result<u8, E> { return Ok(x); };",
            "loop { if c() { return; } }",
            "let x = c().unwrap_or_else(|| 1) + if d() { return } else { 2 };",
            "let x = (c(|| 1), if d() { return } else { 2 });",
            "skip_without_docker!();",
            "let x = { if c() { return; } 1 };",
        ],
    );
    let alone = "#[test]\nfn a() { loop { if !up() { break; } assert_eq!(1, 2); } }";
    check("p.rs", "a", &[(Unsure, alone)]);
    // The labels of Java look like its functions.
    let java = |label: &str| {
        format!(
            "class PTest {{ @Test void a() {{ switch (b()) {{ case 0 -> c(); {label} -> {{ \
             return; }} }} assertTrue(d()); }} }}"
        )
    };
    for label in ["case 1", "case 1, 2", "case A, B", "case A a", "default"] {
        check("src/test/PTest.java", "a", &[(Unsure, &java(label))]);
    }
}
