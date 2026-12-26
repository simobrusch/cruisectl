//! Tests that can end well before they check anything, or although a check failed. The
//! runs show nothing of it.

use super::*;

/// The same in the code of a test.
pub(super) fn in_test(
    path: &str,
    name: &str,
    (before, behind): (&str, &str),
    cases: &[(Say, &str)],
) {
    let sources: Vec<_> = cases
        .iter()
        .map(|(said, code)| (*said, format!("{before}{code}{behind}")))
        .collect();
    let sources: Vec<_> = sources
        .iter()
        .map(|(said, source)| (*said, source.as_str()))
        .collect();
    check(path, name, &sources);
}

pub(super) fn rust(cases: &[(Say, &str)]) {
    in_test("tests/a.rs", "a", ("#[test]\nfn a() {\n", "\n}"), cases);
}

pub(super) fn go(cases: &[(Say, &str)]) {
    let around = ("package p\nfunc TestA(t *testing.T) {\n", "\n}");
    in_test("p_test.go", "TestA", around, cases);
}

pub(super) fn script(cases: &[(Say, &str)]) {
    in_test(
        "a.test.js",
        "a",
        ("it('a', async () => {\n", "\n});"),
        cases,
    );
}

pub(super) fn python(cases: &[(Say, &str)]) {
    in_test("test_a.py", "test_a", ("def test_a():\n", "\n"), cases);
}

pub(super) fn java(cases: &[(Say, &str)]) {
    let around = ("class ATest {\n @Test\n void a() {\n", "\n }\n}");
    in_test("ATest.java", "a", around, cases);
}

#[test]
fn a_return_before_the_check_is_a_doubt_in_rust() {
    rust(&[
        (
            Unsure,
            "for x in a() { for y in x { if y { return; } } }\nassert_eq!(1, 2);",
        ),
        (
            Unsure,
            "loop { if a() { return; } assert!(b()); if c() { break; } }\nassert!(d());",
        ),
        (
            Unsure,
            "loop { for x in a() { if x { return; } assert!(b()); } panic!(\"c\"); }\nassert!(d());",
        ),
        (Unsure, "if !has_docker() { return; }\nassert_eq!(1, 2);"),
        (Unsure, "if !has_docker() { return }\nassert_eq!(1, 2);"),
        (
            Unsure,
            "let Some(x) = docker() else { return };\nassert_eq!(x, 2);",
        ),
        (
            Unsure,
            "let Some(x) = docker() else {\n eprintln!(\"no\");\n return;\n};\nassert_eq!(x, 2);",
        ),
        (
            Unsure,
            "let x = match docker() { Some(x) => x, None => return };\nassert_eq!(x, 2);",
        ),
        (
            Unsure,
            "match docker() { Some(x) => {} None => { return; } }\nassert_eq!(1, 2);",
        ),
        (Unsure, "if a() { if b() { return; } }\nassert_eq!(1, 2);"),
        (
            Unsure,
            "if a() {} else if b() { return; }\nassert_eq!(1, 2);",
        ),
        (Unsure, "{ if b() { return; } }\nassert_eq!(1, 2);"),
        (
            Unsure,
            "for x in all() { if x { return; } }\nassert_eq!(1, 2);",
        ),
        (
            Unsure,
            "let x = docker().unwrap_or_else(|| 1) + if a { return } else { 2 };\nassert_eq!(x, 2);",
        ),
        (
            Unsure,
            "assert!(ready());\nif !has_docker() { return; }\nassert_eq!(1, 2);",
        ),
        (Unsure, "if !has_docker() { return; }\nrun_all();"),
        (
            Unsure,
            "if !has_docker() { std::process::exit(0); }\nassert_eq!(1, 2);",
        ),
        (Unsure, "if !has_docker() { exit(0) }\nassert_eq!(1, 2);"),
        (
            Unsure,
            "if !has_docker() { return Ok(()); }\nassert_eq!(1, 2);\nOk(())",
        ),
        (Unsure, "for x in all() { if x { return; } assert!(x); }"),
        (
            Unsure,
            "rt.block_on(async {\n if !docker().await { return; }\n assert!(false);\n});",
        ),
        (Unsure, "skip_without_docker!();\nassert_eq!(1, 2);"),
    ]);
    // Nobody looks deeper than that.
    let deep = |code: &str| format!("{}{code}{}", "{ ".repeat(70), "}".repeat(70));
    rust(&[
        (Unsure, &deep("if a() { return; } assert!(b());")),
        (Unsure, &deep("")),
        (Unsure, &format!("b{}1{};", "(".repeat(70), ")".repeat(70))),
        (
            Runs,
            &format!("b{}1{};\nassert!(c());", "(".repeat(30), ")".repeat(30)),
        ),
    ]);
    // A macro of this file with a return in it.
    check(
        "tests/a.rs",
        "a",
        &[
            (
                Unsure,
                "macro_rules! docker { () => { if !has() { return; } } }\n#[test]\nfn a() { \
                 docker!(); assert_eq!(1, 2); }",
            ),
            (
                Runs,
                "macro_rules! docker { () => { has(); } }\n#[test]\nfn a() { docker!(); \
                 assert_eq!(1, 2); }",
            ),
            // Without a panic it fails.
            (
                Runs,
                "#[test]\n#[should_panic]\nfn a() { if b() { return; } c(); }",
            ),
        ],
    );
}

