use super::*;

const A: &str = "a";

#[test]
fn the_plain_tests_of_rust_are_sure() {
    check(
        "p.rs",
        A,
        &[
            (Runs, "#[test]\nfn a() { assert!(b()); }"),
            (
                Runs,
                "mod b { mod tests { #[test] fn a() { assert!(b()); } } }",
            ),
            (
                Runs,
                "#[cfg(test)]\n#[allow(clippy::pedantic)]\nmod tests {\n use super::*;\n \
                 #[test]\n fn a() -> Result<(), E> { assert!(b()?); Ok(()) }\n}",
            ),
            (
                Runs,
                "#[tokio::test(flavor = \"multi_thread\")]\nasync fn a() { assert!(b().await); }",
            ),
            (
                Runs,
                "/// Pays.\n#[serial]\n#[test]\npub fn a() { assert!(b()); }",
            ),
            (
                Runs,
                "#[rstest]\n#[case(1)]\n#[case::two(2)]\nfn a(#[case] b: u8) { assert!(b); }",
            ),
            (
                Runs,
                "#[test_case(1; \"one\")]\nfn a(b: u8) { assert!(b); }",
            ),
            (
                Runs,
                "#[doc = \"x\"]\n#[test]\n#[expect(unused)]\n#[inline]\nfn a() { assert!(b()); }",
            ),
            (
                Runs,
                "use proptest::prelude::*;\nproptest! {\n #![proptest_config(c())]\n #[test]\n fn a(b in c()) { prop_assert!(b); }\n}",
            ),
            (Runs, "#![cfg(test)]\n#[test] fn a() { assert!(b()); }"),
            (
                Runs,
                "#[test]\nfn a() { b!(c); assert!(d()); }\nmacro_rules! b { ($a:tt) => {} }",
            ),
        ],
    );
}

/// `cargo test` always sets `test`.
#[test]
fn a_condition_of_rust_has_the_value_that_it_has_in_a_test() {
    let test = "#[test] fn a() { assert!(b()); }";
    let cases = [
        (Runs, "test"),
        (Runs, "all()"),
        (Runs, "not(any())"),
        (Runs, "true"),
        (Runs, "any(test, windows)"),
        (Runs, "all(test, feature = \"x\")"),
        (Runs, "not(windows)"),
        (Runs, "not(feature = \"test\")"),
        (Skipped, "not(test)"),
        (Skipped, "any()"),
        (Skipped, "false"),
        (Skipped, "not(all())"),
        (Skipped, "all(unix, any())"),
        (Skipped, "all(unix, not(test))"),
        (Unsure, "unix, windows"),
        (Unsure, "sum(test)"),
    ];
    for (expected, condition) in cases {
        check(
            "p.rs",
            A,
            &[
                (expected, &format!("#[cfg({condition})]\n{test}")),
                (
                    expected,
                    &format!("#[cfg({condition})]\nmod b {{ {test} }}"),
                ),
                (expected, &format!("#![cfg({condition})]\n{test}")),
                (
                    expected,
                    &format!("mod b {{ #![cfg({condition})]\n{test} }}"),
                ),
            ],
        );
    }
}

#[test]
fn a_test_of_rust_that_is_ignored_for_sure_is_skipped() {
    check(
        "p.rs",
        A,
        &[
            (
                Skipped,
                "#[test]\n#[ignore = \"later\"]\nfn a() { assert!(b()); }",
            ),
            (
                Skipped,
                "#[cfg_attr(test, ignore)]\n#[test] fn a() { assert!(b()); }",
            ),
            (
                Skipped,
                "#[cfg_attr(all(), ignore)]\n#[test] fn a() { assert!(b()); }",
            ),
            (
                Skipped,
                "#[cfg_attr(not(any()), ignore)]\n#[test] fn a() { assert!(b()); }",
            ),
            (
                Skipped,
                "#[cfg_attr(any(), test)]\nfn a() { assert!(b()); }",
            ),
            (
                Skipped,
                "#[cfg(false)] mod x { mod y { #[test] fn a() { assert!(b()); } } }",
            ),
            (
                Skipped,
                "#[test] fn a() { if true { return; } assert!(false); }",
            ),
            (
                Runs,
                "#[cfg_attr(not(test), ignore)]\n#[test] fn a() { assert!(b()); }",
            ),
            (
                Runs,
                "#[cfg_attr(windows, ignore)]\n#[test] fn a() { assert!(b()); }",
            ),
            (Runs, "#[cfg_attr(test, test)]\nfn a() { assert!(b()); }"),
            (
                Runs,
                "#[cfg_attr(all(test, windows), ignore)]\n#[test] fn a() { assert!(b()); }",
            ),
            // Both conditions have to be true.
            (
                Runs,
                "#[cfg_attr(test, cfg_attr(windows, ignore))]\n#[test] fn a() { assert!(b()); }",
            ),
        ],
    );
}

