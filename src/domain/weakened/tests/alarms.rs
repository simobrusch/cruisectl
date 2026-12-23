//! Ordinary changes. They are no finding, and some are a note.

use super::*;

const TS: &str = "web/pay.test.ts";

#[test]
fn calls_in_production_code_are_no_tests() {
    for now in [
        "const rows = skip(10);\n",
        "skip('header', reader);\n",
        "ctx.skip(5);\n",
        "t.skip(5);\n",
        "test(value, () => { a(); });\n",
        "test('a', b);\n",
        "context.skip('x');\n",
    ] {
        assert_eq!(kinds("src/query.ts", "", now), [], "{now}");
        assert_eq!(kinds("src/query.ts", now, ""), [], "{now}");
    }
    for now in [
        "ctx.skip(5);\n",
        "useQuery(ALL, { skip: true });\n",
        "find({ skip: 10, take: 5 });\n",
    ] {
        assert_eq!(kinds(TS, "", now), [], "{now}");
    }
    assert_eq!(kinds(TS, "test(value, () => { a(); });\n", ""), []);
}

#[test]
fn go_skips_only_through_testing() {
    let test = |code: &str| {
        format!("package pay\nfunc TestPays(t *testing.T) {{\n\tpay()\n\t{code}\n}}\n")
    };
    for code in ["reader.Skip(4)", "dec.Skip()", "flags.Short()"] {
        assert_eq!(kinds("pay_test.go", &test(""), &test(code)), [], "{code}");
    }
    for code in ["t.Skip()", "s.T().Skip()"] {
        assert_eq!(
            kinds("pay_test.go", &test(""), &test(code)),
            [WeakKind::TestSkipped],
            "{code}"
        );
    }
}

#[test]
fn an_exemption_that_moves_with_a_new_name_is_a_note() {
    let cases = [
        (
            "src/a.rs",
            "#[allow(dead_code)]\nfn pay(sum: u8) {}\n",
            "#[allow(dead_code)]\nfn transfer(sum: u8) {}\n",
        ),
        (
            "src/a.rs",
            "#[allow(dead_code)]\npub struct Pay {}\n",
            "#[allow(dead_code)]\npub struct Transfer {}\n",
        ),
        (
            "a.py",
            "class Pay:  # noqa: N801\n    a = 1\n",
            "class Transfer:  # noqa: N801\n    a = 1\n",
        ),
        (
            "A.java",
            "class A {\n  @SuppressWarnings(\"x\")\n  void pay() { a(); }\n}\n",
            "class A {\n  @SuppressWarnings(\"x\")\n  void transfer() { a(); }\n}\n",
        ),
    ];
    for (path, was, now) in cases {
        let judged = weakened(&[pair(path, was, now)]);
        assert_eq!(judged.weakened, [], "{now}");
        assert_eq!(judged.notes.len(), 1, "{now}");
        assert_eq!(judged.notes[0].kind, NoteKind::ExemptionMoved);
    }
    // Both are there, so this is no new name.
    let was = "#[allow(dead_code)]\nfn pay() {}\nfn refund() {}\n";
    let now = "fn pay() {}\n#[allow(dead_code)]\nfn refund() {}\n";
    assert_eq!(kinds("src/a.rs", was, now), [WeakKind::LintOff]);
}

#[test]
fn a_new_group_with_a_condition_is_a_note() {
    let was = "#[test]\nfn pays() { pay(); }\n";
    let group = |name: &str| {
        format!("#[cfg(unix)]\nmod unix {{\n#[test]\nfn {name}() {{ {name}_it(); }}\n}}\n")
    };
    let judged = weakened(&[pair("src/a.rs", was, &format!("{was}{}", group("links")))]);
    assert_eq!(judged.weakened, []);
    assert_eq!(judged.notes.len(), 1);
    assert_eq!(judged.notes[0].kind, NoteKind::NewTestConditional);
    assert_eq!(
        kinds("src/a.rs", was, &group("pays")),
        [WeakKind::TestSkipped]
    );
    let script = "it('pays', () => { pay(); });\n";
    let more = format!(
        "{script}describe.skipIf(win)('unix', () => {{ it('links', () => {{ link(); }}); }});\n"
    );
    assert_eq!(kinds(TS, script, &more), []);
}

#[test]
fn a_part_of_a_word_makes_no_test() {
    for name in ["latest", "attest", "contest_rules"] {
        let was = format!("mod {name};\nfn a() {{}}\n");
        assert_eq!(kinds("src/lib.rs", &was, "fn a() {}\n"), [], "{name}");
    }
    let files = [renamed(
        "src/attestation/Latest.java",
        "src/proof/Latest.java",
        "class A {}\n",
        "class B {}\n",
    )];
    assert_eq!(weakened(&files), Judged::default());
    let was = "class ITEM {\n  void a() { b(); }\n}\n";
    let now = "class ITEM {\n  void a() { assumeSafe(b); }\n}\n";
    for path in ["src/attestation/ITEM.java", "app/Testimonial.java"] {
        assert_eq!(kinds(path, was, now), [], "{path}");
    }
}

#[test]
fn other_quotes_are_the_same_text() {
    let single = "describe('money', () => { it('pays', () => { pay('a'); }); });\n";
    let double = single.replace('\'', "\"");
    assert_eq!(weakened(&[pair(TS, single, &double)]), Judged::default());
    let skipped = "it.skip('pays', () => { pay('a'); });\n";
    assert_eq!(kinds(TS, skipped, &skipped.replace('\'', "`")), []);
    let renamed = "it(\"pays all\", () => { pay(\"a\"); });\n";
    assert_eq!(kinds(TS, "it('pays', () => { pay('a'); });\n", renamed), []);
    let python = "@pytest.mark.skipif(os == 'nt', reason='x')\ndef test_a():\n    a()\n";
    assert_eq!(kinds("test_a.py", python, &python.replace('\'', "\"")), []);
    let lint = "a('b'); // eslint-disable-line x\n";
    assert_eq!(kinds("a.ts", lint, &lint.replace('\'', "\"")), []);
}
