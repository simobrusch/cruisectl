//! Tests that end before they check anything, from within a block.

use super::*;

/// A path, the head of a test, what it checks, and its end.
const RUST: [&str; 4] = [
    "src/a.rs",
    "#[test]\nfn a() {\n",
    "    assert!(b());\n",
    "}\n",
];
const SCRIPT: [&str; 4] = [
    "a.test.ts",
    "it('a', () => {\n",
    "  expect(b()).toBe(1);\n",
    "});\n",
];
const PYTHON: [&str; 4] = ["test_a.py", "def test_a():\n", "    assert b()\n", ""];
const GO: [&str; 4] = [
    "a_test.go",
    "package a\nfunc TestA(t *testing.T) {\n",
    "\tif b() { t.Error() }\n",
    "}\n",
];
const JAVA: [&str; 4] = [
    "src/test/ATest.java",
    "class ATest {\n@Test void a() {\n",
    "assertTrue(b());\n",
    "}\n}\n",
];

fn with([path, head, checks, end]: [&str; 4], code: &str) -> Vec<WeakKind> {
    let was = format!("{head}{checks}{end}");
    kinds(path, &was, &format!("{head}{code}\n{checks}{end}"))
}

#[test]
fn a_return_in_a_block_that_always_runs_is_found() {
    let cases: [([&str; 4], &[&str]); 5] = [
        (
            RUST,
            &[
                "{ return; }",
                "unsafe { return; }",
                "loop { return; }",
                "{ { return; } }",
                "{ prepare(); return; }",
                "loop { unsafe { return; } }",
                "if true { loop { return; } }",
                "'a: loop { return; }",
                "'a: { return; }",
            ],
        ),
        (
            SCRIPT,
            &[
                "{ return }",
                "try { return } finally {}",
                "try { return } catch {}",
                "try { return } catch (e) { log(e); }",
                "for (;;) { return }",
                "do { return } while (more());",
                "do { return } while (0)",
                "do { return } while (false);",
                "a: { return }",
                "a: for (;;) { return }",
                "a: while (true) { return }",
                "while (true) { return }",
            ],
        ),
        (
            PYTHON,
            &[
                "    try: return\n    finally: pass",
                "    try:\n        return\n    except ValueError:\n        log()",
                "    with a(): return",
                "    with a() as b:\n        prepare()\n        return",
                "    while True:\n        return",
            ],
        ),
        (
            GO,
            &[
                "\t{ return }",
                "\tfor { return }",
                "a:\n\tfor { return }",
                "\tfor {\n\t\tprepare()\n\t\treturn\n\t}",
            ],
        ),
        (
            JAVA,
            &[
                "{ return; }",
                "try { return; } finally { close(); }",
                "synchronized (x) { return; }",
            ],
        ),
    ];
    for (parts, codes) in cases {
        for code in codes {
            assert_eq!(with(parts, code), [WeakKind::TestSkipped], "{code}");
        }
    }
}

#[test]
fn a_return_that_depends_on_something_is_none() {
    let cases: [([&str; 4], &[&str]); 5] = [
        (
            RUST,
            &[
                "loop { if done() { break; } return; }",
                "{ if done() { return; } }",
                "loop { break; return; }",
                "'a: { if done() { break 'a; } return; }",
                "'a: loop { loop { break 'a; } return; }",
                "{ let a = || { return; }; }",
            ],
        ),
        (
            SCRIPT,
            &[
                "try { await b(); return } catch (e) { log(e); }",
                "try { return b() } catch (e) { log(e); }",
                "for (;;) { if (done()) break; return }",
                "for (; more();) { return }",
                "a: { if (done()) break a; return }",
                "a: for (;;) { for (;;) { break a } return }",
                "do { if (done()) break; return } while (0)",
                "do { x() } while (0)",
                "const a = { return: 1 };",
            ],
        ),
        (
            PYTHON,
            &[
                "    try:\n        c()\n        return\n    except ValueError:\n        pass",
                "    try:\n        pass\n    except ValueError:\n        return",
                "    with a() as b:\n        if b: return",
            ],
        ),
        (
            GO,
            &[
                "\tfor {\n\t\tif done() { break }\n\t\treturn\n\t}",
                "\tfor more() { return }",
            ],
        ),
        (JAVA, &["try { c(); return; } catch (E e) {}"]),
    ];
    for (parts, codes) in cases {
        for code in codes {
            assert_eq!(with(parts, code), [], "{code}");
        }
    }
    // Nothing comes after it.
    let was = "def test_a():\n    assert b()\n";
    let now =
        "def test_a():\n    assert b()\n    try:\n        return\n    except E:\n        fail()\n";
    assert_eq!(kinds("test_a.py", was, now), []);
}
