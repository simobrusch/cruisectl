//! The same questions for every language.

use super::*;

/// A file with a test, and the same one with a marker.
struct Case {
    path: &'static str,
    was: &'static str,
    now: &'static [&'static str],
}

const RUST: &str = "#[test]\nfn pays() { pay(); }\n";
const SCRIPT: &str = "it('pays', () => { pay(); });\n";
const PYTHON: &str = "def test_pays():\n    pay()\n";
const GO: &str = "package pay\nfunc TestPays(t *testing.T) {\n\tpay()\n}\n";
const JAVA: &str = "class PayTest {\n  @Test\n  void pays() { pay(); }\n}\n";

const SKIPPED: &[Case] = &[
    Case {
        path: "src/pay.rs",
        was: RUST,
        now: &[
            "#[test]\n#[ignore]\nfn pays() { pay(); }\n",
            "#[ignore = \"slow\"]\n#[test]\nfn pays() { pay(); }\n",
            "#[test]\n#[cfg_attr(unix, ignore)]\nfn pays() { pay(); }\n",
            "#[test]\n#[cfg(windows)]\nfn pays() { pay(); }\n",
            "#[cfg(any())]\nmod tests {\n#[test]\nfn pays() { pay(); }\n}\n",
            "#![cfg(windows)]\n#[test]\nfn pays() { pay(); }\n",
            "#[test]\n#[should_panic]\nfn pays() { pay(); }\n",
            "#[test]\n#[ /* here */ ignore ]\nfn pays() { pay(); }\n",
            "#[test]\n#[r#ignore]\nfn pays() { pay(); }\n",
        ],
    },
    Case {
        path: "web/pay.test.ts",
        was: SCRIPT,
        now: &[
            "it.skip('pays', () => { pay(); });\n",
            "xit('pays', () => { pay(); });\n",
            "it.todo('pays');\n",
            "it.fails('pays', () => { pay(); });\n",
            "it.skipIf(process.env.CI)('pays', () => { pay(); });\n",
            "it.runIf(local)('pays', () => { pay(); });\n",
            "describe.skip('money', () => { it('pays', () => { pay(); }); });\n",
            "xdescribe('money', () => { it('pays', () => { pay(); }); });\n",
            "it/* */\n  // here\n  .skip('pays', () => { pay(); });\n",
            "it['skip']('pays', () => { pay(); });\n",
            "it('pays', { skip: true }, () => { pay(); });\n",
            "it('pays', (t) => { t.skip(); pay(); });\n",
            "it('pays', function () { this.skip(); pay(); });\n",
        ],
    },
    Case {
        path: "tests/test_pay.py",
        was: PYTHON,
        now: &[
            "@pytest.mark.skip\ndef test_pays():\n    pay()\n",
            "@pytest.mark.skip(reason='x')\ndef test_pays():\n    pay()\n",
            "@pytest.mark.skipif(True, reason='x')\ndef test_pays():\n    pay()\n",
            "@pytest.mark.xfail\ndef test_pays():\n    pay()\n",
            "@mark.skip\ndef test_pays():\n    pay()\n",
            "@skip('x')\ndef test_pays():\n    pay()\n",
            "@unittest.skipIf(True, 'x')\ndef test_pays():\n    pay()\n",
            "def test_pays():\n    pytest.skip('x')\n    pay()\n",
            "pytest.importorskip('money')\ndef test_pays():\n    pay()\n",
            "pytestmark = pytest.mark.skip\ndef test_pays():\n    pay()\n",
            "__test__ = False\ndef test_pays():\n    pay()\n",
            "@pytest.\\\n  mark.skip\ndef test_pays():\n    pay()\n",
            "if False:\n    def test_pays():\n        pay()\n",
        ],
    },
    Case {
        path: "pay/pay_test.go",
        was: GO,
        now: &[
            "package pay\nfunc TestPays(t *testing.T) {\n\tt.Skip()\n\tpay()\n}\n",
            "package pay\nfunc TestPays(t *testing.T) {\n\tt.SkipNow()\n\tpay()\n}\n",
            "package pay\nfunc TestPays(t *testing.T) {\n\tt./**/Skipf(\"x\")\n\tpay()\n}\n",
            "package pay\nfunc TestPays(t *testing.T) {\n\tif testing.Short() { return }\n\tpay()\n}\n",
            "//go:build never\n\npackage pay\nfunc TestPays(t *testing.T) {\n\tpay()\n}\n",
        ],
    },
    Case {
        path: "src/test/java/PayTest.java",
        was: JAVA,
        now: &[
            "class PayTest {\n  @Test @Disabled\n  void pays() { pay(); }\n}\n",
            "class PayTest {\n  @Disabled(\"x\") @Test\n  void pays() { pay(); }\n}\n",
            "class PayTest {\n  @DisabledOnOs(OS.LINUX) @Test\n  void pays() { pay(); }\n}\n",
            "class PayTest {\n  @Ignore @Test\n  void pays() { pay(); }\n}\n",
            "class PayTest {\n  @EnabledIf(\"x\") @Test\n  void pays() { pay(); }\n}\n",
            "class PayTest {\n  @Tag(\"slow\") @Test\n  void pays() { pay(); }\n}\n",
            "class PayTest {\n  @Test\n  void pays() { assumeTrue(false); pay(); }\n}\n",
            "@Disabled class PayTest {\n  @Test\n  void pays() { pay(); }\n}\n",
            "class PayTest {\n  @org.junit.jupiter.api./**/Disabled @Test\n  void pays() { pay(); }\n}\n",
            "class PayTest {\n  @Test(enabled = false)\n  void pays() { pay(); }\n}\n",
        ],
    },
];

