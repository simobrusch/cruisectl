//! Changes that can be harmless or not. They are a note, or nothing at all.

use super::*;

const SKIPPED: WeakKind = WeakKind::TestSkipped;
const UNSURE: NoteKind = NoteKind::Unsure;

fn of(path: &str, was: &str, now: &str) -> (Vec<WeakKind>, Vec<NoteKind>) {
    verdict(&[pair(path, was, now)])
}

#[test]
fn a_python_class_can_leave_out_the_tests_of_its_base() {
    let base = "class Base:\n    def test_a(self):\n        assert a()\n";
    let class = |bases: &str| format!("class TestPay{bases}:\n    x = 1\n");
    let off = |bases: &str| format!("class TestPay{bases}:\n    __test__ = False\n    x = 1\n");
    let case = |before: &str, bases: &str| {
        of(
            "test_a.py",
            &format!("{before}{}", class(bases)),
            &format!("{before}{}", off(bases)),
        )
    };
    let finding = (vec![SKIPPED], vec![]);
    assert_eq!(case(base, "(Base)"), finding);
    let middle = format!("{base}class Middle(Base):\n    y = 1\n");
    assert_eq!(case(&middle, "(Middle)"), finding);
    assert_eq!(case(base, "(Other, Base)"), finding);
    let note = (vec![], vec![UNSURE]);
    assert_eq!(case("", "(Other)"), note);
    assert_eq!(case("", "(tests.Base)"), note);
    assert_eq!(case("", "(unittest.TestCase)"), note);
    assert_eq!(case("class Base(Other):\n    y = 1\n", "(Base)"), note);
    let nothing = (vec![], vec![]);
    assert_eq!(case(base, ""), nothing);
    assert_eq!(case(base, "()"), nothing);
    assert_eq!(case(base, "(object)"), nothing);
    assert_eq!(case(base, "(metaclass=Meta)"), nothing);
    assert_eq!(case("class Base:\n    y = 1\n", "(Base)"), nothing);
}

#[test]
fn an_exemption_that_reaches_more_new_code_is_a_note() {
    let text = |inner: &str| {
        format!("a();\n/* eslint-disable x */\nb();\n{inner}/* eslint-enable x */\nc();\n")
    };
    let of = |was: &str, now: &str| of("a.ts", was, now);
    assert_eq!(of(&text(""), &text("d();\n")), (vec![], vec![UNSURE]));
    assert_eq!(
        of(&text(""), &text("").replace("b();", "e();")),
        (vec![], vec![])
    );
    assert_eq!(of(&text("d();\n"), &text("")), (vec![], vec![]));
    assert_eq!(
        of(&text(""), &text("").replace("c();", "c();\nd();")),
        (vec![], vec![])
    );
    let whole = "/* eslint-disable x */\nb();\n";
    assert_eq!(of(whole, &format!("{whole}d();\n")), (vec![], vec![]));
    let grown = text("").replace("/* eslint-enable x */\nc();", "c();\n/* eslint-enable x */");
    assert_eq!(of(&text(""), &grown).0, [WeakKind::LintOff]);
}

#[test]
fn a_module_that_nothing_names_any_more_is_seen() {
    let was = "mod pay;\nmod buy;\n";
    let now = "mod buy;\n";
    let tests =
        "fn pay() {}\n#[cfg(test)]\nmod tests {\n#[test]\nfn pays() { assert!(pay()); }\n}\n";
    let lost = |more: &[FilePair]| verdict(&[&[pair("src/lib.rs", was, now)], more].concat());
    assert_eq!(
        lost(&[pair("src/pay.rs", tests, &format!("{tests}fn a() {{}}\n"))]).0,
        [WeakKind::TestGone]
    );
    // It did not change, so nobody knows what is in it.
    assert_eq!(lost(&[]), (vec![], vec![UNSURE]));
    assert_eq!(
        lost(&[pair("src/pay.rs", "fn a() {}\n", "fn b() {}\n")]),
        (vec![], vec![])
    );
    assert_eq!(
        lost(&[deleted("src/pay.rs", "fn a() {}\n")]),
        (vec![], vec![])
    );
    let inline = [
        pair(
            "src/lib.rs",
            was,
            &format!("mod pay {{\n{tests}}}\nmod buy;\n"),
        ),
        deleted("src/pay.rs", tests),
    ];
    assert_eq!(verdict(&inline), (vec![], vec![]));
    let moved = [
        pair("src/lib.rs", was, "mod pay;\n"),
        pair("src/pay.rs", "", "mod buy;\n"),
        renamed("src/buy.rs", "src/pay/buy.rs", "fn a() {}\n", "fn a() {}\n"),
    ];
    assert_eq!(verdict(&moved), (vec![], vec![]));
}

