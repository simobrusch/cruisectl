//! How much work a file may take, and what happens beyond that.

use super::super::search::{Budget, tests_named};
use super::super::work;
use super::*;

const TOO_LARGE: &str = "it is too large to read";

fn why(path: &str, source: &str, name: &str, budget: &mut Budget) -> Vec<&'static str> {
    let named = tests_named(path, &Text::Whole(source.into()), &[name], true, budget);
    named.unsure.iter().map(|doubt| doubt.why).collect()
}

const PLAIN: &str = "it('a', t => { if (old) t.skip(); b(); });\n";

#[test]
fn a_file_that_takes_too_much_work_is_a_doubt() {
    let source = PLAIN.repeat(100);
    for (path, source, name) in [
        ("p.test.js", source.as_str(), "a"),
        // Nobody can tell what else it makes.
        ("p.test.js", source.as_str(), "b"),
        (
            "test_p.py",
            "def test_a():\n  if old:\n    pytest.skip()\n",
            "test_a",
        ),
        ("p.rs", "#[test]\nfn a() { assert!(b()); }", "a"),
        (
            "p_test.go",
            "func TestA(t *testing.T) { t.Error(1) }",
            "TestA",
        ),
        (
            "src/test/PTest.java",
            "class PTest { @Test void a() { b(); } }",
            "a",
        ),
    ] {
        let most = 10_000_000;
        assert_eq!(
            why(path, source, name, &mut Budget::of(most, most)),
            [""; 0]
        );
        for few in [0, 1, 50] {
            let mut of_file = Budget::of(most, few);
            assert_eq!(why(path, source, name, &mut of_file), [TOO_LARGE], "{path}");
            let mut of_commit = Budget::of(few, most);
            assert_eq!(
                why(path, source, name, &mut of_commit),
                [TOO_LARGE],
                "{path}"
            );
        }
    }
}

/// One step more or less can't change what a file says, only whether it is read.
#[test]
fn the_same_work_always_has_the_same_answer() {
    let source = PLAIN.repeat(20);
    let most = 10_000_000;
    work::take();
    assert_eq!(
        why("p.test.js", &source, "a", &mut Budget::of(most, most)),
        [""; 0]
    );
    let all = work::take();
    let mut seen = Vec::new();
    for part in 0..=20 {
        let limit = all * part / 10;
        let first = why("p.test.js", &source, "a", &mut Budget::of(limit, limit));
        let again = why("p.test.js", &source, "a", &mut Budget::of(limit, limit));
        assert_eq!(first, again);
        seen.push(first.is_empty());
    }
    assert!(!seen[0] && seen[20]);
    assert!(seen.is_sorted(), "{seen:?}");
}

/// The files of a commit share what they have.
#[test]
fn every_file_takes_from_the_budget_of_its_commit() {
    let source = PLAIN.repeat(20);
    let most = 10_000_000;
    work::take();
    why("p.test.js", &source, "a", &mut Budget::of(most, most));
    let one = work::take();
    let mut budget = Budget::of(2 * one + one / 2, most);
    let mut read = || why("p.test.js", &source, "a", &mut budget).is_empty();
    assert_eq!([read(), read(), read(), read()], [true, true, false, false]);
}

/// This file has more tests than most of the others here.
#[test]
fn real_files_stay_far_below_the_budget() {
    let source = include_str!("../../proof/tests.rs");
    let names: Vec<_> = source
        .split("\n    fn ")
        .chain(source.split("\nfn "))
        .collect();
    let names = names.iter().filter_map(|rest| rest.split('(').next());
    let names: Vec<_> = names.filter(|name| name.contains('_')).collect();
    assert!(names.len() > 30, "{names:?}");
    work::take();
    let text = Text::Whole(source.into());
    let named = tests_named("src/a.rs", &text, &names, true, &mut Budget::default());
    assert!(!named.found.is_empty());
    let steps = work::take();
    assert!(steps < 100_000_000 / 40, "{steps}");
}

/// Twice the text may take twice the work, but not four times.
#[test]
fn no_kind_of_file_takes_more_work_than_its_text_is_long() {
    type Make = fn(usize) -> String;
    let cases: [(&str, &str, &str, Make); 14] = [
        ("decorators", "test_p.py", "test_a", |n| {
            let all: String = (0..n).map(|i| format!("@d{i}\n")).collect();
            format!("{all}def test_a():\n  assert 1\n")
        }),
        ("elif in a test", "test_p.py", "test_a", |n| {
            let all = "  elif a:\n    pytest.skip()\n".repeat(n);
            format!("def test_a():\n  if a:\n    b()\n{all}  assert 1\n")
        }),
        ("elif around it", "test_p.py", "test_a", |n| {
            let all = "elif a:\n  pytest.skip()\n".repeat(n);
            format!("if a:\n  b()\n{all}def test_a():\n  assert 1\n")
        }),
        ("marks of a file", "test_p.py", "test_a", |n| {
            let all: String = (0..n).map(|i| format!("pytestmark = [m{i}]\n")).collect();
            format!("{all}def test_a():\n  assert 1\n")
        }),
        ("marks in one line", "test_p.py", "test_a", |n| {
            let all: String = (0..n).map(|i| format!("m{i}, ")).collect();
            format!("pytestmark = [{all}]\ndef test_a():\n  assert 1\n")
        }),
        ("skips of JavaScript", "p.test.js", "a", |n| {
            let all = "{t.skip(o);},".repeat(n);
            format!("it('a', t => {{ f({all}1); }});")
        }),
        ("skips of Go", "p_test.go", "TestA", |n| {
            let all = "{t.Skip();},".repeat(n);
            format!("func TestA(t *testing.T) {{ f({all}1) }}")
        }),
        ("assumptions of Java", "src/test/PTest.java", "a", |n| {
            let all = "{assumeTrue(o);},".repeat(n);
            format!("class PTest {{ @Test void a() {{ f({all}1); }} }}")
        }),
        ("functions among arguments", "p.test.js", "a", |n| {
            let all = "() => { t.skip(o); }, ".repeat(n);
            format!("it('a', t => {{ f({all}1); }});")
        }),
        ("blocks in blocks", "p.rs", "a", |n| {
            let (open, close) = ("if b { ".repeat(n), "}".repeat(n));
            format!("#[test] fn a() {{ {open}{close} }}")
        }),
        ("functions in functions", "p.test.js", "a", |n| {
            let (open, close) = ("b(() => { ".repeat(n), "});".repeat(n));
            format!("it('a', () => {{ {open}{close} }});")
        }),
        ("returns", "p.rs", "a", |n| {
            let all = "if b { return; } ".repeat(n);
            format!("#[test] fn a() {{ {all} assert!(c); }}")
        }),
        ("semicolons of Go", "p_test.go", "TestA", |n| {
            format!("func TestA(t *testing.T) {{ {} }}", "for ; ".repeat(n))
        }),
        ("cases of Python", "test_p.py", "test_a", |n| {
            let all = "    case 1:\n      return\n".repeat(n);
            format!("def test_a():\n  match a:\n{all}")
        }),
    ];
    for (what, path, name, make) in cases {
        let steps = |times| {
            work::take();
            why(path, &make(times), name, &mut Budget::default());
            work::take()
        };
        let (few, many) = (steps(300), steps(1200));
        assert!(many < 6 * few, "{what}: {few} and {many}");
    }
}
