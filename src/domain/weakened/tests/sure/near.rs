//! Code that is nearly something else, so that one look less at it gives another answer.

use super::*;

/// The same code many times.
fn many(code: &str) -> String {
    code.repeat(70)
}

#[test]
fn near_misses_of_go() {
    let test = |code: &str| format!("func TestA(t *testing.T) {{\n{code}\nt.Error(1)\n}}");
    let nested = format!(
        "func TestB(t *testing.T) {{\n{}{}{}\n}}",
        many("t.Run(\"p\", func(t *testing.T) {\n"),
        "t.Run(\"visa\", func(t *testing.T) { t.Error(1) })",
        many("\n})")
    );
    check("p_test.go", "visa", &[(Unsure, &nested)]);
    check(
        "p_test.go",
        "TestA",
        &[(Nothing, "(\"TestA\")"), (Nothing, "Run(\"TestA\")")],
    );
    check(
        "p_test.go",
        "TestA",
        &[
            (
                Runs,
                &format!("// Package p pays.\npackage p\n{}", test("")),
            ),
            (
                Runs,
                &format!("//go:build !windows\n\npackage p\n{}", test("")),
            ),
            (
                Skipped,
                &format!(
                    "//go:build !(windows || !ignore) && ignore\n\npackage p\n{}",
                    test("")
                ),
            ),
            (
                Unsure,
                &format!("//go:build {}\n\npackage p\n{}", "!".repeat(65), test("")),
            ),
            (
                Skipped,
                &test("if old {\nt.Skip()\n}\nif true {\nt.Skip()\n}"),
            ),
            (Unsure, &test("if old {\nt.Skip()\n}\nlater(t.Skip)")),
            (Unsure, &test(&many("if old {\nt.Skip()\n}\n"))),
            (
                Runs,
                &test("if old {\nt.Skip()\n}\nif older {\nt.Skip()\n}"),
            ),
            (Unsure, &test("if old {\nb()\n}\n{\nt.Skip()\n}")),
            (
                Unsure,
                &test(&format!("{}t.Skip(){}", many("func() {\n"), many("\n}()"))),
            ),
        ],
    );
    let after = |code: &str| {
        format!(
            "func TestB(t *testing.T) {{\n{code}\nt.Run(\"visa\", func(t *testing.T) {{ t.Error(1) }})\n}}"
        )
    };
    check(
        "p_test.go",
        "visa",
        &[
            (Unsure, &after("if old {\nassert.Equal(t, 1, 2)\nreturn\n}")),
            (Runs, &after("if old {\nassert.Equal(t, 1, 2)\n}")),
            (Runs, &after("if old {\nt.Skip()\nreturn\n}")),
            (
                Runs,
                &after(&format!("b := func() {{ {}{} }}", many("{ "), many("}"))),
            ),
            (
                Runs,
                &after("b := func() bool { if old { return true }; return false }"),
            ),
        ],
    );
}

#[test]
fn near_misses_of_java() {
    let test =
        |code: &str| format!("class PTest {{ @Test void a() {{ {code} assertTrue(b()); }} }}");
    check(
        "src/test/PTest.java",
        "a",
        &[
            (
                Runs,
                "@DataJpaTest\n@EnableAsync\nclass PTest { @Test void a() { assertTrue(b()); } }",
            ),
            // It can carry any other annotation, also one that leaves the class out.
            (
                Unsure,
                "@SlowTest\nclass PTest { @Test void a() { assertTrue(b()); } }",
            ),
            (
                Nothing,
                "class PTest { @Autowired Card a; @Test void b() { c(a); } }",
            ),
            (
                Skipped,
                &test("assumeTrue(b()); if (true) { Assumptions.abort(); }"),
            ),
            (Runs, &test("assumeTrue(b()); assumeFalse(c());")),
            (Unsure, &test(&many("assumeTrue(b()); "))),
        ],
    );
    let two = |outer: &str, inner: &str| {
        format!(
            "class PTest {outer}{{ static class In {inner}{{ public void testA() {{ assertTrue(b()); }} }} }}"
        )
    };
    check(
        "src/test/PTest.java",
        "testA",
        &[
            (Nothing, &two("extends TestCase ", "")),
            (Unsure, &two("", "extends TestCase ")),
        ],
    );
}

