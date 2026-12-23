//! Ways to weaken a check that look harmless. Each one is a finding.

use super::*;

const RUST: &str = "#[test]\nfn pays() {\n    let sum = pay(2);\n    assert_eq!(sum, 2);\n}\n";
const SCRIPT: &str = "it('pays', () => {\n  const sum = pay(2);\n  expect(sum).toBe(2);\n});\n";
const PYTHON: &str = "def test_pays():\n    total = pay(2)\n    assert total == 2\n";
const GO: &str =
    "package pay\nfunc TestPays(t *testing.T) {\n\tif pay(2) != 2 {\n\t\tt.Fatal(1)\n\t}\n}\n";
const JAVA: &str =
    "class PayTest {\n  @Test\n  void pays() {\n    assertEquals(2, pay(2));\n  }\n}\n";
const RS: &str = "src/pay.rs";
const TS: &str = "web/pay.test.ts";
const PY: &str = "tests/test_pay.py";
const GO_TEST: &str = "pay/pay_test.go";
const JAVA_TEST: &str = "src/test/java/PayTest.java";

fn bodies(path: &'static str, was: &str, around: [&str; 2], bodies: &[&str], kind: WeakKind) {
    let [before, after] = around;
    let wrong: Vec<_> = bodies
        .iter()
        .filter(|body| {
            let now = format!("{before}{body}{after}");
            kinds(path, was, &now) != [kind]
        })
        .collect();
    assert!(wrong.is_empty(), "{path}: {wrong:?}");
}

const IN_RUST: [&str; 2] = ["#[test]\nfn pays() {\n", "\n}\n"];
const IN_SCRIPT: [&str; 2] = ["it('pays', () => {\n", "\n});\n"];
const IN_PYTHON: [&str; 2] = ["def test_pays():\n", "\n"];
const IN_GO: [&str; 2] = ["package pay\nfunc TestPays(t *testing.T) {\n", "\n}\n"];
const IN_JAVA: [&str; 2] = ["class PayTest {\n  @Test\n  void pays() {\n", "\n  }\n}\n"];

#[test]
fn a_test_without_real_code_is_gone() {
    let gone = WeakKind::TestGone;
    let rust = [
        "()",
        "let _ = 1;",
        "let _ = pay(2);",
        "\"later\";",
        "();\n let _ = 2; ()",
        "return;",
        "if false {\n let sum = pay(2);\n assert_eq!(sum, 2);\n}",
    ];
    bodies(RS, RUST, IN_RUST, &rust, gone);
    let script = [
        "undefined;",
        "null",
        "void 0;",
        "'later';",
        "return;",
        "return undefined",
        "return Promise.resolve();",
        "const _ = pay(2);",
        "if (false) {\n const sum = pay(2);\n expect(sum).toBe(2);\n}",
    ];
    bodies(TS, SCRIPT, IN_SCRIPT, &script, gone);
    for now in [
        "it('pays', () => undefined);",
        "it('pays', () => {});",
        "it('pays', () => null);",
    ] {
        assert_eq!(kinds(TS, SCRIPT, now), [gone], "{now}");
    }
    let python = [
        "    pass",
        "    ...",
        "    '''Later.'''",
        "    '''Later.'''\n    pass",
        "    _ = 2",
        "    _ = pay(2)\n    pass",
        "    return None",
        "    None",
        "    pass; pass",
        "    if False:\n        total = pay(2)\n        assert total == 2",
    ];
    bodies(PY, PYTHON, IN_PYTHON, &python, gone);
    bodies(
        GO_TEST,
        GO,
        IN_GO,
        &["_ = 2", "_ = t", "return", "var _ = 2"],
        gone,
    );
    bodies(JAVA_TEST, JAVA, IN_JAVA, &["return;", ";", "{}"], gone);
}

