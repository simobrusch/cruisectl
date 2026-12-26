//! Forms that are rare, and that a proof must not get wrong all the same.

use super::*;

const A: &str = "a";
const PAYS: &str = "takes visa";

/// Nobody writes a hundred blocks in each other, so nobody has to follow them.
#[test]
fn code_that_lies_too_deep_is_a_doubt() {
    let deep = |open: &str, close: &str, code: &str| {
        format!("{}{code}{}", open.repeat(99), close.repeat(99))
    };
    let script = "it('a', () => { expect(b()).toBe(1); });";
    let skip = |code: &str| format!("test('a', t => {{ {code} b(); }});");
    let go = |code: &str| format!("func TestA(t *testing.T) {{ {code} }}");
    let java = "@Nested class PTest { @Test void a() { assertTrue(b()); } }";
    let python: String = (0..99)
        .map(|depth| format!("{}if old:\n", " ".repeat(depth)))
        .collect();
    let decorators = "#[cfg_attr(unix, ".repeat(99);
    let cases = [
        ("p.test.js", A, deep("if (old) { ", "}", script)),
        (
            "p.test.js",
            A,
            deep("describe('b', () => { ", "});", script),
        ),
        ("p.test.js", A, skip(&deep("if (old) { ", "}", "t.skip();"))),
        (
            "p_test.go",
            "TestA",
            go(&deep("if old { ", "}", "t.Skip()")),
        ),
        (
            "p_test.go",
            A,
            go(&deep(
                "t.Run(\"b\", func(t *testing.T) { ",
                "})",
                "t.Run(\"a\", func(t *testing.T) { t.Error(b()) })",
            )),
        ),
        (
            "src/test/PTest.java",
            A,
            deep("@Nested class B { ", "}", java),
        ),
        (
            "test_p.py",
            "test_a",
            format!("{python}{}def test_a():\n{0}  b()", " ".repeat(99)),
        ),
        (
            "p.rs",
            A,
            deep("mod b { ", "}", "#[test] fn a() { assert!(b()); }"),
        ),
        (
            "p.rs",
            A,
            format!(
                "#[cfg({})]\n#[test]\nfn a() {{ assert!(b()); }}",
                deep("all(", ")", "unix")
            ),
        ),
        (
            "p.rs",
            A,
            format!(
                "{}ignore{}]\n#[test]\nfn a() {{ assert!(b()); }}",
                decorators
                    .replacen("#[", "\u{0}", 1)
                    .replace("#[", "")
                    .replace('\u{0}', "#["),
                ")".repeat(99)
            ),
        ),
        (
            "p_test.go",
            "TestA",
            format!(
                "//go:build {}\n\npackage p\n{}",
                deep("(", ")", "linux"),
                go("b()")
            ),
        ),
    ];
    for (path, name, source) in cases {
        check(path, name, &[(Unsure, &source)]);
    }
}

#[test]
fn odd_code_of_go() {
    let body = |code: &str| format!("func TestB(t *testing.T) {{\n{code}\n}}");
    for (expected, code) in [
        (
            Unsure,
            "t.Run(\"takes visa\"+card, func(t *testing.T) { t.Error(b()) })",
        ),
        (Nothing, "pay.Check(\"takes visa\", card)"),
        (Nothing, "Run(\"takes visa\", card)"),
        (Nothing, "b(1, \"takes visa\", card)"),
    ] {
        check("p_test.go", PAYS, &[(expected, &body(code))]);
    }
    let test = "func TestA(t *testing.T) { t.Error(b()) }";
    let main = |code: &str| format!("func TestMain(m *testing.M) {{ {code} }}\n{test}");
    check(
        "p_test.go",
        "TestA",
        &[
            (
                Unsure,
                "func TestA(t *testing.T) { switch c { case 1: t.Skip() }; t.Error(1) }",
            ),
            (
                Unsure,
                "func TestA(t *testing.T) { defer func() { t.Skip() }; t.Error(1) }",
            ),
            (
                Unsure,
                "//go:build linux-arm\n\npackage p\nfunc TestA(t *testing.T) { t.Error(b()) }",
            ),
            (
                Unsure,
                &main("if old { b(); os.Exit(0) }; os.Exit(m.Run())"),
            ),
            (Skipped, &main("if old { os.Exit(0) }; os.Exit(m.Run())")),
            (Skipped, &main("m.Run(); os.Exit(0)")),
        ],
    );
}

#[test]
fn odd_code_of_java() {
    check(
        "src/test/PTest.java",
        A,
        &[
            (Unsure, "class PTest { @Test abstract void a(); }"),
            (
                Unsure,
                "class PTest { @TestTemplate void a() { assertTrue(b()); } }",
            ),
            (
                Runs,
                "@SpringBootTest class PTest { @Test void a() { assertTrue(b()); } }",
            ),
            (
                Unsure,
                "class PTest { @SpringBootTest @Test void a() { assertTrue(b()); } }",
            ),
            (
                Nothing,
                "class PTest { class Inner { @Test void a() { assertTrue(b()); } } }",
            ),
            (
                Unsure,
                "class PTest { @Test void a() { switch (c) { case 1: assumeTrue(false); } assertTrue(b()); } }",
            ),
            (
                Unsure,
                "class PTest { Object b() { return dynamicTest(\"a\", c); } }",
            ),
            (
                Nothing,
                "class PTest { Object b() { return pay(\"a\", c); } }",
            ),
        ],
    );
}