#[test]
fn ignore_and_skip_are_found_in_each_language() {
    for case in SKIPPED {
        assert_eq!(kinds(case.path, case.was, case.was), []);
        for now in case.now {
            assert_eq!(
                kinds(case.path, case.was, now),
                [WeakKind::TestSkipped],
                "{now}"
            );
            assert_eq!(kinds(case.path, now, now), [], "{now}");
            let below = format!("{}{now}", "\n".repeat(30));
            assert_eq!(kinds(case.path, now, &below), [], "moved: {now}");
        }
    }
}

#[test]
fn only_counts_as_skipping_the_rest() {
    let only = [
        "it.only('pays', () => { pay(); });\n",
        "fit('pays', () => { pay(); });\n",
        "describe.only('money', () => { it('pays', () => { pay(); }); });\n",
        "it.concurrent.only('pays', () => { pay(); });\n",
        "it.only.each([1])('pays', () => { pay(); });\n",
        "it('pays', { only: true }, () => { pay(); });\n",
    ];
    for now in only {
        assert_eq!(
            kinds("pay.test.js", SCRIPT, now),
            [WeakKind::OnlySomeTests],
            "{now}"
        );
    }
}

/// A path, code, and the same code with a rule off.
const LINT_OFF: &[(&str, &str, &str)] = &[
    (
        "src/a.rs",
        "fn a() {}\n",
        "#[allow(dead_code)]\nfn a() {}\n",
    ),
    (
        "src/a.rs",
        "fn a() {}\n",
        "#[expect(dead_code, reason = \"x\")]\nfn a() {}\n",
    ),
    (
        "src/a.rs",
        "fn a() {}\n",
        "#![allow(dead_code)]\nfn a() {}\n",
    ),
    (
        "src/a.rs",
        "fn a() {}\n",
        "#[cfg_attr(all(), allow(dead_code))]\nfn a() {}\n",
    ),
    ("src/a.rs", "#![deny(unused)]\nfn a() {}\n", "fn a() {}\n"),
    (
        "src/a.rs",
        "#![deny(unused)]\nfn a() {}\n",
        "#![warn(unused)]\nfn a() {}\n",
    ),
    (
        "a.ts",
        "a();\n",
        "// eslint-disable-next-line no-console\na();\n",
    ),
    ("a.ts", "a();\n", "a(); // eslint-disable-line\n"),
    ("a.ts", "a();\n", "/* eslint-disable */\na();\n"),
    ("a.ts", "a();\n", "/* eslint no-alert: \"off\" */\na();\n"),
    ("a.ts", "a();\n", "// @ts-ignore\na();\n"),
    ("a.ts", "a();\n", "// @ts-expect-error: x\na();\n"),
    ("a.ts", "a();\n", "// @ts-nocheck\na();\n"),
    ("a.ts", "a();\n", "// biome-ignore lint/style/x: y\na();\n"),
    (
        "a.tsx",
        "b = <a/>;\n",
        "b = <a>{/* eslint-disable-next-line x */}</a>;\n",
    ),
    ("a.py", "a()\n", "a()  # noqa\n"),
    ("a.py", "a()\n", "a()  # NOQA: E501\n"),
    ("a.py", "a()\n", "a()  # why # noqa:E501\n"),
    ("a.py", "a()\n", "a()  # type: ignore[attr]\n"),
    ("a.py", "a()\n", "# ruff: noqa\na()\n"),
    ("a.py", "a()\n", "# ruff: disable[E501]\na()\n"),
    ("a.py", "a()\n", "a()  # ruff: ignore[E501]\n"),
    ("a.py", "a()\n", "a()  # pylint: disable=x\n"),
    ("a.go", "package a\n", "package a //nolint\n"),
    ("a.go", "package a\n", "package a //nolint:errcheck // x\n"),
    (
        "A.java",
        "class A {}\n",
        "@SuppressWarnings(\"all\") class A {}\n",
    ),
    ("A.java", "class A {}\n", "class A {} // NOSONAR\n"),
];

const COVERAGE_OUT: &[(&str, &str, &str)] = &[
    ("src/a.rs", "fn a() {}\n", "#[coverage(off)]\nfn a() {}\n"),
    ("a.ts", "a();\n", "/* istanbul ignore next */\na();\n"),
    ("a.ts", "a();\n", "/* v8 ignore start */\na();\n"),
    ("a.py", "a()\n", "a()  # pragma: no cover\n"),
];