#[test]
fn only_a_return_of_the_test_itself_counts_in_rust() {
    rust(&[
        // It would fail in time, but the rule is too small to know that.
        (
            Unsure,
            "for _ in 0..9 { if pay() { return; } }\npanic!(\"late\");",
        ),
        (
            Unsure,
            "for _ in 0..9 {\n if pay() { return; }\n sleep(1);\n}\nlog();\npanic!(\"late\");",
        ),
        (Unsure, "loop { if pay() { return; } sleep(1); }"),
        (Runs, "assert!(a());\nif b() { return; }"),
        (Unsure, "if b() { assert!(c()); return; }\nassert!(a());"),
        (Runs, "if b() { panic!(\"b\"); }\nassert!(a());"),
        (
            Unsure,
            "if b() { return Err(\"b\".into()); }\nassert!(a());\nOk(())",
        ),
        (
            Runs,
            "let Some(x) = b() else { panic!(\"b\") };\nassert!(x);",
        ),
        (
            Runs,
            "let all = b().filter(|x| { if x.old { return false; } x.new });\nassert_eq!(all.count(), 1);",
        ),
        (
            Unsure,
            "let all = b().filter(|x| -> bool { return x.old });\nassert_eq!(all.count(), 1);",
        ),
        (Unsure, "let all = b(|| return 1);\nassert_eq!(all, 1);"),
        (
            Runs,
            "let all = b(|| { return 1; }, move |x, y| { return 2; });\nassert_eq!(all, 1);",
        ),
        (
            Runs,
            "let all = async { return 1; };\nassert_eq!(all.await, 1);",
        ),
        (
            Runs,
            "let all = async move { return 1; };\nassert_eq!(all.await, 1);",
        ),
        (
            Runs,
            "fn b(x: u8) -> u8 { if x > 1 { return 1; } 2 }\nassert_eq!(b(1), 1);",
        ),
        (
            Unsure,
            "struct B;\nimpl B { fn b(x: u8) -> u8 { return 1; } }\nassert_eq!(B::b(1), 1);",
        ),
        (Runs, "assert!(b());"),
        // Nothing that is known as a check.
        (Unsure, "b();"),
        (Unsure, ""),
    ]);
}

