//! Markers and tests that seem to have moved, but stand for something else now.

use super::*;

const SKIPPED: WeakKind = WeakKind::TestSkipped;

/// Code of two groups, made with what stands before the test of each.
type Code<'a> = &'a dyn Fn(&str, &str) -> String;

/// The kinds of all findings, and the number of notes.
fn judged(files: &[FilePair]) -> (Vec<WeakKind>, usize) {
    let judged = weakened(files);
    let kinds = judged.weakened.iter().map(|weak| weak.kind).collect();
    (kinds, judged.notes.len())
}

#[test]
fn a_skip_belongs_to_the_test_of_its_own_file() {
    let java = |name: &str, off: &str| {
        format!("class {name} {{\n  @Test {off}\n  void pays() {{ assertTrue({name}.a()); }}\n}}\n")
    };
    let rust =
        |name: &str, off: &str| format!("#[test]\n{off}\nfn works() {{ assert!({name}()); }}\n");
    let script = |name: &str, only: &str| {
        format!("it{only}('works', () => {{ expect({name}()).toBe(1); }});\n")
    };
    let cases = [
        (
            "src/test/{}.java",
            &java as &dyn Fn(&str, &str) -> String,
            "@Disabled",
            SKIPPED,
        ),
        ("src/{}.rs", &rust, "#[ignore]", SKIPPED),
        ("web/{}.test.ts", &script, ".only", WeakKind::OnlySomeTests),
        ("web/{}.test.ts", &script, ".skip", SKIPPED),
    ];
    for (path, code, off, kind) in cases {
        let [a, b] = ["PayTest", "BuyTest"].map(|name| path.replace("{}", name));
        let files = [
            pair(&a, &code("PayTest", off), &code("PayTest", "")),
            pair(&b, &code("BuyTest", ""), &code("BuyTest", off)),
        ];
        assert_eq!(judged(&files).0, [kind], "{path} {off}");
        let file = [renamed(
            &a,
            &b,
            &code("PayTest", off),
            &code("PayTest", off),
        )];
        assert_eq!(judged(&file), (vec![], 0), "{path} {off}");
        // The same code comes with its marker.
        let moved = [
            deleted(&a, &code("PayTest", off)),
            created(&b, &code("PayTest", off)),
        ];
        assert_eq!(judged(&moved), (vec![], 0), "{path} {off}");
        let marked = [
            deleted(&a, &code("PayTest", "")),
            created(&b, &code("PayTest", off)),
        ];
        assert_eq!(judged(&marked).0, [kind], "{path} {off}");
    }
}

#[test]
fn a_skip_belongs_to_the_test_of_its_own_group() {
    let script = |a: &str, b: &str| {
        format!(
            "describe('a', () => {{ it{a}('works', () => {{ expect(a()).toBe(1); }}); }});\n\
             describe('b', () => {{ it{b}('works', () => {{ expect(b()).toBe(1); }}); }});\n"
        )
    };
    let rust = |a: &str, b: &str| {
        format!(
            "mod a {{\n#[test]\n{a}\nfn works() {{ assert!(a()); }}\n}}\n\
             mod b {{\n#[test]\n{b}\nfn works() {{ assert!(b()); }}\n}}\n"
        )
    };
    let java = |a: &str, b: &str| {
        format!(
            "class PayTest {{\n@Nested class A {{ @Test {a} void works() {{ assertTrue(a()); }} }}\n\
             @Nested class B {{ @Test {b} void works() {{ assertTrue(b()); }} }}\n}}\n"
        )
    };
    let python = |a: &str, b: &str| {
        format!(
            "class TestA:\n    {a}\n    def test_works(self):\n        assert a()\n\
             class TestB:\n    {b}\n    def test_works(self):\n        assert b()\n"
        )
    };
    let go = |a: &str, b: &str| {
        format!(
            "package a\nfunc TestA(t *testing.T) {{\n\tt.Run(\"works\", func(t *testing.T) {{ {a}; t.Error(a()) }})\n}}\n\
             func TestB(t *testing.T) {{\n\tt.Run(\"works\", func(t *testing.T) {{ {b}; t.Error(b()) }})\n}}\n"
        )
    };
    let cases: [(&str, Code, &str, &str); 6] = [
        ("a.test.ts", &script, "", ".skip"),
        ("a.test.ts", &script, "", ".only"),
        ("src/a.rs", &rust, "", "#[ignore]"),
        ("src/test/PayTest.java", &java, "", "@Disabled"),
        ("test_a.py", &python, "", "@pytest.mark.skip"),
        ("a_test.go", &go, "x()", "t.Skip()"),
    ];
    for (path, code, on, off) in cases {
        let (was, now) = (code(off, on), code(on, off));
        assert_eq!(kinds(path, &was, &now).len(), 1, "{now}");
        assert_eq!(kinds(path, &now, &was).len(), 1, "{was}");
        assert_eq!(kinds(path, &was, &was), [], "{was}");
    }
    let whole = |a: &str, b: &str| {
        format!(
            "describe('a', () => {{ describe{a}('x', () => {{ it('works', () => {{ a(); }}); }}); }});\n\
             describe('b', () => {{ describe{b}('x', () => {{ it('works', () => {{ b(); }}); }}); }});\n"
        )
    };
    assert_eq!(
        kinds("a.test.ts", &whole(".skip", ""), &whole("", ".skip")),
        [SKIPPED]
    );
}

