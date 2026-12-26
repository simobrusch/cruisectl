//! Tests that look like all others, and that their runner leaves out without a word.

use super::*;

#[test]
fn a_test_in_a_group_that_nobody_waits_for_is_a_doubt() {
    let test = "it('a', () => { expect(1).toBe(2); });";
    let within = |head: &str| format!("{head} {{ {test} }});");
    check(
        "p.test.js",
        "a",
        &[
            (Runs, &within("describe('b', () =>")),
            (Runs, &within("describe('b', function ()")),
            (Runs, &within("cards.forEach(c =>")),
            (Unsure, &within("describe('b', async () =>")),
            (Unsure, &within("describe('b', async function ()")),
            (Unsure, &within("describe('b', function* ()")),
            (Unsure, &within("cards.forEach(async c =>")),
        ],
    );
}

/// `go test` says "ok" then.
#[test]
fn a_file_of_go_that_can_end_before_its_tests_is_a_doubt() {
    let test = "func TestA(t *testing.T) { t.Fatal(1) }";
    let with = |init: &str| format!("package p\nimport \"testing\"\n{init}\n{test}");
    check(
        "p_test.go",
        "TestA",
        &[
            (Runs, &with("func init() { pay() }")),
            (Unsure, &with("func init() { if !up() { os.Exit(0) } }")),
            (Runs, &with("func pay() { os.Exit(0) }")),
        ],
    );
}

#[test]
fn a_file_of_rust_with_another_runner_is_a_doubt() {
    let test = "#[test]\nfn a() { assert_eq!(1, 2); }";
    let with = |line: &str| format!("{line}\n{test}");
    check(
        "tests/p.rs",
        "a",
        &[
            (Runs, &with("#![allow(clippy::all)]\n#![feature(x)]")),
            (Unsure, &with("#![no_main]")),
            (Unsure, &with("#![test_runner(crate::run)]")),
            (Unsure, &with("#![allow(unused)]\n#![cards::quiet]")),
        ],
    );
}

#[test]
fn a_class_in_a_class_of_unittest_is_a_doubt() {
    let within = |outer: &str, inner: &str| {
        format!(
            "import unittest\nclass TestB{outer}:\n  class TestC{inner}:\n    def \
             test_a(self):\n      assert 1 == 2"
        )
    };
    let case = "(unittest.TestCase)";
    check(
        "test_p.py",
        "test_a",
        &[
            (Runs, &within("", "")),
            (Unsure, &within(case, "")),
            (Unsure, &within("", case)),
            (Unsure, &within("(Base)", "")),
        ],
    );
}

#[test]
fn a_file_of_python_that_runs_its_tests_itself_is_a_doubt() {
    let test = "class PTest(unittest.TestCase):\n  def test_a(self):\n    self.fail('no')\n";
    let with = |before: &str, behind: &str| format!("import unittest\n{before}\n{test}{behind}");
    check(
        "test_p.py",
        "test_a",
        &[
            (Runs, &with("def pay(): pass", "  def pay(self): pass")),
            (Runs, &with("class Card:\n  def run(self): pass", "")),
            (Unsure, &with("", "  def run(self, result=None): pass")),
            (Unsure, &with("", "  def __call__(self, result): pass")),
            (Unsure, &with("def load_tests(*all): return all[1]", "")),
            (
                Unsure,
                &with(
                    "def pytest_collection_modifyitems(items): items.clear()",
                    "",
                ),
            ),
            (Unsure, &with("if not up(): sys.exit(0)", "")),
            (Unsure, &with("if not up():\n  os._exit(0)", "")),
            (
                Runs,
                &with("", "if __name__ == '__main__':\n  sys.exit(pay())"),
            ),
        ],
    );
}

#[test]
fn a_private_class_of_java_is_a_doubt() {
    let within = |inner: &str| {
        format!(
            "import static org.junit.jupiter.api.Assertions.*;\nclass PTest {{ @Nested {inner} B \
             {{ @Test void a() {{ assertEquals(1, 2); }} }} }}"
        )
    };
    check(
        "src/test/PTest.java",
        "a",
        &[(Runs, &within("class")), (Unsure, &within("private class"))],
    );
}

/// `TestNG` only says so in its log.
#[test]
fn a_method_that_testng_leaves_out_is_a_doubt() {
    let with = |head: &str| {
        format!(
            "import static org.testng.Assert.*;\nimport org.testng.annotations.Test;\npublic \
             class PTest {{ @Test {head} a() {{ assertEquals(1, 2); }} }}"
        )
    };
    check(
        "src/test/PTest.java",
        "a",
        &[
            (Runs, &with("public void")),
            (Unsure, &with("void")),
            (Unsure, &with("protected void")),
        ],
    );
}

#[test]
fn a_runner_of_java_that_is_not_known_is_a_doubt() {
    let with = |runner: &str| {
        format!(
            "import static org.junit.Assert.*;\n@RunWith({runner}) public class PTest {{ @Test \
             public void a() {{ assertEquals(1, 2); }} }}"
        )
    };
    check(
        "src/test/PTest.java",
        "a",
        &[
            (Runs, &with("MockitoJUnitRunner.class")),
            (Runs, &with("MockitoJUnitRunner.Silent.class")),
            (Unsure, &with("Enclosed.class")),
            (Unsure, &with("cards.Quiet.class")),
        ],
    );
}