#[test]
fn a_return_before_the_check_is_a_doubt_in_go() {
    go(&[
        (Unsure, "if testing.Short() { return }\nt.Fatal(1)"),
        (Unsure, "if testing.Short() {\n\treturn\n}\nt.Fatal(1)"),
        (
            Unsure,
            "x, err := docker()\nif err != nil {\n\treturn\n}\nif x != 1 {\n\tt.Fatal(1)\n}",
        ),
        (Unsure, "switch x() {\ncase 1:\n\treturn\n}\nt.Fatal(1)"),
        (Unsure, "if testing.Short() { os.Exit(0) }\nt.Fatal(1)"),
        (
            Unsure,
            "if testing.Short() { runtime.Goexit() }\nt.Fatal(1)",
        ),
        (
            Unsure,
            "t.Run(\"b\", func(t *testing.T) {\n\tif testing.Short() { return }\n\tt.Fatal(1)\n})",
        ),
        (
            Runs,
            "if x() != 1 {\n\tt.Errorf(\"no\")\n\treturn\n}\nif y() != 1 {\n\tt.Fatal(1)\n}",
        ),
        (
            Runs,
            "if short() {\n\tt.Log(1)\n\tt.Skip()\n\treturn\n}\nt.Fatal(1)",
        ),
        (
            Unsure,
            "for i := 0; i < 9; i++ {\n\tif x() {\n\t\treturn\n\t}\n}\nt.Fatal(\"late\")",
        ),
        (
            Runs,
            "f := func() int { if a { return 1 }; return 2 }\nif f() != 1 {\n\tt.Fatal(1)\n}",
        ),
        (
            Runs,
            "f := func() (int, error) {\n\tif a {\n\t\treturn 1, nil\n\t}\n\treturn 2, nil\n}\nif f() != 1 {\n\tt.Fatal(1)\n}",
        ),
        (
            Runs,
            "s := server(func(w W, r *R) {\n\tif r.old { return }\n\tw.Write(1)\n})\nif s.get() != 1 {\n\tt.Fatal(1)\n}",
        ),
        (
            Unsure,
            "select {\ncase <-done:\ncase <-time.After(1):\n\tt.Fatal(\"late\")\n}",
        ),
    ]);
    let part = |code: &str| {
        format!(
            "func TestB(t *testing.T) {{\n{code}\nt.Run(\"visa\", func(t *testing.T) {{ t.Fatal(1) }})\n}}"
        )
    };
    check(
        "p_test.go",
        "visa",
        &[
            (Unsure, &part("if testing.Short() { return }")),
            (Unsure, &part("if testing.Short() {\n\tif b { return }\n}")),
            (
                Unsure,
                &part("for _, c := range cards {\n\tif c.old { return }\n}"),
            ),
            (Runs, &part("if err != nil {\n\tt.Fatal(err)\n}")),
            (Runs, &part("if err != nil {\n\tt.Error(err)\n\treturn\n}")),
            (Runs, &part("b(func() { return })")),
            (
                Unsure,
                &part(&format!("{} return {}", "{ ".repeat(70), "}".repeat(70))),
            ),
        ],
    );
    for jump in ["return", "continue", "break"] {
        let in_loop = format!(
            "func TestB(t *testing.T) {{\nfor _, c := range cards {{\nif c.old {{ {jump} }}\n\
             t.Run(\"visa\", func(t *testing.T) {{ t.Fatal(1) }})\n}}\n}}"
        );
        check("p_test.go", "visa", &[(Unsure, &in_loop)]);
    }
    // What stands behind the part changes nothing for it.
    let behind = "func TestB(t *testing.T) {\nt.Run(\"visa\", func(t *testing.T) { t.Fatal(1) })\n\
                  if testing.Short() { return }\nb()\n}";
    check("p_test.go", "visa", &[(Runs, behind)]);
}

#[test]
fn a_return_before_the_check_is_a_doubt_in_javascript() {
    script(&[
        (
            Unsure,
            "if (!process.env.DOCKER) return;\nexpect(1).toBe(2);",
        ),
        (Unsure, "if (!process.env.DOCKER) return\nexpect(1).toBe(2)"),
        (
            Unsure,
            "if (!process.env.DOCKER) { return; }\nexpect(1).toBe(2);",
        ),
        (Unsure, "if (a) b(); else return;\nexpect(1).toBe(2);"),
        (
            Unsure,
            "if (a) {\n b();\n} else {\n return;\n}\nexpect(1).toBe(2);",
        ),
        (
            Unsure,
            "try { await b(); } catch { return; }\nexpect(1).toBe(2);",
        ),
        (
            Unsure,
            "switch (a) {\n case 1: return;\n}\nexpect(1).toBe(2);",
        ),
        (Unsure, "if (a) process.exit(0);\nexpect(1).toBe(2);"),
        (Unsure, "if (a) return done();\nexpect(1).toBe(2);"),
        (
            Unsure,
            "all.forEach(x => { if (x.old) return; expect(x).toBe(2); });",
        ),
        (
            Unsure,
            "await act(async () => { if (a) return; expect(1).toBe(2); });",
        ),
        (Runs, "if (a) throw new Error('a');\nexpect(1).toBe(2);"),
        (
            Runs,
            "const b = all.map(x => { if (x.old) return 1; return 2; });\nexpect(b).toBe(2);",
        ),
        (
            Runs,
            "const b = all.map(function (x) { if (x.old) return 1; return 2; });\nexpect(b).toBe(2);",
        ),
        (
            Runs,
            "const b = { c() { if (d) return 1; return 2; } };\nexpect(b.c()).toBe(2);",
        ),
        (
            Runs,
            "class B { c() { if (d) { return 1; } return 2; } }\nexpect(new B().c()).toBe(2);",
        ),
        (
            Runs,
            "function b() { if (d) return 1; return 2; }\nexpect(b()).toBe(2);",
        ),
        (
            Unsure,
            "if (a) { expect(1).toBe(2); return; }\nexpect(1).toBe(3);",
        ),
        (
            Unsure,
            "expect.assertions(1);\nif (a) return;\nexpect(1).toBe(2);",
        ),
        (
            Unsure,
            "expect.hasAssertions();\nif (a) { expect(1).toBe(2); }",
        ),
        (Runs, "return expect(b()).resolves.toBe(2);"),
    ]);
}