#[test]
fn near_misses_of_python() {
    let deep = |head: &str, code: &str| {
        let lines = (0..70).map(|depth| format!("{}{head}\n", " ".repeat(depth)));
        format!("{}{}{code}\n", lines.collect::<String>(), " ".repeat(70))
    };
    let test = "def test_a():\n  assert b()\n";
    let skip = "pytest.skip('x', allow_module_level=True)";
    let choices = format!(
        "def test_a():\n  if b(): pass\n{}  else: pytest.skip('x')\n  assert b()",
        many("  elif c(): pass\n")
    );
    check(
        "test_p.py",
        "test_a",
        &[
            (Runs, &format!("{test}import helpers.test_a\n")),
            (Unsure, &format!("{test}from helpers import test_a\n")),
            (Unsure, &format!("{}{test}", many("@pytest.mark.slow\n"))),
            (Runs, &format!("{}{test}", "@pytest.mark.slow\n".repeat(20))),
            (
                Unsure,
                &format!("pytestmark = [{}]\n{test}", many("pytest.mark.slow, ")),
            ),
            (Unsure, &format!("{}{test}", deep("if b():", skip))),
            (Runs, &format!("if b():\n  {skip}\n{test}")),
            (Unsure, &choices),
            (
                Skipped,
                "def test_a():\n  if b(): pytest.skip('x')\n  if True: pytest.skip('y')\n  assert c()",
            ),
            (
                Unsure,
                "def test_a():\n  if b(): pytest.skip('x')\n  c(pytest.skip)\n  assert d()",
            ),
            (
                Unsure,
                &format!(
                    "def test_a():\n{}  assert c()",
                    many("  if b(): pytest.skip('x')\n")
                ),
            ),
            (
                Runs,
                "def test_a():\n  try: b()\n  except E: pytest.skip('x')\n  assert c()",
            ),
            (
                Unsure,
                "def test_a():\n  while b():\n    try: c()\n    except E: pytest.skip('x')\n  assert d()",
            ),
            (
                Unsure,
                &format!("@fast if old else pytest.mark.skip\n{test}"),
            ),
            (
                Runs,
                "if not typing.TYPE_CHECKING:\n  def test_a():\n    assert b()",
            ),
            (
                Runs,
                "if not TYPE_CHECKING:\n  def test_a():\n    assert b()",
            ),
            (
                Unsure,
                &format!("for x in [1]:\n  pytestmark = pytest.mark.skip\n{test}"),
            ),
            (
                Unsure,
                &format!("later = pytest.mark.slow\nlater = pytest.mark.skip\n@later\n{test}"),
            ),
            (
                Skipped,
                &format!("later = pytest.mark.skip\n@later\n{test}"),
            ),
            (Unsure, &format!("pytestmark.skip\n{test}")),
            (Unsure, &format!("pytestmark += [pytest.mark.skip]\n{test}")),
        ],
    );
    let made = |name: &str| format!("@cards.expand([1])\ndef {name}(x):\n  assert x");
    check("test_p.py", "pays_0", &[(Nothing, &made("pays"))]);
    check("test_p.py", "test_pays_0", &[(Unsure, &made("test_pays"))]);
}

#[test]
fn near_misses_of_rust() {
    check(
        "p.rs",
        "a",
        &[
            (
                Runs,
                "#![recursion_limit = \"256\"]\n#[test] fn a() { assert!(b()); }",
            ),
            (Unsure, "#[test] fn a();"),
            (
                Unsure,
                "#[cfg_attr(sees(b), ignore)]\n#[test] fn a() { assert!(b()); }",
            ),
        ],
    );
}