#[test]
fn a_group_with_another_name_keeps_its_skips() {
    let was = "describe('a', () => { it.skip('works', () => { expect(a()).toBe(1); }); });\n";
    let now = was.replace("'a'", "'all of a'");
    assert_eq!(weakened(&[pair("a.test.ts", was, &now)]), Judged::default());
    let twice = format!("{was}describe('all of a', () => {{ it('buys', () => {{ b(); }}); }});\n");
    let moved = "describe('a', () => { it('sells', () => { c(); }); });\n\
         describe('all of a', () => { it('buys', () => { b(); }); it.skip('works', () => { expect(a()).toBe(1); }); });\n";
    assert_eq!(kinds("a.test.ts", &twice, moved), []);
    let new = moved.replace("a()", "b()");
    assert_eq!(kinds("a.test.ts", &twice, &new), [SKIPPED]);
}

#[test]
fn an_exemption_stays_in_its_file() {
    let cases = [
        ("a.py", "b.py", "try_it()", "try_it()  # noqa: BLE001"),
        (
            "a.rs",
            "b.rs",
            "fn a() {}",
            "#[allow(dead_code)]\nfn a() {}",
        ),
        ("a.ts", "b.ts", "a();", "// @ts-ignore\na();"),
    ];
    for (a, b, on, off) in cases {
        let files = [pair(a, off, on), pair(b, on, off)];
        assert_eq!(judged(&files).0, [WeakKind::LintOff], "{off}");
        assert_eq!(judged(&[renamed(a, b, off, off)]), (vec![], 0), "{off}");
        let below = format!("{}{off}", "\n".repeat(9));
        assert_eq!(judged(&[renamed(a, b, off, &below)]), (vec![], 0), "{off}");
    }
}

#[test]
fn a_test_with_the_same_name_elsewhere_has_to_check_the_same() {
    let test = |name: &str, code: &str| format!("it('{name}', () => {{ {code} }});\n");
    let other = test("pays", "expect(pay()).toBe(1);");
    let was = test(
        "refuses",
        "expect(refuse(1)).toBe(true); expect(log()).toBe(2);",
    );
    let to = |code: &str| {
        judged(&[
            pair("a.test.ts", &format!("{other}{was}"), &other),
            pair("b.test.ts", "", &test("refuses", code)),
        ])
    };
    let both = "expect(refuse(1)).toBe(true); expect(log()).toBe(2);";
    assert_eq!(to(both), (vec![], 0));
    assert_eq!(to(&format!("prepare(); {both}")), (vec![], 0));
    assert_eq!(
        to("expect(refuse(1)).toBe(true); expect(log()).toBe(3);"),
        (vec![], 1)
    );
    assert_eq!(to(&format!("{both} expect(more()).toBe(3);")), (vec![], 1));
    assert_eq!(
        to("expect(1 + 1).toBe(two);"),
        (vec![WeakKind::TestWeaker], 0)
    );
    assert_eq!(to("refuse(1);"), (vec![WeakKind::TestWeaker], 0));

    // Of two with this name, the one that checks the same is it.
    let judged = weakened(&[
        pair("a.test.ts", &format!("{was}{other}"), &other),
        created("b.test.ts", &test("refuses", "expect(ok()).toBe(1);")),
        created("c.test.ts", &test("refuses", &format!("prepare(); {both}"))),
    ]);
    assert_eq!(judged, Judged::default());

    let gone = weakened(&[
        pair("a.test.ts", &was, ""),
        pair(
            "b.test.ts",
            "",
            &test("refuses", "expect(1 + 1).toBe(two);"),
        ),
    ]);
    let [gone] = gone.weakened.as_slice() else {
        panic!("one finding, not {gone:?}")
    };
    assert_eq!((gone.path.as_str(), gone.line), ("a.test.ts", Some(1)));
    assert!(gone.words.contains("\"b.test.ts\""), "{}", gone.words);
    assert!(gone.words.contains("1 instead of 2"), "{}", gone.words);
}

#[test]
fn a_test_without_known_checks_has_to_have_the_same_code_elsewhere() {
    let was = "def test_pays():\n    pay(1)\n    look(2)\n";
    let to = |now: &str| judged(&[deleted("test_a.py", was), created("test_b.py", now)]);
    assert_eq!(to(was), (vec![], 0));
    assert_eq!(
        to("def test_pays():\n    smile(1)\n    look(2)\n"),
        (vec![], 1)
    );
}

#[test]
fn a_second_skip_under_the_same_name_is_found() {
    let script = |a: &str, b: &str| {
        format!(
            "it{a}('works', () => {{ expect(a()).toBe(1); }});\nit{b}('works', () => {{ expect(b()).toBe(1); }});\n"
        )
    };
    let of = |now: &str| kinds("a.test.ts", &script(".skip", ""), now);
    assert_eq!(of(&script(".skip", ".skip")), [SKIPPED]);
    assert_eq!(of(&script("", "")), []);
}
