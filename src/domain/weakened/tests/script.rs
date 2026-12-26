use super::*;

const PATH: &str = "web/pay.test.tsx";

#[test]
fn a_test_is_found_in_every_form() {
    let tests = [
        "it('pays', () => { pay(); });",
        "test(\"pays\", async function () { pay(); });",
        "test.concurrent('pays', () => { pay(); });",
        "it.each([[1], [2]])('pays %i', (sum) => { pay(sum); });",
        "it.each`a\n${1}\n`('pays $a', ({ a }) => { pay(a); });",
        "it(`pays ${sum}`, () => { pay(sum); });",
        "it(name, () => { pay(); });",
    ];
    for test in tests {
        assert_eq!(kinds(PATH, test, "pay();"), [WeakKind::TestGone], "{test}");
        assert_eq!(
            kinds(PATH, test, &format!("describe('a', () => {{ {test} }});")),
            []
        );
    }
}

#[test]
fn other_calls_are_no_tests() {
    let now = "if (/a/.test('b')) { x.test('c', 1); }\nquery.skip(10).only('id');\ntest.beforeEach(() => {});\n";
    assert_eq!(kinds(PATH, now, ""), []);
    assert_eq!(kinds("src/query.ts", "", now), []);
}

#[test]
fn markup_does_not_confuse_the_scan() {
    let was = "it('a', () => { render(<p>Don't {`x`} / {y}</p>); });\nit('b', () => { b(); });\n";
    let findings = found(
        PATH,
        was,
        "it('a', () => { render(<p>Don't {`x`} / {y}</p>); });\n",
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].was, "it('b', () => { b(); });");
    let link =
        "it('a', () => { render(<a>https://example.org</a>); });\nit('b', () => { b(); });\n";
    assert_eq!(kinds(PATH, link, link), []);
}

#[test]
fn a_line_break_of_its_own_ends_a_comment() {
    let now = "// here\u{2028}it.skip('pays', () => { pay(); });\n";
    let was = "it('pays', () => { pay(); });\n";
    assert_eq!(kinds(PATH, was, now), [WeakKind::TestSkipped]);
}

#[test]
fn a_test_of_types_expects_errors() {
    let now = "// @ts-expect-error a number is no name\nname(1);\n";
    assert_eq!(kinds("name.test-d.ts", "", now), []);
    assert_eq!(kinds("name.test.ts", "", now), [WeakKind::LintOff]);
}

#[test]
fn a_rule_stays_the_same_when_its_plugin_changes() {
    let was = "a(); // eslint-disable-line old-plugin/no-a\n";
    let now = "a(); // oxlint-disable-line plugin/no-a\n";
    assert_eq!(kinds("a.ts", was, now), []);
    let other = "a(); // eslint-disable-line old-plugin/no-b\n";
    let findings = found("a.ts", was, other);
    assert_eq!(findings[0].was, "eslint-disable-line old-plugin/no-a");
}