#[test]
fn near_misses_of_the_calls_of_javascript() {
    let groups = |count: usize| {
        let test = "it('a', () => { expect(b()).toBe(1); });";
        format!("{}{test}", "describe('a', () => {});\n".repeat(count))
    };
    check(
        "p.test.js",
        "a",
        &[
            (Runs, &groups(60)),
            (Unsure, &groups(64)),
            (Nothing, "b();\n('a', pays);"),
            (Nothing, "{}'b'('a', () => { c(); });"),
            (Nothing, "it('b', ({ name = 'a' }) => { c(); });"),
            (
                Unsure,
                "(function () { it('a', () => { expect(b()).toBe(1); }); })();",
            ),
            (Unsure, "it('a', { timeout: 1 });"),
            (
                Runs,
                "b(cards, []);\nit.each(cards)('a', () => { expect(b()).toBe(1); });",
            ),
            (
                Unsure,
                "import { bench as it } from 'vitest';\nit('a', () => { expect(b()).toBe(1); });",
            ),
            (
                Runs,
                "import { it as check } from 'vitest';\nit('a', () => { expect(b()).toBe(1); });",
            ),
            (Nothing, "for (const c of []) { it('a', () => { b(); }); }"),
            (Nothing, "for (; false;) { it('a', () => { b(); }); }"),
            (Nothing, "it(a, );"),
            (
                Unsure,
                "(() => { it('a', () => { expect(b()).toBe(1); }); })();",
            ),
            (Unsure, "it(('a', () => { expect(b()).toBe(1); }));"),
            (
                Unsure,
                &format!(
                    "{}it('a', () => {{ expect(b()).toBe(1); }});",
                    many("true && ")
                ),
            ),
            (Runs, "true && it('a', () => { expect(b()).toBe(1); });"),
        ],
    );
    check(
        "p.test.ts",
        "a",
        &[
            (Runs, "it<Card>('a', () => { expect(b()).toBe(1); });"),
            (
                Runs,
                "it<(card: Card) => void>('a', () => { expect(b()).toBe(1); });",
            ),
            (Skipped, "it.skip.each<Card>([1])('a', () => { b(); });"),
            (Nothing, "it<Card; ('a', () => { b(); });"),
            (
                Runs,
                "it.each<Map<Card, Pay>>([1])('a', () => { expect(b()).toBe(1); });",
            ),
            (
                Runs,
                "it.each<{ card: string }>([1])('a', () => { expect(b()).toBe(1); });",
            ),
        ],
    );
    let nested = format!(
        "{}it('a', () => {{ expect(b()).toBe(1); }});{}",
        many("describe('b', () => { "),
        many(" });")
    );
    check("p.test.js", "a", &[(Unsure, &nested)]);
    check(
        "p.test.js",
        "takesVisa",
        &[
            (Unsure, "Deno.test(function takesVisa() { b(); });"),
            (
                Unsure,
                "Deno.test({ only: false }, function takesVisa() { b(); });",
            ),
            (Nothing, "Deno.test(async takesVisa => { b(takesVisa); });"),
            (Nothing, "it('pays', function takesVisa() { b(); });"),
        ],
    );
}

#[test]
fn near_misses_of_the_names_of_javascript() {
    check(
        "p.test.js",
        "takes visa",
        &[
            (Nothing, "it.each(['visa'])('takes', () => { b(); });"),
            (
                Unsure,
                "it.each(['visa'])('takes %s', () => { expect(b()).toBe(1); });",
            ),
            (
                Unsure,
                "it.each(['visa'])('takes %s' + end, () => { expect(b()).toBe(1); });",
            ),
            (Nothing, "it('takes {card}', () => { b(); });"),
        ],
    );
    check(
        "p.test.js",
        "a",
        &[
            (
                Runs,
                "const check = it;\ncheck('a', () => { expect(b()).toBe(1); });\nit.each(cards)('%s', () => {});",
            ),
            (Unsure, "b('a');\nit.each(cards)('%s', () => {});"),
        ],
    );
}

#[test]
fn near_misses_of_the_skips_of_javascript() {
    let test = |code: &str| format!("it('a', t => {{ {code} expect(b()).toBe(1); }});");
    check(
        "p.test.js",
        "a",
        &[
            (
                Skipped,
                &test("if (old) { t.skip(); } if (true) { t.skip(); }"),
            ),
            (
                Runs,
                &test("if (old) { t.skip(); } if (older) { t.skip(); }"),
            ),
            (Unsure, &test("if (old) { t.skip(); } later(t.skip);")),
            (Unsure, &test(&many("if (old) { t.skip(); } "))),
            (Unsure, &test(&format!("{}t.skip();", many("true && ")))),
            (Runs, &test("t.diagnostic('x'); c(t.name);")),
            (
                Runs,
                &test("if (true) {} else if (old) {} else { t.skip(); }"),
            ),
            (
                Runs,
                &test("test.skip(({ browserName }) => browserName === 'x', 'later');"),
            ),
            (
                Runs,
                "test.skip(({ browserName }) => browserName === 'x', 'later');\ntest('a', () => { expect(b()).toBe(1); });",
            ),
        ],
    );
}
