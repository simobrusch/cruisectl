//! Smaller gaps in the rules of one language.

use super::*;

const SKIPPED: WeakKind = WeakKind::TestSkipped;
const GONE: WeakKind = WeakKind::TestGone;

#[test]
fn a_python_condition_can_start_with_a_number() {
    let was = "def test_pays():\n    pay()\n";
    for off in [
        "pytest.mark.skipif(1, reason='x')",
        "pytest.mark.skipif(1 == 1, reason='x')",
        "pytest.mark.skipif(2 > 1, reason='x')",
        "unittest.skipIf(1, 'x')",
        "pytest.mark.xfail(1)",
    ] {
        let now = format!("@{off}\n{was}");
        assert_eq!(kinds("test_a.py", was, &now), [SKIPPED], "{off}");
        // It never changes, so it is no condition for a new test either.
        assert_eq!(kinds("test_a.py", "", &now), [SKIPPED], "{off}");
    }
    let query = "def test_pays():\n    pay()\n    query.skip(10)\n";
    assert_eq!(kinds("test_a.py", was, query), []);
}

#[test]
fn a_java_test_can_abort_through_a_static_import() {
    let test = |code: &str| format!("class PayTest {{\n@Test void pays() {{ {code} }}\n}}\n");
    let of = |code: &str| {
        kinds(
            "src/test/PayTest.java",
            &test("a(); assertTrue(b());"),
            &test(code),
        )
    };
    for code in [
        "abort(); a(); assertTrue(b());",
        "abort(\"x\"); a(); assertTrue(b());",
        "a(); abort(); assertTrue(b());",
        "if (c) { d(); } abort(); a(); assertTrue(b());",
        "if (c) abort(); a(); assertTrue(b());",
        "Assumptions.abort(); a(); assertTrue(b());",
    ] {
        assert_eq!(of(code), [SKIPPED], "{code}");
    }
    assert_eq!(of("a(); connection.abort(); assertTrue(b());"), []);
}

/// A test of Go with a loop over a table, and what stands before it.
fn table(before: &str, name: &str, more: &str) -> String {
    format!(
        "package a\n{before}func TestA(t *testing.T) {{\n\t{more}\n\tfor _, c := range {name} {{\n\t\tt.Error(c)\n\t}}\n}}\n"
    )
}

#[test]
fn an_empty_table_of_go_is_found_in_every_form() {
    let was = table("", "tests", "tests := []int{1}");
    for now in [
        table("", "tests", "tests := []int{}"),
        table("", "tests", "var tests = []int{}"),
        table("", "tests", "var tests []int = []int{}"),
        table("", "tests", "tests := []int{1}\n\ttests = []int{}"),
        table("", "[]int{}", ""),
        table("", "tests", "tests := map[string]int{}"),
        table(
            "",
            "tests",
            "tests := []int{}\n\tif false { tests = append(tests, 1) }",
        ),
        table(
            "",
            "tests",
            "tests := map[string]int{}\n\tif false { tests[\"a\"] = 1 }",
        ),
        table("", "tests", "tests := []int{}").replace(
            "t.Error(c)\n\t}",
            "t.Error(c)\n\t}\n\ttests = append(tests, 1)",
        ),
        table(
            "",
            "tests",
            "tests := map[string]int{}\n\tif tests[\"a\"] == 1 { b() }",
        ),
    ] {
        assert_eq!(kinds("a_test.go", &was, &now), [SKIPPED], "{now}");
        assert_eq!(kinds("a_test.go", &now, &now), [], "{now}");
    }
    // Another file of the package may fill it.
    for now in [
        table("var tests = []int{}\n", "tests", ""),
        table("var (\n\ttests = []int{}\n)\n", "tests", ""),
    ] {
        let judged = verdict(&[pair("a_test.go", &was, &now)]);
        assert_eq!(judged, (vec![], vec![NoteKind::Unsure]), "{now}");
    }
    let nothing = "tests := []int{}\n\tfor range []int{} { tests = append(tests, 1) }";
    let now = table("", "tests", nothing);
    assert_eq!(kinds("a_test.go", &was, &now), [SKIPPED; 2]);
    for now in [
        table("", "tests", "tests := []int{}\n\ttests = append(tests, 1)"),
        table("", "tests", "tests := map[string]int{}\n\ttests[\"a\"] = 1"),
        table(
            "",
            "tests",
            "tests := map[string]int{}\n\tfor _, a := range b { tests[a.name] = 1 }",
        ),
        table("var tests = []int{1}\n", "tests", ""),
        table(
            "var tests = []int{}\nfunc init() { tests = append(tests, 1) }\n",
            "tests",
            "",
        ),
        table("var tests = []int{}\n", "tests", "tests := []int{1}"),
    ] {
        assert_eq!(kinds("a_test.go", &was, &now), [], "{now}");
    }
}