#[test]
fn odd_code_of_python() {
    let test = "def test_a():\n  assert b()";
    let body = |code: &str| format!("def test_a():\n  {code}\n  assert b()");
    for (expected, source) in [
        (
            Unsure,
            format!("test_a = make_test()\n{}", test.replace("_a", "_b")),
        ),
        (
            Unsure,
            "for x in y:\n  pass\nelse:\n  def test_a():\n    assert b()".into(),
        ),
        (
            Runs,
            format!("if old:\n  pytestmark = pytest.mark.skip\n{test}"),
        ),
        (Unsure, format!("__test__ = not later\n{test}")),
        (Unsure, format!("@pytest.mark.skipif(reason='x')\n{test}")),
        (Unsure, format!("@unittest.skipUnless()\n{test}")),
        (Unsure, format!("@(pytest.mark.skip)\n{test}")),
        (Runs, body("try: c()\n  except E: pytest.skip('x')")),
        (Unsure, body("for x in y: pytest.skip('x')")),
        (Skipped, body("x = 1; pytest.skip('x')")),
        (Unsure, body("x = c or pytest.skip('x')")),
        (Runs, body("if old: x = 1; pytest.skip('x')")),
    ] {
        check("test_p.py", "test_a", &[(expected, &source)]);
    }
    let made = |decorator: &str| format!("@{decorator}\ndef test_a(x):\n  assert x == 'visa'");
    check(
        "test_p.py",
        "test_a_0_visa",
        &[
            (Unsure, &made("parameterized.expand(['visa'])")),
            (Nothing, &made("pytest.mark.parametrize('x', ['visa'])")),
        ],
    );
}

#[test]
fn odd_code_of_rust() {
    let test = "#[test]\nfn a() { assert!(b()); }";
    for (expected, before) in [
        (Unsure, "#[cfg_attr()]"),
        (Unsure, "#[cfg(unix = 1, 2)]"),
        (Runs, "#[cfg_attr(unix, ignore)]"),
        (Unsure, "#[cfg_attr(unix, later)]"),
    ] {
        check("p.rs", A, &[(expected, &format!("{before}\n{test}"))]);
    }
    let foreign = "#[test]\npub extern \"C\" fn a() { assert!(b()); }";
    check("p.rs", A, &[(Runs, foreign)]);
}

#[test]
fn odd_code_of_javascript() {
    let many = "test.skip(old);\n".repeat(99);
    let test = "test('a', () => { expect(b()).toBe(1); });";
    for (expected, source) in [
        (Unsure, format!("{many}{test}")),
        (
            Unsure,
            format!("for (const c of cards) test.skip();\n{test}"),
        ),
        (Runs, format!("function c() {{\n  return;\n}}\n{test}")),
        (Unsure, format!("if (old) c();\nelse {test}")),
        (Unsure, format!("(function () {{ {test} }})();")),
        (
            Unsure,
            "it('a', { foo: 1 }, () => { expect(b()).toBe(1); });".into(),
        ),
        (
            Unsure,
            "it('a', { ...off }, () => { expect(b()).toBe(1); });".into(),
        ),
        (
            Unsure,
            "it.each([one])('a', x => { x.skip(); expect(b()).toBe(1); });".into(),
        ),
        (
            Runs,
            "const none = [1];\nit.each(none)('a', () => { expect(b()).toBe(1); });".into(),
        ),
        (
            Runs,
            "const other = [];\nit.each(cards)('a', () => { expect(b()).toBe(1); });".into(),
        ),
        (
            Runs,
            "test('a', t => { q['skip'](); expect(b()).toBe(1); });".into(),
        ),
        (
            Runs,
            "test('a', t => { expect(t['title']).toBe(1); });".into(),
        ),
        (
            Runs,
            "test('a', t => { const { skip } = q; expect(skip).toBe(1); });".into(),
        ),
    ] {
        check("p.test.js", A, &[(expected, &source)]);
    }
    let inner = "test('a', t => { scenario('b', t => { t.skip(); }); expect(b()).toBe(1); });";
    check(
        "p.test.js",
        A,
        &[(Runs, inner), (Nothing, "pay(b, function a() { c(); });")],
    );
    check(
        "p.test.js",
        PAYS,
        &[
            (Nothing, "check({ card: 'takes visa' }, () => { b(); });"),
            (Nothing, "check(1, 'takes visa', () => { b(); });"),
            (Nothing, "Deno.test({ card: 'takes visa', fn() { b(); } });"),
            (
                Nothing,
                "Deno.test({ name: c + 'takes visa', fn() { b(); } });",
            ),
            (
                Nothing,
                "it('visa takes', () => { b(); });\nit(`${c}`, () => { b(); });",
            ),
            (
                Nothing,
                "scenario('visa takes', () => { b(); });\nit(`${c}`, () => { b(); });",
            ),
            (Nothing, "test('b', () => { pay('takes visa', 1); });"),
        ],
    );
}
