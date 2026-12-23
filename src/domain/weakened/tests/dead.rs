//! Tests of JavaScript that no code reaches, and other ways to skip there.

use super::*;

const TEST: &str = "it('pays', () => { expect(pay(2)).toBe(2); });";
const PATH: &str = "a.test.ts";

/// The test in some code, where `TEST` stands for it.
fn of(code: &str) -> Vec<WeakKind> {
    let is_value = ["? TEST", ": TEST", "&& TEST"]
        .iter()
        .any(|it| code.contains(it));
    let test = if is_value {
        TEST.trim_end_matches(';')
    } else {
        TEST
    };
    kinds(
        PATH,
        &format!("{TEST}\n"),
        &format!("{}\n", code.replace("TEST", test)),
    )
}

fn check(kind: &[WeakKind], codes: &[&str]) {
    let wrong: Vec<_> = codes.iter().filter(|code| of(code) != kind).collect();
    assert!(wrong.is_empty(), "not {kind:?}: {wrong:#?}");
}

#[test]
fn a_dead_test_in_live_code_is_found() {
    check(
        &[WeakKind::TestGone],
        &[
            "if (true) {\n  if (false) TEST\n} else { x(); }",
            "if (true) {\n  false && TEST\n} else { x(); }",
            "if (true) {\n  if (true) { if (0) TEST } else { y(); }\n} else { x(); }",
            "if (true) { x(); } else { TEST }",
            "if (true) { x(); } else { if (false) y(); TEST }",
            "function unused() { x(); }\nif (false) TEST",
        ],
    );
    check(
        &[],
        &[
            "if (true) {\n  TEST\n} else { x(); }",
            "if (true) {\n  if (false) x();\n  TEST\n} else { x(); }",
            "if (true) {\n  false && x();\n  TEST\n} else { x(); }",
        ],
    );
}

#[test]
fn loops_and_choices_can_leave_a_test_out() {
    check(
        &[WeakKind::TestGone],
        &[
            "while (false) { TEST }",
            "while (false) TEST",
            "while (0) { TEST }",
            "for (; false;) { TEST }",
            "for (let i = 0; false; i++) { TEST }",
            "for (; false;) TEST",
            "false ? TEST : 0",
            "true ? 0 : TEST",
            "(false) ? TEST : 0",
            "!true ? TEST : 0",
            "const a = false ? TEST : 0;",
            "true ? (0, 1) : TEST",
            "false ? (true ? 1 : 2) : false ? TEST : 0",
            "const a = false && TEST",
        ],
    );
    check(
        &[],
        &[
            "while (true) { TEST; break; }",
            "for (;;) { TEST; break; }",
            "for (; true;) { TEST; break; }",
            "for (let i = 0; i < 2; i++) { TEST }",
            "for (const a of [false]) { TEST }",
            "do { TEST } while (false);",
            "do { TEST } while (false)\nx();",
            "do { x(); } while (false)\nTEST",
            "do { x(); } while (0); TEST",
            "true ? TEST : 0",
            "false ? 0 : TEST",
            "false ? 0 : x()\nTEST",
            "live ? TEST : 0",
            "a === false ? x() : 0\nTEST",
            "a.false ? 0 : 1\nTEST",
            "a ?? false\nTEST",
            "const f = (a?: number) => a;\nTEST",
            "if (a === false && b) x();\nTEST",
        ],
    );
}

#[test]
fn a_test_can_skip_itself_with_what_it_is_given() {
    let test = |head: &str, code: &str| {
        format!("it('pays', {head} {{ {code} expect(pay()).toBe(1); }});\n")
    };
    let was = test("() =>", "");
    for (head, code) in [
        ("({ skip }) =>", "skip();"),
        ("async ({ skip }) =>", "skip('later');"),
        ("({ expect, skip }) =>", "skip();"),
        ("({ skip: leave }) =>", "leave();"),
        ("function ({ skip })", "skip();"),
        ("async function pays({ skip })", "skip();"),
        ("({ skip }) =>", "if (slow) { skip(); }"),
        ("({ skip }) =>", "skip(slow, 'later');"),
    ] {
        let now = test(head, code);
        assert_eq!(kinds(PATH, &was, &now), [WeakKind::TestSkipped], "{now}");
        assert_eq!(kinds(PATH, &now, &now), [], "{now}");
    }
    let short = "it('pays', ({ skip }) => skip());\n";
    let lost_too = [WeakKind::TestWeaker, WeakKind::TestSkipped];
    assert_eq!(kinds(PATH, &was, short), lost_too);
    for (head, code) in [
        ("({ skip }) =>", ""),
        ("({ skip }) =>", "take(skip);"),
        ("({ skip }) =>", "rows.skip(2);"),
        ("({ skip }) =>", "skip(false);"),
        ("({ page }) =>", "skip(2);"),
        ("({ page: skip2 }) =>", "skip();"),
    ] {
        let now = test(head, code);
        assert_eq!(kinds(PATH, &was, &now), [], "{now}");
    }
    let production = "query('a', ({ skip }) => { skip(); });\n";
    assert_eq!(kinds("src/a.ts", "", production), []);
}