#[test]
fn a_return_before_the_check_is_a_doubt_in_python() {
    python(&[
        (Unsure, "    if not docker(): return\n    assert 1 == 2"),
        (
            Unsure,
            "    if not docker():\n        return\n    assert 1 == 2",
        ),
        (
            Unsure,
            "    with b():\n        if not docker():\n            return\n        assert 1 == 2",
        ),
        (
            Unsure,
            "    if a:\n        b()\n    elif not docker():\n        return\n    assert 1 == 2",
        ),
        (
            Unsure,
            "    if a:\n        b()\n    else:\n        return\n    assert 1 == 2",
        ),
        (
            Unsure,
            "    try:\n        b()\n    except OSError:\n        return\n    assert 1 == 2",
        ),
        (Unsure, "    if a:\n        sys.exit(0)\n    assert 1 == 2"),
        (Unsure, "    if a:\n        os._exit(0)\n    assert 1 == 2"),
        (
            Unsure,
            "    match a:\n        case 1:\n            return\n    assert 1 == 2",
        ),
        (
            Unsure,
            "    for a in b:\n        if a: return\n    assert 1 == 2",
        ),
        (Runs, "    if a: raise ValueError(1)\n    assert 1 == 2"),
        (
            Runs,
            "    def b():\n        if a:\n            return 1\n        return 2\n    assert b() == 2",
        ),
        (
            Runs,
            "    class B:\n        def b(self):\n            if a:\n                return 1\n            return 2\n    assert B().b() == 2",
        ),
        (
            Unsure,
            "    for _ in range(9):\n        if pay():\n            return\n    pytest.fail('late')",
        ),
        (
            Unsure,
            "    while True:\n        if pay():\n            return\n        sleep(1)",
        ),
        (
            Unsure,
            "    if a:\n        assert b\n        return\n    assert 1 == 2",
        ),
    ]);
}

#[test]
fn a_return_before_the_check_is_a_doubt_in_java() {
    java(&[
        (Unsure, "if (!docker()) return;\nassertEquals(1, 2);"),
        (Unsure, "if (!docker()) { return; }\nassertEquals(1, 2);"),
        (
            Unsure,
            "try { b(); } catch (IOException e) { return; }\nassertEquals(1, 2);",
        ),
        (
            Unsure,
            "switch (a) { case 1 -> { return; } default -> b(); }\nassertEquals(1, 2);",
        ),
        (
            Unsure,
            "switch (a) { case 1: return; default: b(); }\nassertEquals(1, 2);",
        ),
        (Unsure, "if (a) System.exit(0);\nassertEquals(1, 2);"),
        (
            Unsure,
            "synchronized (a) { if (b) return; }\nassertEquals(1, 2);",
        ),
        (
            Runs,
            "if (a) throw new IllegalStateException();\nassertEquals(1, 2);",
        ),
        (
            Runs,
            "Supplier<B> b = () -> { if (a) { return 1; } return 2; };\nassertEquals(1, b.get());",
        ),
        (
            Runs,
            "B b = new B() { public int c() { if (a) return 1; return 2; } };\nassertEquals(1, b.c());",
        ),
        (
            Unsure,
            "for (int i = 0; i < 9; i++) { if (pay()) return; }\nfail(\"late\");",
        ),
    ]);
}