#[test]
fn a_test_that_grew_under_another_name_is_a_note() {
    let line = |i: usize| format!("  const sum{i} = pay({i}, 'Ada');\n  log(sum{i});\n");
    let test = |name: &str, code: &str| {
        format!("it('{name}', () => {{\n{code}  expect(last()).toBe(1);\n}});\n")
    };
    let old: String = (0..8).map(line).collect();
    let more: String = (20..40).map(|i| line(i).replace("pay", "refund")).collect();
    let was = test("pays", &old);
    assert_eq!(
        of(
            "a.test.ts",
            &was,
            &test("pays and refunds", &format!("{old}{more}"))
        ),
        (vec![], vec![UNSURE])
    );
    // One of two checks is gone. That is no matter of the name.
    let two = was.replace("  expect", "  expect(first()).toBe(1);\n  expect");
    let fewer = test("pays and refunds", &format!("{old}{more}"));
    assert_eq!(of("a.test.ts", &two, &fewer).0, [WeakKind::TestWeaker]);
    let three = two.replace(
        "  expect(last",
        "  expect(second()).toBe(1);\n  expect(last",
    );
    assert_eq!(of("a.test.ts", &three, &fewer).0, [WeakKind::TestWeaker]);
    // Of another test, only a part is the same.
    let half: String = (0..4).map(line).collect();
    let other = test("refunds", &format!("{half}{more}"));
    assert_eq!(of("a.test.ts", &was, &other).0, [WeakKind::TestGone]);
    // It checks nothing.
    let empty = test("refunds", &format!("{old}{more}")).replace("  expect(last()).toBe(1);\n", "");
    assert_eq!(of("a.test.ts", &was, &empty).0, [WeakKind::TestWeaker]);
}

#[test]
fn a_test_of_types_can_have_the_name_of_its_tool() {
    let now = "// @ts-expect-error a number is no name\nname(1);\n";
    for path in ["test/name.tst.ts", "name.tst.tsx", "test-d/name.ts"] {
        assert_eq!(kinds(path, "", now), [], "{path}");
        for off in ["@ts-ignore", "@ts-nocheck"] {
            let now = now.replace("@ts-expect-error", off);
            assert_eq!(kinds(path, "", &now), [WeakKind::LintOff], "{path} {off}");
        }
    }
    assert_eq!(kinds("test/first.ts", "", now), [WeakKind::LintOff]);
}

#[test]
fn a_skip_outside_of_a_test_names_its_function() {
    let text = |code: &str| {
        format!("package a\nfunc (s *Suite) size() int {{\n\t{code}\n\treturn 9\n}}\n")
    };
    let findings = found(
        "a_test.go",
        &text(""),
        &text("if testing.Short() {\n\t\treturn 1\n\t}"),
    );
    assert_eq!(findings.len(), 1);
    assert!(
        findings[0].words.contains("\"func size\""),
        "{}",
        findings[0].words
    );
    let helper = |code: &str| format!("package a\nfunc need(t *testing.T) {{\n\t{code}\n}}\n");
    let findings = found("a_test.go", &helper(""), &helper("t.Skip()"));
    assert!(
        findings[0].words.contains("\"func need\""),
        "{}",
        findings[0].words
    );
}
