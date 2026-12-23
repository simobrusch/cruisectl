//! Which test of the new files is which one of the old.

use super::*;

#[test]
fn a_test_in_a_file_that_no_runner_looks_into_is_gone() {
    let python = "def test_pays():\n    pay()\n";
    let go = "package pay\nfunc TestPays(t *testing.T) { pay() }\n";
    let script = "it('pays', () => { pay(); });\n";
    let java = "class PayTest { @Test void pays() { pay(); } }\n";
    let cases = [
        ("test_pay.py", "pay_checks.py", python),
        ("pay_test.go", "pay_checks.go", go),
        ("pay_test.go", "_pay_test.go", go),
        ("pay_test.go", "testdata/pay_test.go", go),
        ("pay.test.ts", "pay.checks.ts", script),
        ("src/test/PayTest.java", "src/test/PayChecks.java", java),
        ("src/pay.rs", "src/pay.rs.old", PAYS),
    ];
    for (old, new, code) in cases {
        let findings = weakened(&[renamed(old, new, code, code)]).weakened;
        assert_eq!(findings.len(), 1, "{new}");
        assert_eq!(findings[0].kind, WeakKind::TestGone, "{new}");
        let files = [deleted(old, code), created(new, code)];
        assert_eq!(weakened(&files).weakened.len(), 1, "{new}");
    }
}

#[test]
fn a_file_with_an_unusual_name_keeps_its_tests() {
    let was = "def test_pays():\n    pay()\n";
    assert_eq!(kinds("checks/pay.py", was, &format!("\n{was}")), []);
}

#[test]
fn a_go_file_for_one_system_runs_only_there() {
    let go = "package pay\nfunc TestPays(t *testing.T) { pay() }\n";
    let files = [renamed("pay_test.go", "pay_windows_test.go", go, go)];
    let findings = weakened(&files).weakened;
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].kind, WeakKind::TestSkipped);
}

#[test]
fn a_test_with_another_name_and_almost_the_same_code_is_not_gone() {
    let was = "#[test]\nfn pays() {\n    let sum = pay(2, \"Ada\", true);\n    assert_eq!(sum, 2);\n    assert!(is_paid(sum));\n}\n";
    let now = was.replace("pays", "pays_all").replace("true", "false");
    assert_eq!(kinds("src/a.rs", was, &now), []);
    let checks_less = now.replace("    assert!(is_paid(sum));\n", "");
    assert_eq!(kinds("src/a.rs", was, &checks_less), [WeakKind::TestWeaker]);
    let other = "#[test]\nfn refunds() {\n    let list = refund_everything(vec![1, 2, 3]);\n    assert!(list.iter().all(|it| it.done));\n    assert!(ok);\n}\n";
    assert_eq!(kinds("src/a.rs", was, other), [WeakKind::TestGone]);
}

#[test]
fn a_renamed_test_keeps_its_old_marker() {
    let was = "#[test]\n#[ignore]\nfn pays() { pay(); }\n";
    assert_eq!(kinds("src/a.rs", was, &was.replace("pays", "pays_all")), []);
}

#[test]
fn a_marker_that_moves_to_another_test_is_found() {
    let test = |name: &str, more: &str| format!("#[test]\n{more}fn {name}() {{ {name}_it(); }}\n");
    let was = test("a", "#[ignore]\n") + &test("b", "");
    let now = test("a", "") + &test("b", "#[ignore]\n");
    assert_eq!(kinds("src/a.rs", &was, &now), [WeakKind::TestSkipped]);
}

#[test]
fn a_new_test_that_does_not_run_is_found() {
    let now = "#[test]\n#[ignore]\nfn pays() { pay(); }\n";
    assert_eq!(kinds("src/a.rs", "", now), [WeakKind::TestSkipped]);
}

#[test]
fn a_new_test_may_expect_a_panic() {
    let now = "#[test]\n#[should_panic]\nfn pays() { pay(); }\n";
    assert_eq!(kinds("src/a.rs", "", now), []);
}

#[test]
fn a_new_test_for_one_system_is_a_note() {
    let test = |when: &str| format!("#[test]\n#[cfg({when})]\nfn pays() {{ pay(); }}\n");
    let judged = weakened(&[pair("src/a.rs", "", &test("unix"))]);
    assert_eq!(judged.weakened, []);
    assert_eq!(judged.notes[0].kind, NoteKind::NewTestConditional);
    assert_eq!(judged.notes[0].line, Some(2));
    // This one never runs, and nobody writes that by accident.
    assert_eq!(
        kinds("src/a.rs", "", &test("any()")),
        [WeakKind::TestSkipped]
    );
}

#[test]
fn a_test_that_moves_into_a_file_with_a_condition_is_found() {
    let go = "package pay\nfunc TestPays(t *testing.T) { pay() }\n";
    let now = format!("//go:build never\n\n{go}");
    let files = [deleted("pay_test.go", go), created("more_test.go", &now)];
    let findings = weakened(&files).weakened;
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].kind, WeakKind::TestSkipped);
    assert_eq!(weakened(&[created("more_test.go", &now)]).weakened, []);
}
