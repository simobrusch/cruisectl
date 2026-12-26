//! How much work a file may take, and what happens beyond that.

use super::super::search::{Budget, tests_named};
use super::super::work;
use super::*;

const TOO_LARGE: &str = "it is too large to read";

fn why(path: &str, source: &str, name: &str, budget: &mut Budget) -> Vec<&'static str> {
    let named = tests_named(path, &Text::Whole(source.into()), &[name], true, budget);
    named.unsure.iter().map(|doubt| doubt.why).collect()
}

const PLAIN: &str = "it('a', t => { if (old) t.skip(); expect(b()).toBe(1); });\n";

#[test]
fn a_file_that_takes_too_much_work_is_a_doubt() {
    let source = PLAIN.repeat(100);
    for (path, source, name) in [
        ("p.test.js", source.as_str(), "a"),
        // Nobody can tell what else it makes.
        ("p.test.js", source.as_str(), "b"),
        (
            "test_p.py",
            "def test_a():\n  if old:\n    pytest.skip()\n  assert b()\n",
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
            "import static org.junit.Assert.*; class PTest { @Test void a() { assertTrue(b()); } }",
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
    // Which made name fits first must not depend on chance.
    let made: String = (0..40)
        .map(|i| format!("it(`takes ${{a{i}}} {i}${{b}}`, () => {{}});\n"))
        .collect();
    let steps = |name: &str| {
        work::take();
        why("p.test.js", &made, name, &mut Budget::of(most, most));
        work::take()
    };
    let first = steps("takes visa 35");
    for _ in 0..20 {
        assert_eq!(steps("takes visa 35"), first);
    }
    work::take();
    assert_eq!(
        why("p.test.js", &source, "a", &mut Budget::of(most, most)),
        [""; 0]
    );
    let all = work::take();
    for part in 0..=20 {
        let limit = all * part / 10;
        let first = why("p.test.js", &source, "a", &mut Budget::of(limit, limit));
        let again = why("p.test.js", &source, "a", &mut Budget::of(limit, limit));
        assert_eq!(first, again);
        assert_eq!(first.is_empty(), limit >= all, "{limit} of {all}");
    }
}

#[test]
fn nothing_is_read_for_nothing() {
    let few = |path: &str, name: &str, budget: &mut Budget| {
        work::take();
        why(path, "#[test]\nfn a() { assert!(b()); }", name, budget);
        work::take()
    };
    // No word of the name is there, or nothing is left.
    assert!(few("p.rs", "takes_visa", &mut Budget::default()) < 10);
    assert_eq!(few("p.rs", "a", &mut Budget::of(0, 100)), 0);
    assert!(few("p.rs", "a", &mut Budget::default()) > 0);
}

/// Without a budget, only a file that a runner looks into can have other names.
#[test]
fn a_file_that_nobody_read_is_a_doubt_where_a_runner_looks() {
    let ask = |path: &str, left: usize| {
        let text = Text::Whole("it('a', () => {});".into());
        let named = tests_named(path, &text, &["a", "b"], false, &mut Budget::of(left, left));
        let names = named.unsure.iter().map(|doubt| doubt.name);
        names.collect::<Vec<_>>()
    };
    assert_eq!(ask("p.test.js", 50), ["a", "b"]);
    assert_eq!(ask("src/pay.js", 50), ["a"]);
    // Nobody even looked for the words of the names.
    assert_eq!(ask("src/pay.js", 0), ["a", "b"]);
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

/// What stands in the test of a language, and what belongs around it.
pub(super) struct Around {
    pub path: &'static str,
    pub name: &'static str,
    pub before: &'static str,
    pub behind: &'static str,
    /// Pieces of one long line or call.
    pub long: &'static [&'static str],
    /// What opens something, and what closes it.
    pub deep: &'static [(&'static str, &'static str)],
}

pub(super) const LANGUAGES: [Around; 5] = [
    Around {
        path: "p.rs",
        name: "a",
        before: "#[test] fn a() { ",
        behind: " assert!(b()); }",
        long: &[
            "b, ",
            "|, ",
            "|x| ",
            "| ",
            "\"b\" | ",
            "a.b().c",
            "b!(",
            "fn ",
            "fn b ",
            "#[b] ",
            "if b { return } ",
            "&& ",
            "\"b\", ",
            "'a: ",
        ],
        deep: &[
            ("(", ")"),
            ("{ ", "}"),
            ("[", "]"),
            ("b(|| { ", "})"),
            ("if b { ", "}"),
        ],
    },
    Around {
        path: "p.test.js",
        name: "a",
        before: "it('a', (t, b) => { ",
        behind: " expect(b()).toBe(1); });",
        long: &[
            "b, ",
            "b => ",
            "() => 1, ",
            "(b): ",
            "function ",
            ".b()",
            "b ? c : ",
            "b || ",
            "'b', ",
            "/b/, ",
            "expect ",
            "t.skip(b), ",
            "`${b}`, ",
            "it.each(b)",
        ],
        deep: &[
            ("(", ")"),
            ("{ ", "}"),
            ("[", "]"),
            ("b(() => { ", "})"),
            ("`${", "}`"),
        ],
    },
    Around {
        path: "test_p.py",
        name: "test_a",
        before: "import pytest\ndef test_a():\n  c = ",
        behind: "\n  assert b()\n",
        long: &[
            "b, ",
            "b.c",
            "b; ",
            "lambda: ",
            "not ",
            "b if c else ",
            "'b', ",
            "b = ",
            "self.",
            "pytest.",
            "\\\n",
        ],
        deep: &[("(", ")"), ("{", "}"), ("[", "]"), ("b(lambda: ", ")")],
    },
    Around {
        path: "p_test.go",
        name: "TestA",
        before: "package p\nfunc TestA(t *testing.T) { ",
        behind: "\nt.Error(1)\n}",
        long: &[
            "b, ",
            "b.c",
            "b; ",
            "func() b ",
            "func(",
            "func ",
            "t.",
            "t, ",
            "b := ",
            "if b {} else ",
            "case b: ",
            "'b', ",
            "b && ",
        ],
        deep: &[
            ("(", ")"),
            ("{ ", "}"),
            ("[", "]"),
            ("b(func() { ", "})"),
            ("if b { ", "}"),
        ],
    },
    Around {
        path: "src/test/PTest.java",
        name: "a",
        before: "import static org.junit.Assert.*; class PTest { @Test void a() { ",
        behind: " assertTrue(b()); } }",
        long: &[
            "b, ",
            ".b()",
            "b ",
            "b -> ",
            "() -> 1, ",
            "case b -> ",
            "case b, ",
            "b ? c : ",
            "\"b\", ",
            "@B ",
            "new B() ",
            "(b) ",
            "b < ",
        ],
        deep: &[
            ("(", ")"),
            ("{ ", "}"),
            ("[", "]"),
            ("b(() -> { ", "})"),
            ("if (b) { ", "}"),
        ],
    },
];

/// Every way through a file ends with the budget, whatever its text makes a rule do.
#[test]
fn no_long_line_and_no_deep_code_gets_past_the_budget() {
    const SIZE: usize = 16 * 1024;
    const LIMIT: usize = 200_000;
    let mut over = Vec::new();
    for it in &LANGUAGES {
        let long = it.long.iter().flat_map(|piece| {
            let all = piece.repeat(SIZE / piece.len());
            // As a call, and as it is.
            [format!("b({all});"), all]
        });
        let deep = it.deep.iter().map(|(open, close)| {
            let times = SIZE / (open.len() + close.len());
            format!("{}{}", open.repeat(times), close.repeat(times))
        });
        for code in long.chain(deep) {
            for source in [
                format!("{}{code}{}", it.before, it.behind),
                format!("{code}\n{}{}", it.before, it.behind),
            ] {
                work::take();
                why(it.path, &source, it.name, &mut Budget::of(LIMIT, LIMIT));
                let steps = work::take();
                // The last step can be a look at one long line.
                if steps > LIMIT + source.len() {
                    over.push(format!("{steps} steps in {}: {:.80}", it.path, source));
                }
            }
        }
    }
    assert!(over.is_empty(), "{}", over.join("\n"));
}

/// Much work for one name leaves none for the next file.
#[test]
fn work_that_was_stopped_counts_for_the_commit() {
    let source = PLAIN.repeat(200);
    let mut budget = Budget::of(100_000, 60_000);
    let mut read = |source: &str| why("p.test.js", source, "a", &mut budget);
    assert_eq!(read(&source), [TOO_LARGE]);
    assert_eq!(read(PLAIN), [""; 0]);
    assert_eq!(read(&source), [TOO_LARGE]);
    assert_eq!(read(PLAIN), [TOO_LARGE]);
    // A file whose brackets don't fit is read as well.
    let broken = format!("{}{{", PLAIN.repeat(20));
    work::take();
    why("p.test.js", &broken, "a", &mut Budget::default());
    let one = work::take();
    let mut budget = Budget::of(one * 3 / 2, one * 3 / 2);
    let mut read = || why("p.test.js", &broken, "a", &mut budget);
    assert_ne!(read(), [TOO_LARGE]);
    assert_eq!(read(), [TOO_LARGE]);
}

/// Names come from an agent, too.
#[test]
fn many_or_long_names_take_from_the_budget() {
    let source = format!("{PLAIN}//{}", " ".repeat(16_000));
    let long = "zz ".repeat(1_000);
    let ask = |names: &[&str]| {
        work::take();
        let text = Text::Whole(source.clone());
        let mut budget = Budget::of(500_000, 500_000);
        let named = tests_named("p.test.js", &text, names, true, &mut budget);
        assert!(work::take() < 520_000);
        let too_large = named.unsure.iter().filter(|doubt| doubt.why == TOO_LARGE);
        too_large.count()
    };
    assert_eq!(ask(&["a"]), 0);
    assert_eq!(ask(&[&long]), 1);
    assert_eq!(ask(&["a"; 600]), 600);
}