#[test]
fn a_test_of_rust_in_other_code_is_a_doubt() {
    check(
        "p.rs",
        A,
        &[
            (
                Unsure,
                "const _: () = { #[test] fn a() { assert!(b()); } };",
            ),
            (
                Unsure,
                "static B: u8 = { #[test] fn a() { assert!(b()); } 1 };",
            ),
            (Unsure, "impl X { #[test] fn a() { assert!(b()); } }"),
            (Unsure, "trait X { #[test] fn a() { assert!(b()); } }"),
            (
                Unsure,
                "macro_rules! drop_it { ($($t:tt)*) => {} }\ndrop_it! { #[test] fn a() { assert!(b()); } }",
            ),
            (
                Unsure,
                "const T: &str = stringify! { #[test] fn a() { assert!(b()); } };",
            ),
            (
                Unsure,
                "cfg_if! { if #[cfg(unix)] { #[test] fn a() { assert!(b()); } } }",
            ),
            (
                Unsure,
                "macro_rules! c { () => { #[test] fn a() { assert!(b()); } } }\nfn b() { let c = 1; }",
            ),
            (
                Unsure,
                "macro_rules! c { () => { #[test] fn a() { assert!(b()); } } }\nc!();",
            ),
            // A file that this one names later can use it.
            (
                Unsure,
                "macro_rules! c { () => { #[test] fn a() { assert!(b()); } } }\nmod d;",
            ),
            (
                Unsure,
                "macro_rules! c { () => { mod d { #[test] fn a() { assert!(b()); } } } }\nc!();",
            ),
            (
                Unsure,
                "mod b { drop_it! { mod c { #[test] fn a() { assert!(b()); } } } }",
            ),
        ],
    );
}

#[test]
fn an_attribute_that_nobody_knows_is_a_doubt() {
    check(
        "p.rs",
        A,
        &[
            (Unsure, "#[no_test] fn a() { assert!(b()); }"),
            (Unsure, "#[apply(cards)] fn a() { assert!(b()); }"),
            (
                Unsure,
                "#[only_on_mondays]\n#[test] fn a() { assert!(b()); }",
            ),
            (
                Unsure,
                "#[only_on_mondays]\nmod c { #[test] fn a() { assert!(b()); } }",
            ),
            (
                Unsure,
                "#[cfg_attr(windows, only_on_mondays)]\n#[test] fn a() { assert!(b()); }",
            ),
            // These are no tests, whatever else the file has.
            (Nothing, "fn a() { assert!(b()); }\n#[test] fn b() { a(); }"),
            (
                Nothing,
                "#[inline]\n#[must_use]\nfn a() { assert!(b()); }\n#[test] fn b() { a(); }",
            ),
            (Nothing, "fn b() { #[test] fn a() { c(); } }"),
            (
                Nothing,
                "/* /* */ #[test] fn a() {} */ #[doc = \"#[test] fn a() {}\"] fn b() {}",
            ),
            (
                Nothing,
                "const B: &str = r##\"\n#[test]\nfn a() {}\n\"# \"##;",
            ),
        ],
    );
}

/// `rstest` and others make names from what stands in their brackets.
#[test]
fn a_name_from_an_attribute_is_a_doubt() {
    let source = "#[test_case(1; \"takes visa\")]\nfn a(b: u8) { c(b); }";
    check("p.rs", "takes_visa", &[(Unsure, source)]);
    let source = "#[rstest]\n#[case::takes_visa(1)]\nfn a(#[case] b: u8) { assert!(b); }";
    check("p.rs", "takes_visa", &[(Unsure, source)]);
    let source = "#[deprecated = \"takes visa\"]\nfn b() {}\n#[test]\nfn a() { c(); }";
    check("p.rs", "takes_visa", &[(Nothing, source)]);
}

#[test]
fn a_case_that_is_left_out_is_a_doubt() {
    let cases = [
        (Unsure, "#[test_case(1 => ignore 2)]"),
        (Unsure, "#[test_case(1 => ignore[\"later\"] 2)]"),
        (Unsure, "#[test_case(1 => inconclusive 2; \"b\")]"),
        (Runs, "#[test_case(1 => 2)]"),
        (Runs, "#[test_case(\"ignore\" => 2)]"),
    ];
    for (said, attribute) in cases {
        let source = format!("{attribute}\nfn a(x: u8) -> u8 {{ assert!(x); b(x) }}");
        check("tests/p.rs", "a", &[(said, &source)]);
    }
}