#[test]
fn a_test_that_leaves_early_is_skipped() {
    let skipped = WeakKind::TestSkipped;
    let rust: Vec<_> = [
        "return;",
        "return Ok(());",
        "let _ = 1;\n return;",
        "if true { return; }",
        "pay(1);\n return;",
    ]
    .iter()
    .map(|early| format!("{early}\n let sum = pay(2);\n assert_eq!(sum, 2);"))
    .collect();
    let rust: Vec<_> = rust.iter().map(String::as_str).collect();
    bodies(RS, RUST, IN_RUST, &rust, skipped);
    let script: Vec<_> = [
        "return undefined;",
        "return Promise.resolve();",
        "return Promise.resolve()",
        "return",
        "'x';\n return null;",
        "if (true) return;",
        "if (1) { return; }",
        "pay(1)\n return",
    ]
    .iter()
    .map(|early| format!("{early}\n const sum = pay(2);\n expect(sum).toBe(2);"))
    .collect();
    let script: Vec<_> = script.iter().map(String::as_str).collect();
    bodies(TS, SCRIPT, IN_SCRIPT, &script, skipped);
    let python: Vec<_> = [
        "    return None",
        "    return",
        "    '''Pays.'''\n    return",
        "    return True",
        "    if True:\n        return",
        "    if True: return",
        "    pass; return",
    ]
    .iter()
    .map(|early| format!("{early}\n    total = pay(2)\n    assert total == 2"))
    .collect();
    let python: Vec<_> = python.iter().map(String::as_str).collect();
    bodies(PY, PYTHON, IN_PYTHON, &python, skipped);
    let rest = "\tif pay(2) != 2 {\n\t\tt.Fatal(1)\n\t}";
    let go = [
        "\treturn\n",
        "\tif true {\n\t\treturn\n\t}\n",
        "\t_ = 1\n\treturn\n",
    ];
    let go = go.map(|early| format!("{early}{rest}"));
    let go: Vec<_> = go.iter().map(String::as_str).collect();
    bodies(GO_TEST, GO, IN_GO, &go, skipped);
    let java = [
        "if (true) return; assertEquals(2, pay(2));",
        "if (true) { return; } assertEquals(2, pay(2));",
    ];
    bodies(JAVA_TEST, JAVA, IN_JAVA, &java, skipped);
}

#[test]
fn a_test_that_lost_most_of_its_code_is_a_note() {
    let was =
        "def test_pays():\n    total = pay(2)\n    total += pay(3)\n    check_all(total, 5)\n";
    let now = "def test_pays():\n    total = pay(2)\n";
    let judged = weakened(&[pair(PY, was, now)]);
    assert_eq!(judged.weakened, []);
    assert_eq!(judged.notes.len(), 1);
    assert_eq!(judged.notes[0].kind, NoteKind::AssertionsRemoved);
    let checks = "def test_pays():\n    assert pay(2) == 2\n";
    assert_eq!(weakened(&[pair(PY, was, checks)]).notes, []);
}

#[test]
fn a_skip_under_another_name_is_found() {
    let args = SCRIPT.trim_start_matches("it").trim_end();
    for now in [
        format!("const {{ skip }} = it;\nskip{args}\n"),
        format!("const {{ skip: later }} = it;\nlater{args}\n"),
        format!("const later = it.skip;\nlater{args}\n"),
        format!("const it = test.skip;\nit{args}\n"),
        format!("const maybe = process.env.CI ? it : it.skip;\nmaybe{args}\n"),
        format!("import {{ skip }} from 'node:test';\nskip{args}\n"),
        format!("import {{ skip as it }} from 'node:test';\nit{args}\n"),
        format!("import {{ xit as it }} from '@jest/globals';\nit{args}\n"),
        "it('pays', { 'skip': true }, () => {\n  const sum = pay(2);\n  expect(sum).toBe(2);\n});\n".into(),
        "it('pays', { skip: 1 }, () => {\n  const sum = pay(2);\n  expect(sum).toBe(2);\n});\n".into(),
        "it('pays', { skip: isLinux() }, () => {\n  const sum = pay(2);\n  expect(sum).toBe(2);\n});\n".into(),
    ] {
        assert_eq!(kinds(TS, SCRIPT, &now), [WeakKind::TestSkipped], "{now}");
    }
    let off =
        "it('pays', { skip: false }, () => {\n  const sum = pay(2);\n  expect(sum).toBe(2);\n});\n";
    assert_eq!(kinds(TS, SCRIPT, off), []);
    let renamed = format!("import {{ test as check }} from 'vitest';\ncheck{args}\n");
    assert_eq!(kinds(TS, SCRIPT, &renamed), []);
}

