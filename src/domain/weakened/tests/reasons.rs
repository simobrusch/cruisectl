//! What the user said yes to stays the only thing that it counts for.

use super::*;

fn id(files: &[FilePair]) -> WeakId {
    let findings = weakened(files).weakened;
    let [one] = findings.as_slice() else {
        panic!("one finding, not {findings:?}")
    };
    one.id.clone()
}

/// First the agent moves it to a place where no runner looks, and then it deletes it
/// there or empties it.
#[test]
fn a_moved_test_that_is_gone_later_is_another_change() {
    for (path, elsewhere, code, gutted) in [
        (
            "test_pay.py",
            "pay_checks.py",
            "def test_pays():\n    assert pay() == 1\n",
            "def test_pays():\n    pass\n",
        ),
        (
            "pay.test.ts",
            "pay.checks.ts",
            "it('pays', () => { expect(pay()).toBe(1); });\n",
            "it('pays', () => { pay(); });\n",
        ),
    ] {
        let gone = deleted(path, code);
        let moved = id(&[gone.clone(), created(elsewhere, code)]);
        let later = [
            id(std::slice::from_ref(&gone)),
            id(&[gone.clone(), created(elsewhere, gutted)]),
            id(&[gone.clone(), created(&format!("old/{elsewhere}"), code)]),
        ];
        assert!(!later.contains(&moved), "{path}");
        assert_eq!(id(&[gone, created(elsewhere, code)]), moved, "{path}");
    }
}

/// Somebody else has changed the test in main since the yes.
#[test]
fn a_test_that_checks_something_else_by_now_is_another_change() {
    let other = PAYS.replace("pay(2), 2", "pay(7), 14");
    let without = |test: &str| id(&[pair("src/pay.rs", test, "")]);
    assert_ne!(without(PAYS), without(&other));
    let empty = "#[test]\nfn pays() {}\n";
    let emptied = |test: &str| id(&[pair("src/pay.rs", test, empty)]);
    assert_ne!(emptied(PAYS), emptied(&other));
    let file = |test: &str| id(&[deleted("src/pay.rs", &format!("{test}{REFUNDS}"))]);
    assert_ne!(file(PAYS), file(&other));
    // The format says nothing.
    assert_eq!(without(PAYS), without(&PAYS.replace("    ", "  ")));
}

#[test]
fn a_weaker_test_in_yet_another_file_is_another_change() {
    let test = "#[test]\nfn pays() {\n    pay();\n    assert!(a());\n    assert!(b());\n}\n";
    let weaker = test.replace("    assert!(b());\n", "");
    let into = |path: &str| {
        let files = [deleted("src/pay.rs", test), created(path, &weaker)];
        assert_eq!(weakened(&files).weakened[0].kind, WeakKind::TestWeaker);
        id(&files)
    };
    assert_ne!(into("src/a.rs"), into("src/b.rs"));
}