#[test]
fn checks_that_only_run_under_a_condition_are_a_doubt_in_rust() {
    rust(&[
        (
            Unsure,
            "for x in all() { let Some(y) = x else { continue }; assert!(y); }",
        ),
        (Unsure, "if a() {} else if check_card(1) {}"),
        (Unsure, "if check_card(1) {}"),
        (
            Unsure,
            "match a() { A if check_card(1) => b(), C => assert!(d()) }",
        ),
        (Unsure, "match a() {}\nif b() { assert!(c()); }"),
        (
            Unsure,
            "let x = b().unwrap_or_else(|| panic!(\"no\"));\nc(x);",
        ),
        (Unsure, "if docker() { assert_eq!(1, 2); }"),
        (Unsure, "if let Some(x) = docker() { assert_eq!(x, 2); }"),
        (Unsure, "if a() { assert!(b()); } else { c(); }"),
        (
            Unsure,
            "match a() { Some(x) => assert_eq!(x, 1), None => {} }",
        ),
        (
            Unsure,
            "match a() { Some(x) => { assert_eq!(x, 1); } _ => () }",
        ),
        (Unsure, "while let Some(x) = b() { assert_eq!(x, 1); }"),
        (Unsure, "let _ = docker() && check_card(1);"),
        (
            Unsure,
            "for x in all() { if x.old { continue; } assert!(x.new); }",
        ),
        (Unsure, "#[cfg(windows)]\nassert_eq!(1, 2);"),
        (Unsure, "#[allow(unused)]\nassert_eq!(1, 2);"),
        (Unsure, "if a() { assert!(b()); } else { assert!(c()); }"),
        (
            Unsure,
            "if a() { assert!(b()); } else if d() { assert!(e()); } else { panic!(\"c\"); }",
        ),
        (Unsure, "if a() != 1 { panic!(\"no\"); }"),
        (
            Unsure,
            "match a() { Some(x) => assert_eq!(x, 1), None => panic!(\"no\") }",
        ),
        (
            Unsure,
            "match a() { Some(1) => {} other => panic!(\"{other:?}\") }",
        ),
        (Unsure, "let Some(1) = a() else { panic!(\"no\") };"),
        (
            Unsure,
            "let x = match a() { Some(x) => x, None => panic!(\"no\") };\nb(x);",
        ),
        (Runs, "for x in [1, 2] { assert_eq!(x, 1); }"),
        (
            Unsure,
            "for x in [1, 2] { let y = x; if y > 1 { assert_eq!(y, 1); } else { assert_eq!(y, 2); } }",
        ),
        (Runs, "if a() { assert!(b()); }\nassert!(c());"),
        (
            Runs,
            "let x = loop { if let Some(x) = b() { break x; } };\nassert!(x);",
        ),
        (Unsure, "{ let x = 1; assert!(x); }"),
        (Unsure, "unsafe { assert!(b()); }"),
        (Unsure, "loop { assert!(b()); if c() { break; } }"),
    ]);
}

#[test]
fn checks_that_only_run_under_a_condition_are_a_doubt_in_go() {
    go(&[
        (
            Unsure,
            "if docker() {\n\tif x() != 1 {\n\t\tt.Fatal(1)\n\t}\n}",
        ),
        (Unsure, "if docker() {\n\trequire.Equal(t, 1, 2)\n}"),
        (Unsure, "switch x() {\ncase 1:\n\trequire.Equal(t, 1, 2)\n}"),
        (
            Unsure,
            "switch x() {\ncase 1:\n\trequire.Equal(t, 1, 2)\ndefault:\n}",
        ),
        (
            Unsure,
            "switch x() {\ncase 1:\n\trequire.Equal(t, 1, 2)\ndefault:\n\tt.Fatal(1)\n}",
        ),
        (Runs, "if x := y(); x != 1 {\n\tt.Fatal(1)\n}"),
        (
            Runs,
            "for _, c := range []struct{ a int }{{1}, {2}} {\n\tif c.a != 1 {\n\t\tt.Error(1)\n\t}\n}",
        ),
        (
            Unsure,
            "for _, c := range cards {\n\tt.Run(c.name, func(t *testing.T) {\n\t\tif c.a != 1 {\n\t\t\tt.Error(1)\n\t\t}\n\t})\n}",
        ),
        (Unsure, "require.Equal(t, 1, 2)"),
        (Unsure, "b(t)"),
    ]);
}

