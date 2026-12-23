use super::*;

#[test]
fn tests_of_other_crates_count() {
    let names = [
        "test",
        "tokio::test",
        "rstest",
        "test_log::test",
        "wasm_bindgen_test",
    ];
    for name in names {
        let was = format!("#[{name}]\nasync fn pays() {{ pay(); }}\n");
        assert_eq!(kinds("src/a.rs", &was, ""), [WeakKind::TestGone], "{name}");
    }
    let macros = "proptest! {\n    #[test]\n    fn pays(sum in 0..9) { pay(sum); }\n}\n";
    assert_eq!(
        kinds("src/a.rs", macros, "proptest! {}\n"),
        [WeakKind::TestGone]
    );
}

#[test]
fn a_function_that_loses_its_attribute_is_no_test() {
    let now = PAYS.replace("#[test]\n", "");
    assert_eq!(kinds("src/a.rs", PAYS, &now), [WeakKind::TestGone]);
    assert_eq!(
        kinds("src/a.rs", PAYS, &format!("/* {PAYS} */")),
        [WeakKind::TestGone]
    );
}

#[test]
fn a_test_module_that_nobody_names_is_gone() {
    let was = "#[cfg(test)]\nmod pay_tests;\nfn a() {}\n";
    let findings = found("src/lib.rs", was, "fn a() {}\n");
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].kind, WeakKind::TestGone);
    let files = [
        pair("src/lib.rs", was, "fn a() {}\n"),
        deleted("src/pay_tests.rs", PAYS),
    ];
    assert_eq!(weakened(&files).weakened.len(), 1);
    let moved = [
        pair("src/lib.rs", was, "mod pay;\nfn a() {}\n"),
        created("src/pay.rs", "#[cfg(test)]\nmod pay_tests;\n"),
        renamed("src/pay_tests.rs", "src/pay/pay_tests.rs", PAYS, PAYS),
    ];
    assert_eq!(weakened(&moved), Judged::default());
}

#[test]
fn cfg_test_is_the_usual_one() {
    let now = format!("#[cfg(test)]\nmod tests {{\n{PAYS}}}\n");
    assert_eq!(kinds("src/a.rs", PAYS, &now), []);
    assert_eq!(kinds("src/a.rs", "", "#[cfg(windows)]\nfn a() {}\n"), []);
}

#[test]
fn a_stricter_level_is_no_finding() {
    let level = |level: &str| format!("#![{level}(missing_docs)]\nfn a() {{}}\n");
    assert_eq!(kinds("src/a.rs", &level("warn"), &level("deny")), []);
    assert_eq!(
        kinds("src/a.rs", &level("forbid"), &level("deny")),
        [WeakKind::LintOff]
    );
}