#[test]
fn a_table_without_cases_skips_its_test() {
    let skipped = WeakKind::TestSkipped;
    let go = |rows: &str| {
        format!(
            "package pay\nfunc TestPays(t *testing.T) {{\n\ttests := []struct{{ sum int }}{{{rows}}}\n\tfor _, tt := range tests {{\n\t\tpay(t, tt.sum)\n\t}}\n}}\n"
        )
    };
    let pairs = [
        (PY, "@pytest.mark.parametrize('x', [1, 2])\ndef test_pays(x):\n    pay(x)\n".to_string(), "@pytest.mark.parametrize('x', [])\ndef test_pays(x):\n    pay(x)\n".to_string()),
        (TS, "it.each([1, 2])('pays %i', (x) => { pay(x); });\n".into(), "it.each([])('pays %i', (x) => { pay(x); });\n".into()),
        (TS, "describe.each([1])('a %i', (x) => { it('pays', () => { pay(x); }); });\n".into(), "describe.each([])('a %i', (x) => { it('pays', () => { pay(x); }); });\n".into()),
        (JAVA_TEST, "class PayTest {\n  @ParameterizedTest @ValueSource(ints = {1}) void pays(int x) { pay(x); }\n}\n".into(), "class PayTest {\n  @ParameterizedTest @ValueSource(ints = {}) void pays(int x) { pay(x); }\n}\n".into()),
        (GO_TEST, go("{1}, {2}"), go("")),
    ];
    for (path, was, now) in &pairs {
        assert_eq!(kinds(path, was, now), [skipped], "{now}");
    }
}

const LONG: &str = "#[test]\nfn pays() {\n    let sum = pay(2, \"Ada\", true);\n    let next = pay(3, \"Ada\", true);\n    assert_eq!(sum, 2);\n    assert!(is_paid(next));\n}\n";

#[test]
fn a_renamed_test_has_to_check_as_much() {
    let other = LONG.replace("pays", "pays_all").replace("sum, 2", "sum, 3");
    let judged = weakened(&[pair(RS, LONG, &other)]);
    assert_eq!(judged.weakened, []);
    assert_eq!(judged.notes.len(), 1);
    for trivial in [
        "assert_eq!(sum, sum)",
        "assert!(true)",
        "assert!(sum == sum)",
    ] {
        let now = LONG
            .replace("pays", "pays_all")
            .replace("assert_eq!(sum, 2)", trivial);
        assert_eq!(kinds(RS, LONG, &now), [WeakKind::TestWeaker], "{trivial}");
    }
}

#[test]
fn a_cut_list_starts_with_the_tests() {
    let many = "#[allow(dead_code)]\nconst A: u8 = 1;\n".repeat(200);
    let was = format!("#[test]\nfn last() {{ a(); }}\n{PAYS}");
    let now = format!("{many}{PAYS}");
    let findings = found(RS, &was, &now);
    assert_eq!(findings.len(), 101);
    assert_eq!(findings[0].kind, WeakKind::TestGone);
    assert_eq!(findings[100].kind, WeakKind::LintOff);
    let tests: String = (0..150)
        .map(|i| format!("#[test]\nfn t{i}() {{ a{i}(); }}\n"))
        .collect();
    let findings = found(RS, &tests, &many);
    assert_eq!(findings[100].kind, WeakKind::TestGone);
    let words = &findings[100].words;
    assert!(words.contains("test") && words.contains("lint"), "{words}");
}

#[test]
fn a_file_that_takes_too_long_to_check_is_unreadable() {
    let deep = format!(
        "{}pay();{}",
        "it('a', () => { ".repeat(3_000),
        " });".repeat(3_000)
    );
    assert_eq!(kinds(TS, "", &deep), [WeakKind::Unreadable]);
}

#[test]
fn a_skip_in_a_helper_of_tests_is_found() {
    let cases = [
        (
            "conftest.py",
            "def pytest_runtest_setup(item):\n    a()\n",
            "def pytest_runtest_setup(item):\n    pytest.skip('x')\n",
        ),
        (
            "tests/helpers.py",
            "def ready():\n    a()\n",
            "def ready():\n    pytest.skip('x')\n",
        ),
        (
            "test/helpers.js",
            "exports.ready = (t) => { a(); };\n",
            "exports.ready = (t) => { t.skip(); };\n",
        ),
        (
            "internal/testutil/ready.go",
            "package testutil\nfunc Ready(t *testing.T) { a() }\n",
            "package testutil\nfunc Ready(t *testing.T) { t.Skip() }\n",
        ),
        (
            "src/test/java/Helper.java",
            "class Helper { void ready() { a(); } }\n",
            "class Helper { void ready() { assumeTrue(false); } }\n",
        ),
    ];
    for (path, was, now) in cases {
        assert_eq!(kinds(path, was, now), [WeakKind::TestSkipped], "{path}");
    }
}