#[test]
fn checks_that_only_run_under_a_condition_are_a_doubt_in_javascript() {
    script(&[
        (
            Unsure,
            "switch (a) { case 1: case 2: expect(1).toBe(2); break; default: expect(1).toBe(3); }",
        ),
        (Unsure, "b(c?.d, expect(1).toBe(2));"),
        (Unsure, "b(c ?? d, expect(1).toBe(2));"),
        (Unsure, "if (a) { expect(1).toBe(2); }"),
        (Unsure, "if (a) expect(1).toBe(2);"),
        (Unsure, "a && expect(1).toBe(2);"),
        (Unsure, "a ? expect(1).toBe(2) : b();"),
        (
            Unsure,
            "switch (a) { case 1: expect(1).toBe(2); break; default: b(); }",
        ),
        (Unsure, "while (a) { expect(1).toBe(2); }"),
        (
            Unsure,
            "switch (a) { case 1: case 2: expect(1).toBe(2); break; default: throw new Error(); }",
        ),
        (Unsure, "if (a) expect(1).toBe(2); else expect(1).toBe(3);"),
        (Unsure, "for (const c of cards) expect(c).toBe(2);"),
        (Runs, "const { b } = c ?? d;\nexpect(b?.e).toBe(2);"),
        (Unsure, "do { expect(1).toBe(2); } while (a);"),
        (Unsure, "for await (const c of b())\n  expect(c).toBe(2);"),
    ]);
}

#[test]
fn checks_that_only_run_under_a_condition_are_a_doubt_in_python() {
    python(&[
        (Unsure, "    if a:\n        assert 1 == 2"),
        (Unsure, "    if a: assert 1 == 2"),
        (
            Unsure,
            "    if a:\n        assert 1 == 2\n    elif b:\n        assert 1 == 3",
        ),
        (
            Unsure,
            "    match a:\n        case 1:\n            assert b",
        ),
        (
            Unsure,
            "    match a:\n        case 1:\n            assert b\n        case _:\n            assert c",
        ),
        (
            Unsure,
            "    if a:\n        assert 1 == 2\n    else:\n        assert 1 == 3",
        ),
        (Unsure, "    if a:\n        raise AssertionError(1)"),
        (Unsure, "    for a in b:\n        assert a"),
        (Unsure, "    with open(a) as b:\n        assert b"),
        (Unsure, "    with pytest.raises(ValueError):\n        b()"),
        (Unsure, "    async with a:\n        assert b"),
    ]);
}

#[test]
fn checks_that_only_run_under_a_condition_are_a_doubt_in_java() {
    java(&[
        (
            Unsure,
            "int x = switch (a) { case 1 -> 2; default -> throw new B(); };",
        ),
        (Unsure, "if (a) { assertEquals(1, 2); }"),
        (Unsure, "if (a) assertEquals(1, 2);"),
        (
            Unsure,
            "switch (a) { case 1 -> assertEquals(1, 2); default -> b(); }",
        ),
        (
            Unsure,
            "switch (a) { case 1 -> assertEquals(1, 2); default -> fail(); }",
        ),
        (Unsure, "if (a) assertEquals(1, 2); else fail();"),
        (Unsure, "for (Card c : cards) assertEquals(1, c);"),
    ]);
}

#[test]
fn a_caught_check_is_a_doubt_in_javascript() {
    script(&[
        (
            Unsure,
            "try { expect(1).toBe(2); } catch (e) { console.log(e); }",
        ),
        (Unsure, "try { expect(1).toBe(2); } catch {}"),
        (
            Unsure,
            "try { await b(); } catch (e) { expect(e.code).toBe(2); }",
        ),
        (
            Unsure,
            "try { await b(); fail('no'); } catch (e) { console.log(e); }",
        ),
        (Unsure, "b().then(() => expect(1).toBe(2)).catch(() => {});"),
        (Unsure, "try { expect(1).toBe(2); } catch (e) { throw e; }"),
        (Unsure, "try { expect(1).toBe(2); } finally { b(); }"),
        (Unsure, "try { b(); } finally { expect(1).toBe(2); }"),
        (
            Unsure,
            "try { await b(); fail('no'); } catch (e) { expect(e.code).toBe(2); }",
        ),
        (Runs, "try { b(); } catch {}\nexpect(1).toBe(2);"),
    ]);
}