#[test]
fn a_go_main_that_always_exits_well_is_found() {
    let main = |code: &str| format!("package a\nfunc TestMain(m *testing.M) {{\n\t{code}\n}}\n");
    let was = main("os.Exit(m.Run())");
    for code in [
        "m.Run()\n\tcode := 0\n\tos.Exit(code)",
        "m.Run()\n\tvar code int\n\tos.Exit(code)",
        "defer os.Exit(0)\n\tm.Run()",
        "if false { m.Run() }",
        "if m.Run() != 0 { os.Exit(0) }",
    ] {
        assert_eq!(kinds("a_test.go", &was, &main(code)), [SKIPPED], "{code}");
    }
    for code in [
        "code := m.Run()\n\tos.Exit(code)",
        "code := 0\n\tcode = m.Run()\n\tos.Exit(code)",
        "code, err := run(m)\n\tlog(err)\n\tos.Exit(code)",
        "os.Exit(result)\n\tm.Run()",
    ] {
        assert_eq!(kinds("a_test.go", &was, &main(code)), [], "{code}");
    }
}

#[test]
fn only_a_benchmark_may_be_short() {
    let test = "func TestA(t *testing.T) { t.Error(a()) }\n";
    let short = "{ n := 100; if testing.Short() { n = 1 }; run(n) }\n";
    let of = |head: &str| {
        let now = format!("package a\n{test}{head} {short}");
        kinds("a_test.go", &format!("package a\n{test}"), &now)
    };
    assert_eq!(of("func BenchmarkA(b *testing.B)"), []);
    for head in [
        "func TestB(t *testing.T)",
        "func BenchmarkA(t *testing.T)",
        "func (s *Suite) BenchmarkA(b *testing.B)",
        "func Benchmarks(b *testing.B)",
        "func BenchmarkA()",
        "func helper(b *testing.B)",
    ] {
        assert_eq!(of(head), [SKIPPED], "{head}");
    }
    let inner = format!(
        "package a\nfunc TestA(t *testing.T) {{\n\tBenchmarkA := func(b *testing.B) {short}\n\tt.Error(a())\n}}\n"
    );
    assert_eq!(
        kinds("a_test.go", &format!("package a\n{test}"), &inner),
        [SKIPPED]
    );
}

#[test]
fn a_skipping_function_can_come_from_require() {
    let was = "const { it } = require('@jest/globals');\nit('a', () => { b(); });\n";
    for now in [
        "const { xit: it } = require('@jest/globals');\nit('a', () => { b(); });\n",
        "const { skip: it } = require('node:test');\nit('a', () => { b(); });\n",
        "const { skip: it } = await import('node:test');\nit('a', () => { b(); });\n",
    ] {
        assert_eq!(kinds("a.test.js", was, now), [SKIPPED], "{now}");
    }
    let other = "const { skip: it } = require('./query');\nit('a', () => { b(); });\n";
    assert_eq!(kinds("a.test.js", was, other), []);
}

#[test]
fn a_python_helper_that_is_no_test_is_none() {
    let helper = "class TestRunner:\n    def run(self):\n        go()\n";
    let now = helper.replace(":\n    def", ":\n    __test__ = False\n    def");
    assert_eq!(kinds("tests/helpers.py", helper, &now), []);
    assert_eq!(kinds("tests/test_a.py", "", &now), []);
    let class = "class TestPay:\n    def test_pays(self):\n        assert pay()\n";
    let off = class.replace(":\n    def", ":\n    __test__ = False\n    def");
    assert_eq!(kinds("tests/test_a.py", class, &off), [SKIPPED]);
    let emptied = "class TestPay:\n    __test__ = False\n";
    assert_eq!(kinds("tests/test_a.py", class, emptied), [GONE]);
}

#[test]
fn a_python_name_can_be_taken_in_other_ways() {
    let was = "def test_pays():\n    assert pay()\n";
    for more in [
        "test_pays: object = None\n",
        "test_pays = test_buys = None\n",
        "other = test_pays = None\n",
        "other, test_pays = None, None\n",
        "(test_pays) = None\n",
    ] {
        assert_eq!(
            kinds("test_a.py", was, &format!("{was}{more}")),
            [GONE],
            "{more}"
        );
    }
    for more in [
        "test_pays: object\n",
        "test_pays.slow = True\n",
        "same = test_pays == None\n",
        "test_pays = slow(test_pays)\n",
        "run(test_pays=None)\n",
        "test_pays += 1\n",
    ] {
        assert_eq!(
            kinds("test_a.py", was, &format!("{was}{more}")),
            [],
            "{more}"
        );
    }
    let class = "class TestPay:\n    def test_pays(self):\n        assert pay()\n";
    let left_out = class.replace(":\n    def", ":\n    __init__ = lambda self: None\n    def");
    assert_eq!(kinds("test_a.py", class, &left_out), [GONE]);
}

#[test]
fn only_the_last_comment_of_a_go_example_counts() {
    let example = |code: &str| format!("package a\nfunc ExampleA() {{\n{code}\n}}\n");
    let was = example("\ta()\n\t// Output: 2");
    for code in [
        "\t// Output: 2\n\ta()\n\t// done",
        "\ta()\n\t// Output: 2\n\n\t// done",
        "\ta() // Output: 2\n\t// done",
    ] {
        assert_eq!(kinds("a_test.go", &was, &example(code)), [GONE], "{code}");
    }
    for code in [
        "\t// first\n\ta()\n\t// Output: 2",
        "\ta()\n\t// Output:\n\t// 2\n\t// 3",
        "\t// Output: 2\n\ta()",
        "\ta() // why\n\t// Unordered output: 2",
        "\ta()\n\t/* Output:\n\t2 */",
    ] {
        assert_eq!(kinds("a_test.go", &was, &example(code)), [], "{code}");
    }
}
