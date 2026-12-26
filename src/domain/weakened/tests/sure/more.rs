//! Cases that each notice one break of the search which no other case notices.

use super::*;

#[test]
fn rare_code_around_a_sure_check_of_javascript() {
    let test = "it('a', () => { expect(1).toBe(1); });";
    let after = |line: &str| format!("{line}\n{test}");
    let inside = |line: &str| format!("test('a', t => {{ {line} expect(1).toBe(1); }});");
    check(
        "p.test.js",
        "a",
        &[
            (Unsure, &format!("(() => {{ {test} }})();")),
            (Unsure, &after("function b(it) {}")),
            (Unsure, &after("const b = (c, it) => {};")),
            (Runs, &after("b(it, 1);")),
            (Runs, &inside("c.t.skip();")),
            (Runs, &inside("b(t, 'skip');")),
            (Unsure, &inside("t['skip']();")),
            (
                Runs,
                "test.each(cards)('a', c => { test.skip(old, 'later'); expect(c).toBe(1); });",
            ),
        ],
    );
    let made = "test.skip(name, () => {});\nb('takes visa');";
    check("p.test.js", "takes visa", &[(Unsure, made)]);
}

#[test]
fn rare_code_around_a_sure_check_of_python() {
    check(
        "test_p.py",
        "test_a",
        &[
            (Unsure, "def test_a():\n  assert b()\n  yield"),
            (
                Unsure,
                "def test_a():\n  if old: b(lambda: pytest.skip('x'))\n  assert b()",
            ),
        ],
    );
}

#[test]
fn rare_code_around_a_sure_check_of_go() {
    let run = |line: &str| {
        format!(
            "package p\nfunc TestB(t *testing.T) {{\n\t{line}\n}}\nfunc testVisa(t *testing.T) \
             {{ t.Error(1) }}"
        )
    };
    check(
        "p_test.go",
        "takes visa",
        &[
            (Runs, &run("t.Run(\"takes visa\", testVisa)")),
            (Unsure, &run("t.Run(\"takes visa\", testVisa(1))")),
            (
                Unsure,
                &run("suite.Run(\"takes visa\", func(t *testing.T) { t.Error(1) })"),
            ),
        ],
    );
}

#[test]
fn rare_code_around_a_sure_check_of_java() {
    check(
        "src/test/PTest.java",
        "a",
        &[(
            Unsure,
            "class PTest { @Test int a() { assertTrue(b()); return 1; } }",
        )],
    );
    check(
        "src/test/PTest.java",
        "takes visa",
        &[
            // No other word of the name is in the file.
            (
                Unsure,
                "class PTest { @TestFactory Object b() { return dynamicTest(\"takes \" + c, d); } }",
            ),
            (
                Unsure,
                "class PTest { @TestFactory Object b() { return stream(of(\"takes visa\"), c); } }",
            ),
            (
                Nothing,
                "class PTest { @Test void b() { assertEquals(c(), \"takes visa\"); } }",
            ),
        ],
    );
}