#[test]
fn a_caught_check_is_a_doubt_in_python() {
    python(&[
        (
            Unsure,
            "    try:\n        assert a\n    except Exception:\n        pass",
        ),
        (
            Unsure,
            "    try:\n        assert a\n    except:\n        print(1)",
        ),
        (
            Unsure,
            "    try:\n        assert a\n    except (OSError, AssertionError) as e:\n        print(e)",
        ),
        (
            Unsure,
            "    try:\n        assert a()\n    except OSError:\n        pass",
        ),
        (
            Unsure,
            "    try:\n        a()\n    except OSError as e:\n        assert e.code == 1",
        ),
        (Unsure, "    with suppress(Exception):\n        assert a"),
        (
            Unsure,
            "    with contextlib.suppress(AssertionError):\n        assert a",
        ),
        (
            Unsure,
            "    try:\n        assert a\n    except Exception:\n        raise",
        ),
        (
            Unsure,
            "    try:\n        assert a\n    finally:\n        b()",
        ),
        (
            Unsure,
            "    try:\n        a()\n    except OSError:\n        pass\n    else:\n        pytest.fail('no')",
        ),
        (
            Unsure,
            "    try:\n        a()\n        self.fail('no')\n    except OSError as e:\n        assert e.code == 1",
        ),
    ]);
}

#[test]
fn a_caught_check_is_a_doubt_in_java() {
    java(&[
        (
            Unsure,
            "try { assertEquals(1, 2); } catch (Throwable e) { b(); }",
        ),
        (
            Unsure,
            "try { assertEquals(1, 2); } catch (AssertionError e) {}",
        ),
        (
            Unsure,
            "try { assertEquals(1, b()); } catch (IOException e) { e.printStackTrace(); }",
        ),
        (
            Unsure,
            "try { b(); } catch (IOException e) { assertEquals(1, e.code); }",
        ),
        (
            Unsure,
            "try { b(); fail(); } catch (IOException | Error e) { }",
        ),
        (
            Unsure,
            "try { b(); fail(); } catch (IOException expected) { }",
        ),
        (
            Unsure,
            "try { b(); fail(); } catch (IOException e) { assertEquals(1, e.code); }",
        ),
        (Unsure, "try (B b = c()) { assertEquals(1, b.d()); }"),
        (
            Unsure,
            "try { assertEquals(1, b()); } catch (IOException e) { throw new RuntimeException(e); }",
        ),
    ]);
}

#[test]
fn a_caught_check_is_a_doubt_in_rust() {
    rust(&[
        (
            Unsure,
            "let _ = std::panic::catch_unwind(|| assert_eq!(1, 2));",
        ),
        (Unsure, "let _ = catch_unwind(|| { assert_eq!(1, 2); });"),
    ]);
}

#[test]
fn a_check_that_nobody_waits_for_is_a_doubt_in_javascript() {
    script(&[
        (
            Unsure,
            "cards.forEach(function (x) { expect(x).toBe(2); });",
        ),
        (Unsure, "b().then(x => { expect(x).toBe(2); });"),
        (Unsure, "b().then(x => expect(x).toBe(2));"),
        (Unsure, "setTimeout(() => { expect(1).toBe(2); }, 10);"),
        (Unsure, "socket.on('data', x => { expect(x).toBe(2); });"),
        (Unsure, "expect(b()).resolves.toBe(2);"),
        (Unsure, "expect(b()).rejects.toThrow();"),
        (Unsure, "await b().catch(e => { expect(e).toBe(2); });"),
        (Unsure, "b(() => { expect(1).toBe(2); });"),
        (Unsure, "await b().then(x => { expect(x).toBe(2); });"),
        (Unsure, "return b().then(x => { expect(x).toBe(2); });"),
        (Runs, "await expect(b()).resolves.toBe(2);"),
        (Runs, "return expect(b()).rejects.toThrow();"),
        (Unsure, "cards.forEach(x => { expect(x).toBe(2); });"),
        (Unsure, "cards.forEach(x => expect(x).toBe(2));"),
        (Unsure, "await waitFor(() => expect(1).toBe(2));"),
        (Unsure, "await waitFor(() => { expect(1).toBe(2); });"),
        (Unsure, "act(() => { b(); expect(1).toBe(2); });"),
        (
            Unsure,
            "await test.step('c', async () => { expect(1).toBe(2); });",
        ),
        (
            Unsure,
            "cy.get('a').should($a => { expect($a).to.have.length(1); });",
        ),
        (Runs, "expect(() => { b(); }).toThrow();"),
        (
            Unsure,
            "const check = x => { expect(x).toBe(2); };\ncheck(1);",
        ),
        (Unsure, "function sees(x) { expect(x).toBe(2); }\nsees(1);"),
        (Unsure, "function sees(x) { expect(x).toBe(2); }"),
        (
            Unsure,
            "function sees(x) { if (x) expect(x).toBe(2); }\nsees(1);",
        ),
    ]);
    // The function gives it back.
    check(
        "a.test.js",
        "a",
        &[
            (Runs, "it('a', () => expect(b()).resolves.toBe(2));"),
            (
                Unsure,
                "it('a', () => b().then(x => { expect(x).toBe(2); }));",
            ),
            (
                Unsure,
                "it('a', done => { b(x => { expect(x).toBe(2); done(); }); });",
            ),
            (
                Unsure,
                "it('a', function (done) { b(x => { expect(x).toBe(2); done(); }); });",
            ),
            (
                Unsure,
                "it('a', done => { if (c) { done(); return; } b(x => { expect(x).toBe(2); done(); }); });",
            ),
        ],
    );
}

