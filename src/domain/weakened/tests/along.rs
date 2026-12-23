//! Code that moves together with the marker for it, and code that doesn't.

use super::*;

const SKIPPED: WeakKind = WeakKind::TestSkipped;
const OFF: WeakKind = WeakKind::LintOff;

fn check(cases: &[(&[FilePair], &[WeakKind])]) {
    let mut wrong = Vec::new();
    for (files, expected) in cases {
        let (kinds, notes) = verdict(files);
        if kinds != *expected || !notes.is_empty() {
            let texts: Vec<_> = files.iter().map(|file| &file.now).collect();
            wrong.push(format!("{expected:?}, not {kinds:?} {notes:?}: {texts:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Tests of Rust with markers of every kind.
const INNER: &str = "use super::*;\n#[test]\n#[ignore]\nfn pays() { assert!(pay(1, 2)); }\n\
    #[test]\n#[cfg(unix)]\nfn buys() { assert!(buy()); }\n#[test]\nfn sells() { assert!(sell()); }\n";

#[test]
fn a_test_module_can_get_its_own_file() {
    let parent = "fn pay() {}\n#[cfg(test)]\nmod tests;\n";
    let was = |inner: &str| format!("fn pay() {{}}\n#[cfg(test)]\nmod tests {{\n{inner}}}\n");
    let allowed = format!("#![allow(clippy::unwrap_used)]\n{INNER}");
    let denied = format!("#![deny(unused)]\n{INNER}");
    let to = |was_inner: &str, inner: &str| {
        [
            pair("src/pay.rs", &was(was_inner), parent),
            created("src/pay/tests.rs", inner),
        ]
    };
    // The format can change with the depth.
    let wide = INNER.replace("pay(1, 2)", "pay(\n    1,\n    2,\n)");
    check(&[
        (&to(INNER, INNER), &[]),
        (&to(&wide, INNER), &[]),
        (&to(&allowed, &allowed), &[]),
        (&to(&denied, &denied), &[]),
        // The harmful twins: something is new, or reaches further.
        (
            &to(
                INNER,
                &INNER.replace("#[test]\nfn sells", "#[test]\n#[ignore]\nfn sells"),
            ),
            &[SKIPPED],
        ),
        (&to(INNER, &format!("#![cfg(unix)]\n{INNER}")), &[SKIPPED]),
        (&to(INNER, &allowed), &[OFF]),
        (
            &to(&allowed, &format!("{allowed}fn more() {{ x.unwrap(); }}\n")),
            &[OFF],
        ),
        (
            &to(INNER, &INNER.replace("cfg(unix)", "cfg(windows)")),
            &[SKIPPED],
        ),
        (
            &to(
                INNER,
                &INNER.replace("{ assert!(pay", "{ prepare(); assert!(pay"),
            ),
            &[SKIPPED],
        ),
    ]);
}

#[test]
fn a_group_can_be_put_around_a_skipped_test() {
    let script = "it.skip('pays', () => { expect(pay()).toBe(1); });\n\
        it('buys', () => { expect(buy()).toBe(1); });\n";
    let group =
        |skip: &str, inner: &str| format!("describe{skip}('money', () => {{\n{inner}}});\n");
    let one = "it('pays', () => { expect(pay()).toBe(1); });\n";
    let rust = "#[test]\n#[ignore]\nfn pays() { assert!(pay()); }\n";
    let python = "import pytest\n@pytest.mark.skip\ndef test_pays():\n    assert pay()\n";
    let class = "import pytest\nclass TestPay:\n    @pytest.mark.skip\n    def test_pays(self):\n        assert pay()\n";
    let ts = |was: &str, now: &str| [pair("a.test.ts", was, now)];
    check(&[
        (&ts(script, &group("", script)), &[]),
        (&ts(&group("", script), script), &[]),
        (
            &[pair("src/a.rs", rust, &format!("mod slow {{\n{rust}}}\n"))],
            &[],
        ),
        (
            &[pair("src/a.rs", &format!("mod slow {{\n{rust}}}\n"), rust)],
            &[],
        ),
        (&[pair("test_a.py", python, class)], &[]),
        (&[pair("test_a.py", class, python)], &[]),
        // All of its tests were skipped before.
        (
            &ts(&group(".skip", one), &one.replace("it(", "it.skip(")),
            &[],
        ),
        // `buys` ran before.
        (&ts(script, &group(".skip", script)), &[SKIPPED]),
        (
            &ts(
                script,
                &group("", &script.replace("it('buys", "it.skip('buys")),
            ),
            &[SKIPPED],
        ),
    ]);
}

#[test]
fn a_skipped_group_can_move_to_another_file() {
    let test = |name: &str| format!("it('{name}', () => {{ expect({name}()).toBe(1); }});\n");
    let skipped = |inner: &str| format!("describe.skip('money', () => {{\n{inner}}});\n");
    let (pays, buys) = (test("pays"), test("buys"));
    let was = format!("{}{buys}", skipped(&pays));
    let to = |a: &str, b: &str| [pair("a.test.ts", &was, a), created("b.test.ts", b)];
    let go = "package a\nfunc TestPays(t *testing.T) { t.Error(pay()) }\n";
    let unix = format!("//go:build unix\n\n{go}");
    check(&[
        (&to(&buys, &skipped(&pays)), &[]),
        (&to("", &skipped(&format!("{pays}{buys}"))), &[SKIPPED]),
        (
            &[deleted("a_test.go", &unix), created("b_test.go", &unix)],
            &[],
        ),
        (
            &[deleted("a_test.go", go), created("b_test.go", &unix)],
            &[SKIPPED],
        ),
    ]);
}

#[test]
fn a_test_that_runs_alone_may_only_move_with_its_whole_file() {
    let only = "it.only('pays', () => { expect(pay()).toBe(1); });\n";
    let other = "it('buys', () => { expect(buy()).toBe(1); });\n";
    let both = format!("{only}{other}");
    check(&[
        (
            &[deleted("a.test.ts", &both), created("b.test.ts", &both)],
            &[],
        ),
        (
            &[
                pair("a.test.ts", only, "x();\n"),
                pair("b.test.ts", other, &both),
            ],
            &[WeakKind::OnlySomeTests],
        ),
    ]);
}

#[test]
fn an_exemption_moves_with_its_code() {
    let rust = "#[allow(dead_code)]\nfn pay(sum: u8) -> u8 {\n    sum\n}\n";
    let java =
        "class A {\n  @SuppressWarnings(\"unchecked\")\n  void pay() { a(); }\n  void b() {}\n}\n";
    let cases = [
        ("rs", rust, "fn other() {}\n", OFF),
        ("py", "assert_it(1)  # noqa: S101\n", "x = 1\n", OFF),
        ("ts", "// @ts-ignore\npay(1);\n", "buy(1);\n", OFF),
        (
            "ts",
            "/* eslint-disable x */\npay(1);\nbuy(2);\n/* eslint-enable x */\n",
            "sell(1);\n",
            OFF,
        ),
        (
            "py",
            "def pay():  # pragma: no cover\n    a()\n",
            "x = 1\n",
            WeakKind::CoverageOut,
        ),
        ("java", java, "class B {}\n", OFF),
    ];
    for (end, code, rest, kind) in cases {
        let (a, b) = (format!("src/a.{end}"), format!("src/b.{end}"));
        let was = format!("{code}{rest}");
        let moved = [pair(&a, &was, rest), created(&b, code)];
        assert_eq!(verdict(&moved), (vec![], vec![]), "{code}");
        let into = [
            pair(&a, &was, rest),
            pair(&b, rest, &format!("{rest}{code}")),
        ];
        assert_eq!(verdict(&into), (vec![], vec![]), "{code}");
        // A copy exempts more code than before.
        let copied = [pair(&a, &was, &was), created(&b, code)];
        assert_eq!(verdict(&copied).0, [kind], "{code}");
        // The code is still there, but without the marker.
        let bare: String = was
            .lines()
            .filter(|line| {
                !["#[", "//", "/*", "  @"]
                    .iter()
                    .any(|it| line.starts_with(it))
            })
            .map(|line| line.split("  #").next().unwrap_or("").to_string() + "\n")
            .collect();
        let left = [pair(&a, &was, &bare), created(&b, code)];
        assert_eq!(verdict(&left).0, [kind], "{code}");
        let twice = [
            pair(&a, &was, rest),
            created(&b, code),
            created(&format!("src/c.{end}"), code),
        ];
        assert_eq!(verdict(&twice).0, [kind], "{code}");
    }
    let other = rust.replace("    sum", "    sum.unwrap()");
    let changed = [pair("src/a.rs", rust, ""), created("src/b.rs", &other)];
    assert_eq!(verdict(&changed).0, [OFF]);
}
