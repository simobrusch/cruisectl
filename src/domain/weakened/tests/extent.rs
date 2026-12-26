//! A test that is gone is shown whole, and nothing that is still there.

use super::*;

/// What the finding shows of the test between these two texts.
fn shown(path: &str, before: &str, test: &str, after: &str) -> String {
    let was = format!("{before}{test}{after}");
    let gone = found(path, &was, &format!("{before}{after}"));
    let [gone] = &gone[..] else {
        panic!("one finding, not {gone:?}");
    };
    assert_eq!(gone.kind, WeakKind::TestGone);
    gone.was.clone()
}

fn is_exact(path: &str, before: &str, tests: &[&str], after: &str) {
    for test in tests {
        assert_eq!(shown(path, before, test, after), *test);
    }
}

#[test]
fn rust() {
    let tests = [
        "#[test]\nfn pays() {\n    assert_eq!(pay(), 1);\n}",
        "#[tokio::test(\n    flavor = \"multi_thread\"\n)]\n#[should_panic]\npub async fn pays() { assert!(b[0]); }",
        "#[test] fn pays() { assert!(b()) }",
        "#[test]\npub\nfn pays() { assert!(b()) }",
    ];
    let before =
        "//! All about paying.\nuse a::b;\n\n#[test]\nfn other() { assert!(c()); }\n\n// Helpers\n";
    let after = "\n\n/// Pays.\npub fn pay() -> u32 {\n    1\n}\n";
    is_exact("src/a.rs", before, &tests, after);
    is_exact("src/a.rs", "", &tests, after);
    let around = "mod tests { #[test] fn other() { assert!(c()); } ";
    is_exact("src/a.rs", around, &tests, " fn b() {} }");
}

#[test]
fn python() {
    let tests = [
        "def test_pay():\n    assert pay() == 1",
        "@pytest.mark.parametrize(\n    \"a\",\n    [1, 2],\n)\n@slow\nasync def test_pay(a):\n    assert pay(a) == {\n        1: 2,\n    }",
    ];
    let before = "import pytest\nx = [1]\n\n# Helpers\n";
    let after = "\n\n\ndef pay(a):\n    return 1\n";
    is_exact("tests/test_a.py", before, &tests, after);
    for other in [
        "x = a @ b\n",
        "@slow\ndef pay(a): pass\n",
        "@slow\ndef pay(a):\n    b\n",
    ] {
        is_exact("tests/test_a.py", other, &tests, after);
    }
    let inside = "class TestA:\n    def test_b(self):\n        assert b()\n\n    ";
    let test = "def test_pay(self):\n        assert pay() == 1";
    is_exact(
        "tests/test_a.py",
        inside,
        &[test],
        "\n\n    def pay(self):\n        pass\n",
    );
}

#[test]
fn java() {
    let tests = [
        "@Test\n    void pays() {\n        assertEquals(1, pay());\n    }",
        "@ParameterizedTest\n    @ValueSource(\n        ints = {1, 2}\n    )\n    public\n    void pays(int a) throws Exception { assertEquals(1, pay(a)); }",
        "@Test void pays() { assertEquals(1, pay()); }",
        "@Test\n    public abstract void pays(int a);",
    ];
    let before = "class PayTest {\n    int a = 1;\n    @Test\n    void other() { assertTrue(b()); }\n\n    // Helpers\n    ";
    let after = "\n\n    @Override\n    int pay() {\n        return 1;\n    }\n}\n";
    is_exact("src/test/java/PayTest.java", before, &tests, after);
}

#[test]
fn go() {
    let test = "func TestPay(t *testing.T) {\n\tif pay() != 1 {\n\t\tt.Fatal()\n\t}\n}";
    let before = "package a\n\nimport \"testing\"\n\n// Helpers\n";
    let after = "\n\nfunc pay() int {\n\treturn 1\n}\n";
    is_exact("a_test.go", before, &[test], after);
    let before = format!("{before}func TestAll(t *testing.T) {{\n\tx := pay()\n\t");
    let part = "t.Run(\"one\", func(t *testing.T) {\n\t\tif x != 1 {\n\t\t\tt.Fatal()\n\t\t}\n\t})";
    let after = "\n\tif x != 2 {\n\t\tt.Fatal()\n\t}\n}\n";
    is_exact("a_test.go", &before, &[part], after);
}

#[test]
fn script() {
    let tests = [
        "it('pays', () => {\n    expect(pay()).toBe(1);\n  });",
        "it('pays', async () => {\n    expect(pay()).toBe(1);\n  },\n  )",
        "test.each([\n    [1],\n  ])('pays %d', (a) => { expect(pay(a)).toBe(1); });",
    ];
    let before = "import { pay } from './pay';\nconst x = b()\ndescribe('all', () => {\n  it('other', () => { expect(c()).toBe(1); });\n  // Helpers\n  ";
    let after = "\n  function b() {\n    return 1;\n  }\n});\nfoo();\n";
    is_exact("a.test.js", before, &tests, after);
    let one_line = "describe('all', () => { it('other', () => { expect(c()).toBe(1); }); ";
    is_exact("a.test.js", one_line, &tests[..1], " });");
    let no_end = "it('pays', () => { expect(pay()).toBe(1); })";
    is_exact("a.test.js", one_line, &[no_end], " })");
}

/// What else was in it can be in another file now.
#[test]
fn of_a_deleted_file_only_the_tests_are_shown() {
    let pays = "#[test]\nfn pays() { assert!(pay()); }";
    let fails = "#[test]\nfn fails() { assert!(fail()); }";
    let helper = "fn pay() -> bool { true }";
    let files = [
        deleted("tests/a.rs", &format!("{pays}\n{helper}\n{fails}\n")),
        created("tests/b.rs", helper),
    ];
    let gone = weakened(&files).weakened;
    assert_eq!(gone[0].was, format!("{pays}\n\n{fails}"));

    // The parts of a test are in its text already.
    let part = "t.Run(\"one\", func(t *testing.T) { if x != 1 { t.Fatal() } })";
    let test = format!("func TestAll(t *testing.T) {{\n\tx := pay()\n\t{part}\n}}");
    let gone = weakened(&[deleted("a_test.go", &format!("package a\n\n{test}\n"))]);
    assert_eq!(gone.weakened[0].was, test);
}