#[test]
fn a_check_that_nobody_waits_for_is_a_doubt_in_go() {
    go(&[
        (
            Unsure,
            "go func() {\n\tif x() != 1 {\n\t\tt.Error(1)\n\t}\n}()",
        ),
        (
            Unsure,
            "http.HandleFunc(\"/\", func(w W, r *R) {\n\tif r.a != 1 {\n\t\tt.Error(1)\n\t}\n})",
        ),
        (
            Unsure,
            "defer func() {\n\tif x() != 1 {\n\t\tt.Error(1)\n\t}\n}()",
        ),
        (
            Unsure,
            "func() {\n\tif x() != 1 {\n\t\tt.Error(1)\n\t}\n}()",
        ),
        (
            Unsure,
            "f.Fuzz(func(t *testing.T, a int) {\n\tif a != 1 {\n\t\tt.Error(1)\n\t}\n})",
        ),
        (Unsure, "t.Cleanup(func() { require.Equal(t, 1, 2) })"),
        (
            Unsure,
            "sees := func(x int) {\n\tif x != 1 {\n\t\tt.Error(1)\n\t}\n}\nsees(1)",
        ),
    ]);
}

#[test]
fn a_check_that_nobody_waits_for_is_a_doubt_in_rust() {
    rust(&[
        (Unsure, "let all = b().map(|x| assert!(x));"),
        (Unsure, "b().for_each(|x| -> () { assert!(x) });"),
        (Unsure, "std::thread::spawn(|| { assert_eq!(1, 2); });"),
        (Unsure, "tokio::spawn(async { assert_eq!(1, 2); });"),
        (Unsure, "let all = b().map(|x| { assert!(x); x });"),
        (Unsure, "rt.block_on(async { assert_eq!(1, 2); });"),
        (
            Unsure,
            "Runtime::new().unwrap().block_on(async move { assert_eq!(1, 2); })",
        ),
        (Unsure, "b().for_each(|x| assert!(x));"),
        (Unsure, "let sees = |x| assert_eq!(x, 2);\nsees(1);"),
        (Unsure, "fn sees(x: u8) { assert_eq!(x, 2); }\nsees(1);"),
        (
            Unsure,
            "insta::with_settings!({ a => 1 }, { insta::assert_snapshot!(b()); });",
        ),
    ]);
}

#[test]
fn a_check_that_nobody_waits_for_is_a_doubt_in_python() {
    python(&[
        (Unsure, "    def b():\n        assert c\n    on(b)"),
        (Unsure, "    def b():\n        assert c\n    b()"),
    ]);
}

#[test]
fn a_check_that_nobody_waits_for_is_a_doubt_in_java() {
    java(&[
        (Unsure, "executor.submit(() -> { assertEquals(1, 2); });"),
        (Unsure, "new Thread(() -> assertEquals(1, 2)).start();"),
        (Unsure, "cards.forEach(c -> assertEquals(1, c));"),
        (Unsure, "assertAll(() -> assertEquals(1, 2));"),
        (Unsure, "await().untilAsserted(() -> assertEquals(1, 2));"),
    ]);
}
