//! Whether two errors are the same.

use crate::domain::work::*;

fn same(a: &str, b: &str) -> bool {
    Fingerprint::of("test", a) == Fingerprint::of("test", b)
}

#[test]
fn times_lines_and_temporary_folders_do_not_matter() {
    let pairs = [
        ("src/a.rs:10:5: no", "src/a.rs:12:9: no"),
        ("src/a.ts(10,5): no", "src/a.ts(12,9): no"),
        ("a.py, line 10, in pay", "a.py, line 312, in pay"),
        ("12:01:59 no card", "13:00:07 no card"),
        (
            "2026-12-23T12:01:59.123Z no card",
            "2026-12-24T13:00:07.5Z no card",
        ),
        ("2026-12-23 no card", "2026-12-24 no card"),
        ("FAILED in 0.35s", "FAILED in 12.1s"),
        ("timeout (350ms)", "timeout (12ms)"),
        ("no /tmp/a1b2/card.json", "no /tmp/x9/card.json"),
        ("no '/var/folders/x1/T/card'", "no '/var/folders/y2/T/card'"),
        (r"no C:\Temp\a1\card", r"no C:\Temp\b2\card"),
        ("no   card", "no card "),
        ("\u{1b}[31mno card\u{1b}[0m", "no card"),
        (
            "thread 'a' (12345) panicked at src/a.rs:1:2:",
            "thread 'a' (999) panicked at src/a.rs:3:4:",
        ),
        ("no card (5.1 s)", "no card (12.9 s)"),
        ("no card (0.35s)\nmore", "no card (0.71s)\nmore"),
        ("Makefile:12: no", "Makefile:15: no"),
        ("12:5 error no", "13:9 error no"),
        ("Line 12: no", "Line 15: no"),
        ("finished in 1m30s", "finished in 2m05s"),
        ("at 0x7ffee1", "at 0x55aa01"),
        (
            "no 11112222-3333-4444-8555-666677778888",
            "no aaaabbbb-cccc-4ddd-8eee-ffff00001111",
        ),
    ];
    for (a, b) in pairs {
        assert!(same(a, b), "{a} and {b}");
    }
}

#[test]
fn what_the_error_says_matters() {
    let pairs = [
        ("expected 3, got 4", "expected 3, got 5"),
        ("3 tests failed", "2 tests failed"),
        ("error[E0308]: no", "error[E0277]: no"),
        ("src/a.rs:10: no", "src/b.rs:10: no"),
        ("no card", "no cash"),
        ("exit code: 1", "exit code: 2"),
        ("expected 5s, got 10s", "expected 5s, got 30s"),
        ("/tmp/a/src/pay.rs: no", "/tmp/a/src/cart.rs: no"),
        (
            "http://api.test:80/orders/404",
            "http://api.test:80/orders/500",
        ),
        ("code 0x80070005", "code 0x80070002"),
        ("failed with 0xC0000005", "failed with 0xC0000374"),
        ("code=0xC0000005 no", "code=0xC0000374 no"),
        ("expected 0x7ffee1, got 1", "expected 0x55aa01, got 1"),
        ("the limit (30s) is over", "the limit (60s) is over"),
        ("user.age:12 is wrong", "user.age:13 is wrong"),
        ("db.host:5432 refused", "db.host:5433 refused"),
        ("no http://api.test:80", "no http://api.test:81"),
        ("/tmp/x/a.py:3:NameError:foo", "/tmp/x/b.py:9:TypeError:bar"),
    ];
    for (a, b) in pairs {
        assert!(!same(a, b), "{a} and {b}");
    }
}

#[test]
fn an_error_belongs_to_its_check() {
    assert_ne!(
        Fingerprint::of("test", "no card"),
        Fingerprint::of("lint", "no card")
    );
}

#[test]
fn without_an_error_nothing_can_be_compared() {
    assert_eq!(Fingerprint::of("test", ""), None);
    assert_eq!(Fingerprint::of("test", " \n\u{200b}"), None);
}

#[test]
fn a_huge_or_odd_error_does_no_harm() {
    let long = "x".repeat(100_000);
    assert!(Fingerprint::of("test", &long).is_some());
    for odd in [
        ":", "::1:", "(,)", "1:", ":1", "-", "é:1:ß", "(1,2)", "\u{1b}[",
    ] {
        let _ = Fingerprint::of("test", odd);
    }
}
