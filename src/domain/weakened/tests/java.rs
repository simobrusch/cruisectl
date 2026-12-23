use super::*;

const PATH: &str = "src/test/java/PayTest.java";

fn class(method: &str) -> String {
    format!("class PayTest {{\n  {method}\n}}\n")
}

#[test]
fn a_method_that_junit_does_not_run_is_gone() {
    let was = class("@Test\n  void pays() { pay(); }");
    let gone = [
        "void pays() { pay(); }",
        "@Test\n  private void pays() { pay(); }",
        "// @Test\n  void pays() { pay(); }",
    ];
    for now in gone {
        assert_eq!(
            kinds(PATH, &was, &class(now)),
            [WeakKind::TestGone],
            "{now}"
        );
    }
}

#[test]
fn a_test_is_found_in_every_form() {
    let tests = [
        "@ParameterizedTest @ValueSource(ints = {1, 2}) void pays(int sum) { pay(sum); }",
        "@RepeatedTest(3) public <T> void pays() throws A { pay(); }",
        "@org.junit.Test public void pays() { pay(); }",
        "public @Test void pays() { pay(); }",
    ];
    for test in tests {
        assert_eq!(
            kinds(PATH, &class(test), &class("")),
            [WeakKind::TestGone],
            "{test}"
        );
    }
    let old = "class PayTest extends TestCase { public void testPays() { pay(); } }\n";
    assert_eq!(kinds(PATH, old, &class("")), [WeakKind::TestGone]);
}

#[test]
fn each_rule_of_a_list_counts() {
    let was = "@SuppressWarnings({\"a\", \"b\"})\nclass A {}\n";
    assert_eq!(
        kinds("A.java", was, "@SuppressWarnings(\"b\")\nclass A {}\n"),
        []
    );
    let more = "@SuppressWarnings({\"b\", \"c\", \"a\"})\nclass A {}\n";
    assert_eq!(kinds("A.java", was, more), [WeakKind::LintOff]);
}

#[test]
fn letters_written_as_numbers_are_unreadable() {
    let hidden = [
        "\\u0040Disabled @Test void pays() { pay(); }",
        "// here \\u000a @Disabled\n  @Test void pays() { pay(); }",
        "String a = \"\\uu0022; @Disabled @Test void pays() { pay(); }",
    ];
    for now in hidden {
        assert_eq!(
            kinds(PATH, "", &class(now)),
            [WeakKind::Unreadable],
            "{now}"
        );
    }
    assert_eq!(kinds(PATH, "", &class("String a = \"\\u00e9\";")), []);
}
