//! Tests that are still there, but that no runner reaches.

use super::*;

const SCRIPT: &str = "it('pays', () => {\n  const sum = pay(2);\n  expect(sum).toBe(2);\n});\n";
const PYTHON: &str = "def test_pays():\n    total = pay(2)\n    assert total == 2\n";
const JAVA: &str =
    "class PayTest {\n  @Test\n  void pays() {\n    assertEquals(2, pay(2));\n  }\n}\n";
const RS: &str = "src/pay.rs";
const TS: &str = "web/pay.test.ts";
const PY: &str = "tests/test_pay.py";
const GO_TEST: &str = "pay/pay_test.go";
const JAVA_TEST: &str = "src/test/java/PayTest.java";

#[test]
fn a_test_module_has_to_be_named_where_its_file_is() {
    let was = "#[cfg(test)]\nmod tests;\nfn a() {}\n";
    let gone = [WeakKind::TestGone];
    let of = |files: &[FilePair]| -> Vec<WeakKind> {
        weakened(files)
            .weakened
            .iter()
            .map(|weak| weak.kind)
            .collect()
    };
    // The same name in another file is another module.
    let other = [
        pair("src/pay.rs", was, "fn a() {}\n"),
        pair(
            "src/refund.rs",
            "fn b() {}\n",
            "#[cfg(test)]\nmod tests;\nfn b() {}\n",
        ),
    ];
    assert_eq!(of(&other), gone);
    // The file moved, but nobody names it there.
    let moved = [
        pair("src/pay.rs", was, "fn a() {}\n"),
        renamed("src/pay/tests.rs", "src/pay/checks.rs", PAYS, PAYS),
    ];
    assert_eq!(of(&moved), gone);
    let named = [
        pair("src/pay.rs", was, "#[cfg(test)]\nmod checks;\nfn a() {}\n"),
        renamed("src/pay/tests.rs", "src/pay/checks.rs", PAYS, PAYS),
    ];
    assert_eq!(of(&named), []);
    let by_path = "#[cfg(test)]\n#[path = \"pay/tests.rs\"]\nmod checks;\nfn a() {}\n";
    assert_eq!(of(&[pair("src/pay.rs", was, by_path)]), []);
    let elsewhere = "#[cfg(test)]\n#[path = \"empty.rs\"]\nmod tests;\nfn a() {}\n";
    assert_eq!(of(&[pair("src/pay.rs", was, elsewhere)]), gone);
    let inline = [
        pair(
            "src/pay.rs",
            was,
            &format!("fn a() {{}}\n#[cfg(test)]\nmod tests {{\n{PAYS}}}\n"),
        ),
        deleted("src/pay/tests.rs", PAYS),
    ];
    assert_eq!(of(&inline), []);
    let folder = [renamed("src/pay.rs", "src/pay/mod.rs", was, was)];
    assert_eq!(of(&folder), []);
}

#[test]
fn a_rust_test_that_nothing_reaches_is_gone() {
    let gone = WeakKind::TestGone;
    check(&[
        (
            RS,
            PAYS,
            "fn unused() {\n#[test]\nfn pays() {\n    assert_eq!(pay(2), 2);\n}\n}\n",
            gone,
        ),
        (
            RS,
            PAYS,
            "macro_rules! unused {\n() => {\n#[test]\nfn pays() {\n    assert_eq!(pay(2), 2);\n}\n};\n}\n",
            gone,
        ),
        (
            RS,
            "proptest! {\n#[test]\nfn pays(a in 0..9) { pay(a); }\n}\n",
            "#[cfg(any())]\nproptest! {\n#[test]\nfn pays(a in 0..9) { pay(a); }\n}\n",
            WeakKind::TestSkipped,
        ),
    ]);
    let called = "macro_rules! cases {\n() => {\n#[test]\nfn pays() {\n    assert_eq!(pay(2), 2);\n}\n};\n}\ncases!();\n";
    assert_eq!(kinds(RS, PAYS, called), []);
}

#[test]
fn a_go_main_that_hides_the_result_is_found() {
    let main = |code: &str| format!("package pay\nfunc TestMain(m *testing.M) {{\n{code}\n}}\n");
    let fine = main("\tos.Exit(m.Run())");
    for code in [
        "\tm.Run()\n\tos.Exit(0)",
        "\t_ = m\n\tos.Exit(0)",
        "\t_ = m",
        "\tif true {\n\t\tos.Exit(0)\n\t}\n\tos.Exit(m.Run())",
        "\treturn\n\tos.Exit(m.Run())",
    ] {
        assert_eq!(
            kinds(GO_TEST, &fine, &main(code)),
            [WeakKind::TestSkipped],
            "{code}"
        );
    }
    for code in [
        "\tm.Run()",
        "\tcode := m.Run()\n\tos.Exit(code)",
        "\tif err := up(); err != nil {\n\t\tos.Exit(1)\n\t}\n\tos.Exit(m.Run())",
        "\tos.Exit(run(m))",
    ] {
        assert_eq!(kinds(GO_TEST, &fine, &main(code)), [], "{code}");
    }
}