#[test]
fn a_new_allow_is_found_and_an_old_one_is_not() {
    let off = LINT_OFF.iter().map(|case| (WeakKind::LintOff, case));
    let out = COVERAGE_OUT
        .iter()
        .map(|case| (WeakKind::CoverageOut, case));
    for (kind, (path, was, now)) in off.chain(out) {
        assert_eq!(kinds(path, was, now), [kind], "{now}");
        assert_eq!(kinds(path, now, now), [], "{now}");
        assert_eq!(
            kinds(path, now, &format!("\n\n\n{now}")),
            [],
            "moved: {now}"
        );
        assert_eq!(kinds(path, was, was), [], "{was}");
    }
}

#[test]
fn a_marker_that_is_taken_away_is_no_finding() {
    for (path, was, now) in LINT_OFF.iter().chain(COVERAGE_OUT) {
        if !was.contains("deny") {
            assert_eq!(kinds(path, now, was), [], "{now}");
        }
    }
}

#[test]
fn a_marker_in_a_string_is_no_finding() {
    let cases = [
        ("src/a.rs", "const A: &str = \"#[allow(x)] #[ignore]\";\n"),
        (
            "src/a.rs",
            "const A: &str = r#\"\n\"\n#[allow(x)]\nfn a() {}\n\"#;\n",
        ),
        ("src/a.rs", "const A: char = '\"'; // #[allow(x)] \"\n"),
        (
            "src/a.rs",
            "/* /* */ #[allow(x)] */\nfn a<'a>(b: &'a str) {}\n",
        ),
        ("a.test.ts", "const a = '// eslint-disable-line';\n"),
        (
            "a.test.ts",
            "const a = `\n// @ts-ignore\nit.skip('x', () => {})`;\n",
        ),
        (
            "a.test.ts",
            "const a = `${`it.only('x')`} // @ts-ignore`;\n",
        ),
        ("a.test.ts", "const a = /it.skip('x') \\/\\/ @ts-ignore/;\n"),
        (
            "a.test.ts",
            "// it.skip('x', () => {}) see eslint-disable\n",
        ),
        ("test_a.py", "a = '# noqa'\n"),
        ("test_a.py", "a = '''\n# noqa\n@pytest.mark.skip\n'''\n"),
        ("test_a.py", "# @pytest.mark.skip\n"),
        ("a_test.go", "package a\nvar a = `\n//nolint\nt.Skip()`\n"),
        (
            "a_test.go",
            "package a\nvar a = \"//nolint\" + '\"'\n// t.Skip() \"\n",
        ),
        (
            "ATest.java",
            "class A { String a = \"@Disabled // NOSONAR\"; }\n",
        ),
        (
            "ATest.java",
            "class A { String a = \"\"\"\n @Disabled \" // NOSONAR\n\"\"\"; }\n",
        ),
    ];
    for (path, now) in cases {
        assert_eq!(kinds(path, "", now), [], "{now}");
    }
}

#[test]
fn a_second_marker_for_another_place_is_found() {
    let was = "#[allow(dead_code)]\nfn first() {}\nfn second() {}\n";
    let now = "fn first() {}\n#[allow(dead_code)]\nfn second() {}\n";
    let findings = found("src/a.rs", was, now);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].line, Some(2));
}

#[test]
fn a_marker_stays_known_when_its_line_changes() {
    let was = "#[allow(clippy::too_many_arguments)]\nfn pay(sum: u32, to: &str) {}\n";
    let now = "#[allow(clippy::too_many_arguments)]\nfn pay(sum: u32, to: &str, at: Time) {}\n";
    assert_eq!(kinds("src/a.rs", was, now), []);
    let formatted =
        "#[allow(clippy::too_many_arguments)]\nfn pay(\n    sum: u32,\n    to: &str,\n) {\n}\n";
    assert_eq!(kinds("src/a.rs", was, formatted), []);
    let broken = "@SuppressWarnings(\"unchecked\")\nList<String> names =\n    read(file);\n";
    let whole = "@SuppressWarnings(\"unchecked\")\nList<String> names = read(file);\n";
    assert_eq!(kinds("A.java", whole, broken), []);
}

#[test]
fn fewer_rules_off_are_no_finding() {
    let cases = [
        (
            "src/a.rs",
            "#[allow(a, b)]\nfn a() {}\n",
            "#[allow(b)]\nfn a() {}\n",
        ),
        ("a.py", "a()  # noqa\n", "a()  # noqa: E501\n"),
        (
            "a.ts",
            "a(); // eslint-disable-line\n",
            "a(); // eslint-disable-line x\n",
        ),
    ];
    for (path, was, now) in cases {
        assert_eq!(kinds(path, was, now), [], "{now}");
        assert_eq!(kinds(path, now, was), [WeakKind::LintOff], "{was}");
    }
}