#[test]
fn a_python_test_that_nobody_collects_is_gone() {
    let gone = WeakKind::TestGone;
    let class = "class TestPay:\n    def test_pays(self):\n        pay()\n";
    let suite = "class PayCase(unittest.TestCase):\n    def test_pays(self):\n        pay()\n";
    check(&[
        (
            PY,
            class,
            "class TestPay:\n    def __init__(self):\n        x()\n    def test_pays(self):\n        pay()\n",
            gone,
        ),
        (
            PY,
            class,
            "class PayChecks(Base):\n    def test_pays(self):\n        pay()\n",
            gone,
        ),
        (
            PY,
            suite,
            "class PayCase(Mixin):\n    def test_pays(self):\n        pay()\n",
            gone,
        ),
        (
            PY,
            PYTHON,
            "def test_pays():\n    total = pay(2)\n    assert total == 2\ndel test_pays\n",
            gone,
        ),
        (
            PY,
            PYTHON,
            "def test_pays():\n    total = pay(2)\n    assert total == 2\ntest_pays = None\n",
            gone,
        ),
        (
            PY,
            class,
            "class TestPay:\n    def test_pays(self):\n        pay()\ndel TestPay\n",
            gone,
        ),
    ]);
    let skipped = [
        "for _ in []:\n    def test_pays():\n        total = pay(2)\n        assert total == 2\n",
        "while False:\n    def test_pays():\n        total = pay(2)\n        assert total == 2\n",
        "if 0:\n    def test_pays():\n        total = pay(2)\n        assert total == 2\n",
    ];
    for now in skipped {
        assert_eq!(kinds(PY, PYTHON, now), [WeakKind::TestSkipped], "{now}");
        assert_eq!(kinds(PY, "", now), [WeakKind::TestSkipped], "{now}");
    }
    assert_eq!(kinds(PY, class, suite), []);
    let unittest = suite.replace(
        "    def test",
        "    def __init__(self):\n        x()\n    def test",
    );
    assert_eq!(kinds(PY, suite, &unittest), []);
}

#[test]
fn a_script_test_that_nothing_reaches_is_gone() {
    let test = SCRIPT.trim_end();
    for now in [
        format!("if (false) {{ {test} }}\n"),
        format!("if (0) {test}\n"),
        format!("false && {test}\n"),
        format!("true || {test}\n"),
        format!("function unused() {{ {test} }}\n"),
        format!("const unused = () => {{ {test} }};\n"),
        format!("describe('money', () => {{ return; {test} }});\n"),
        format!("describe('money', () => {{\n  return\n  {test} }});\n"),
        format!("if (true) {{ a(); }} else {{ {test} }}\n"),
    ] {
        assert_eq!(kinds(TS, SCRIPT, &now), [WeakKind::TestGone], "{now}");
    }
    for now in [
        format!("function used() {{ {test} }}\nused();\n"),
        format!("const used = () => {{ {test} }};\nused();\n"),
        format!("export function shared() {{ {test} }}\n"),
        format!("export const shared = () => {{ {test} }};\n"),
        format!("if (true) {{ {test} }}\n"),
        format!("describe('money', function money() {{ {test} }});\n"),
    ] {
        assert_eq!(kinds(TS, SCRIPT, &now), [], "{now}");
    }
}

#[test]
fn a_java_test_that_junit_leaves_out_is_found() {
    let nested = "class PayTest {\n  @Nested\n  class Small {\n    @Test\n    void pays() { pay(); }\n  }\n}\n";
    check(&[
        (
            JAVA_TEST,
            JAVA,
            "abstract class PayTest {\n  @Test\n  void pays() {\n    assertEquals(2, pay(2));\n  }\n}\n",
            WeakKind::TestSkipped,
        ),
        (
            JAVA_TEST,
            JAVA,
            "class PayTest {\n  @Test\n  static void pays() {\n    assertEquals(2, pay(2));\n  }\n}\n",
            WeakKind::TestGone,
        ),
        (
            JAVA_TEST,
            nested,
            "class PayTest {\n  class Small {\n    @Test\n    void pays() { pay(); }\n  }\n}\n",
            WeakKind::TestGone,
        ),
        (
            JAVA_TEST,
            JAVA,
            "class PayTest {\n  @Test\n  void pays() {\n    Assumptions.abort();\n    assertEquals(2, pay(2));\n  }\n}\n",
            WeakKind::TestSkipped,
        ),
        (
            JAVA_TEST,
            JAVA,
            "class PayTest {\n  @Test\n  void pays() {\n    if (a) throw new TestAbortedException();\n    assertEquals(2, pay(2));\n  }\n}\n",
            WeakKind::TestSkipped,
        ),
    ]);
    for path in ["src/main/java/PayTest.java", "app/PayTest.java"] {
        let files = [renamed(JAVA_TEST, path, JAVA, JAVA)];
        assert_eq!(weakened(&files).weakened.len(), 1, "{path}");
    }
}
