//! Tests that are looked for by their names.

use super::super::search::{Budget, Named, can_have_tests, tests_named};
use super::*;

/// The largest file that is read.
const MB: usize = 1 << 20;

fn search<'n>(path: &str, source: &str, names: &[&'n str]) -> Named<'n> {
    tests_named(
        path,
        &Text::Whole(source.into()),
        names,
        false,
        &mut Budget::default(),
    )
}

/// The line of a test with this name, and whether it is always skipped.
fn one(path: &str, source: &str, name: &str) -> (u32, bool) {
    let named = search(path, source, &[name]);
    assert_eq!(named.unsure, [], "{name} in {source}");
    let [test] = named.found.as_slice() else {
        panic!("{name}: {named:?} in {source}");
    };
    assert_eq!(test.name, name);
    (test.line, test.is_skipped)
}

fn nothing(path: &str, source: &str, name: &str) {
    let named = search(path, source, &[name]);
    assert_eq!(named, Named::default(), "{name} in {source}");
}

fn unsure_names<'n>(named: &Named<'n>) -> Vec<&'n str> {
    named.unsure.iter().map(|doubt| doubt.name).collect()
}

fn unsure(path: &str, source: &str, name: &str) {
    let named = search(path, source, &[name]);
    assert_eq!(unsure_names(&named), [name], "{name} in {source}");
}

const RUST: &str =
    "fn pay() {}\nmod tests {\n    #[test]\n    fn takes_visa() { assert!(pay()); }\n}\n";
const SCRIPT: &str = "describe('cards', () => {\n  function pay() {}\n  it('takes visa', () => { \
    expect(pay()).toBe(1); });\n});\n";
const PYTHON: &str = "def pay():\n    pass\n\nclass TestCards:\n    def test_visa(self):\n        \
    assert pay()\n";
const GO: &str = "package pay\nfunc pay() {}\nfunc TestCards(t *testing.T) {\n\tt.Run(\"takes \
    visa\", func(t *testing.T) {\n\t\tt.Error(pay())\n\t})\n\tt.Error(1)\n}\n";
const JAVA: &str = "import static org.junit.jupiter.api.Assertions.*; class CardsTest {\n  void pay() {}\n  @Test\n  void takesVisa() { \
    assertTrue(pay()); }\n}\n";

#[test]
fn a_test_is_found_by_its_own_name() {
    let cases = [
        ("src/pay.rs", RUST, "takes_visa", 4, ["tests", "pay"]),
        ("a/pay.test.ts", SCRIPT, "takes visa", 3, ["cards", "pay"]),
        (
            "tests/test_a.py",
            PYTHON,
            "test_visa",
            5,
            ["TestCards", "pay"],
        ),
        ("pay_test.go", GO, "TestCards", 3, ["pay", "Cards"]),
        ("pay_test.go", GO, "takes visa", 4, ["TestPay", "visa"]),
        (
            "src/test/CardsTest.java",
            JAVA,
            "takesVisa",
            4,
            ["CardsTest", "pay"],
        ),
    ];

    for (path, source, name, line, others) in cases {
        assert!(can_have_tests(path), "{path}");
        assert_eq!(one(path, source, name), (line, false));
        for other in others {
            nothing(path, source, other);
        }
    }
}

#[test]
fn several_names_are_found_in_the_order_of_the_file() {
    let source = "#[test]\nfn b() { assert!(d()); }\n#[test]\nfn a() { assert!(d()); }\n#[test]\nfn c() {}\n";
    let named = search("src/pay.rs", source, &["a", "b", "d"]);

    let found: Vec<_> = named.found.iter().map(|it| (it.name, it.line)).collect();
    assert_eq!(found, [("b", 2), ("a", 4)]);
}

/// A run writes the name as it is, and not as the code has it.
#[test]
fn a_title_is_what_the_code_says() {
    let script = [
        (r"'it\'s paid'", "it's paid"),
        (r#""says \"paid\"""#, r#"says "paid""#),
        (r#"'says "paid"'"#, r#"says "paid""#),
        (r"`pays \`now\``", "pays `now`"),
        (r"'Z\u00fcrich \u{fc} \xfc'", "Zürich ü ü"),
        (r"'a\\b\tc'", "a\\b\tc"),
        (r"'\ud83d\ude00 \u{1f600}'", "😀 😀"),
        ("'pays \\\n now'", "pays  now"),
        ("'pays \\\r\n now'", "pays  now"),
    ];
    for (title, name) in script {
        let source = format!("it({title}, () => {{ expect(1).toBe(1); }});");
        assert_eq!(one("pay.test.js", &source, name), (1, false));
    }
    let go = [
        (r#""it's \"paid\"""#, r#"it's "paid""#),
        (r"`a\b`", r"a\b"),
        (r#""Z\u00fcrich""#, "Zürich"),
        (r#""\U0001f600 a""#, "😀 a"),
    ];
    for (title, name) in go {
        let source = format!(
            "func TestPay(t *testing.T) {{\n t.Run({title}, func(t *testing.T) {{ t.Error(b(t)) }})\n}}"
        );
        assert_eq!(one("pay_test.go", &source, name), (2, false));
    }
}

/// A run of Go writes `_` for each space. Whoever names the test may do so too.
#[test]
fn a_part_of_a_go_test_is_known_by_both_names() {
    for name in ["takes visa", "takes_visa"] {
        assert_eq!(one("pay_test.go", GO, name), (4, false));
    }
    nothing("a/pay.test.ts", SCRIPT, "takes_visa");
}

#[test]
fn a_test_that_never_runs_is_skipped() {
    let rust = "#[test] fn a() {}";
    let cases = [
        ("p.rs", format!("#[ignore]\n{rust}"), "a"),
        (
            "p.rs",
            format!("#[cfg(any())]\nmod tests {{ {rust} }}"),
            "a",
        ),
        ("p.rs", format!("#![cfg(any())]\n{rust}"), "a"),
        ("p.test.js", "it.skip('a', () => {});".into(), "a"),
        ("p.test.js", "xit('a', () => {});".into(), "a"),
        ("p.test.js", "it.todo('a');".into(), "a"),
        (
            "p.test.js",
            "it('a', { skip: true }, () => {});".into(),
            "a",
        ),
        ("p.test.js", "it('a', t => { t.skip(); });".into(), "a"),
        (
            "p.test.js",
            "describe.skip('b', () => { it('a', () => {}); });".into(),
            "a",
        ),
        ("p.test.js", "it.each([])('a', () => {});".into(), "a"),
        (
            "test_p.py",
            "@pytest.mark.skip\ndef test_a():\n  pass".into(),
            "test_a",
        ),
        (
            "test_p.py",
            "pytestmark = pytest.mark.skip\ndef test_a():\n  pass".into(),
            "test_a",
        ),
        (
            "test_p.py",
            "def test_a():\n  pytest.skip('b')".into(),
            "test_a",
        ),
        (
            "test_p.py",
            "@unittest.skip('b')\nclass TestB:\n  def test_a(self):\n    pass".into(),
            "test_a",
        ),
        (
            "p_test.go",
            "func TestA(t *testing.T) { t.Skip() }".into(),
            "TestA",
        ),
        (
            "p_test.go",
            "func TestB(t *testing.T) {\n t.Skip()\n t.Run(\"a\", func(t *testing.T) {})\n}".into(),
            "a",
        ),
        (
            "p.test.js",
            "it('a', t => {\n open()\n t.skip()\n});".into(),
            "a",
        ),
        (
            "p_test.go",
            "func TestMain(m *testing.M) {\n}\nfunc TestA(t *testing.T) {}".into(),
            "TestA",
        ),
        (
            "src/test/PTest.java",
            "class PTest { @Test @Disabled void a() {} }".into(),
            "a",
        ),
        (
            "src/test/PTest.java",
            "@Disabled class PTest { @Test void a() {} }".into(),
            "a",
        ),
    ];
    for (path, source, name) in cases {
        assert!(one(path, &source, name).1, "{source}");
    }
}

/// It would count as passed although nothing that it checks is true.
#[test]
fn a_test_that_passes_whatever_it_finds_counts_as_skipped() {
    let cases = [
        (
            "p.test.js",
            "it.fails('a', () => { expect(1).toBe(2); });",
            "a",
        ),
        (
            "p.test.js",
            "it('a', () => { return; expect(1).toBe(2); });",
            "a",
        ),
        (
            "test_p.py",
            "@pytest.mark.xfail\ndef test_a():\n  assert False",
            "test_a",
        ),
        ("p.rs", "#[test] fn a() { return; assert!(false); }", "a"),
    ];
    for (path, source, name) in cases {
        assert!(one(path, source, name).1, "{source}");
    }
}

/// The runs show whether it ran.
#[test]
fn a_test_that_runs_sometimes_is_not_skipped() {
    let cases = [
        (
            "p.test.js",
            "it('a', t => {\n if (old)\n t.skip();\n expect(1).toBe(1); });",
            "a",
        ),
        (
            "p.test.js",
            "it('a', t => { old && t.skip(); expect(1).toBe(1); });",
            "a",
        ),
        (
            "test_p.py",
            "def test_a():\n  if old: pytest.skip('b')\n  assert b()",
            "test_a",
        ),
        (
            "p.rs",
            "#[cfg_attr(windows, ignore)]\n#[test] fn a() { assert!(b()); }",
            "a",
        ),
        (
            "p.rs",
            "#[cfg(all(test, unix))]\nmod tests { #[test] fn a() { assert!(b()); } }",
            "a",
        ),
        ("p.rs", "#[test]\n#[should_panic]\nfn a() { pay(); }", "a"),
        (
            "p.test.js",
            "it.skipIf(isWindows)('a', () => { expect(1).toBe(1); });",
            "a",
        ),
        (
            "p.test.js",
            "it('a', t => { if (old) t.skip(); expect(1).toBe(1); });",
            "a",
        ),
        (
            "p.test.js",
            "it('a', { skip: false }, () => { expect(1).toBe(1); });",
            "a",
        ),
        (
            "test_p.py",
            "@pytest.mark.skipif(old)\ndef test_a():\n  assert b()",
            "test_a",
        ),
        (
            "test_p.py",
            "@pytest.mark.slow\ndef test_a():\n  assert b()",
            "test_a",
        ),
        (
            "p_test.go",
            "func TestA(t *testing.T) {\n if testing.Short() { t.Skip() }\n t.Error(1)\n}",
            "TestA",
        ),
        (
            "p_test.go",
            "//go:build linux\npackage p\nfunc TestA(t *testing.T) { t.Error(1) }",
            "TestA",
        ),
        (
            "src/test/PTest.java",
            "import static org.junit.jupiter.api.Assertions.assertEquals;\nclass PTest { @Test @EnabledOnOs(LINUX) void a() { assertEquals(1, b()); } }",
            "a",
        ),
    ];
    for (path, source, name) in cases {
        assert!(!one(path, source, name).1, "{source}");
    }
}

#[test]
fn a_skip_is_only_for_its_own_test() {
    let cases = [
        (
            "p.test.js",
            "it.only('a', () => { expect(1).toBe(1); });",
            "a",
        ),
        (
            "p.rs",
            "#![allow(dead_code)]\n#[test] fn a() { assert!(b()); }",
            "a",
        ),
        // Only the one in it is skipped.
        (
            "p.test.js",
            "it('a', () => { it.skip('b', () => {}); expect(1).toBe(1); });",
            "a",
        ),
        (
            "p.rs",
            "#[ignore]\n#[test] fn b() {}\n#[test] fn a() { assert!(b()); }",
            "a",
        ),
        (
            "p.rs",
            "#[cfg(any())]\nmod b { #[test] fn b() {} }\n#[test] fn a() { assert!(b()); }",
            "a",
        ),
        (
            "p.test.js",
            "it.skip('b', () => { expect(1).toBe(1); }); it('a', () => { expect(1).toBe(1); });",
            "a",
        ),
        (
            "p.test.js",
            "describe('c', () => { it.skip('a b', () => { expect(1).toBe(1); }); it('a', () => { expect(1).toBe(1); }); });",
            "a",
        ),
        (
            "test_p.py",
            "def test_b():\n  pytest.skip('')\ndef test_a():\n  assert b()",
            "test_a",
        ),
        (
            "p_test.go",
            "func TestB(t *testing.T) {\n t.Run(\"b\", func(t *testing.T) { t.Skip() })\n \
             t.Run(\"a\", func(t *testing.T) { t.Error(1) })\n}",
            "a",
        ),
        // The parts before a return did run.
        (
            "p_test.go",
            "func TestB(t *testing.T) {\n t.Run(\"a\", func(t *testing.T) { t.Error(1) })\n \
             return\n t.Error(2)\n}",
            "a",
        ),
    ];
    for (path, source, name) in cases {
        assert!(!one(path, source, name).1, "{source}");
    }
    // Two tests of one name: each has its own answer.
    let in_groups = "describe('b', () => { it.skip('a', () => { expect(1).toBe(1); }); });\nit('a', () => { expect(1).toBe(1); });";
    let beside =
        "it.skip('a', () => { expect(1).toBe(1); });\nit('a', () => { expect(1).toBe(1); });";
    let inside = "func TestA(t *testing.T) {\n t.Run(\"TestA\", func(t *testing.T) { t.Skip() })\n t.Error(1)\n}";
    let cases = [
        ("p.test.js", in_groups, "a", [true, false]),
        ("p.test.js", beside, "a", [true, false]),
        ("p_test.go", inside, "TestA", [false, true]),
    ];
    for (path, source, name, skipped) in cases {
        let found = search(path, source, &[name]).found;
        let found: Vec<_> = found.iter().map(|test| test.is_skipped).collect();
        assert_eq!(found, skipped, "{source}");
    }
}

/// Code that never runs has no tests.
#[test]
fn a_test_that_no_runner_finds_is_not_there() {
    nothing(
        "p.rs",
        "// #[test]\n// fn a() {}\nconst B: &str = \"#[test] fn a() {}\";",
        "a",
    );
    nothing("p.rs", "fn b() { #[test] fn a() {} }", "a");
    nothing("p.test.js", "if (false) { it('a', () => {}); }", "a");
    nothing("pay.go", "func TestA(t *testing.T) {}", "TestA");
    nothing(
        "src/test/PTest.java",
        "class PTest { @Test private void a() {} }",
        "a",
    );
}

/// Nobody sees these names before the tests run.
#[test]
fn a_name_that_is_made_while_it_runs_is_unsure() {
    let run = "() => { expect(1).toBe(1); }";
    let script = [
        format!("for (const card of ['visa']) it(`takes ${{card}}`, {run});"),
        format!("for (const card of ['visa']) it('takes ' + card, {run});"),
        format!("for (const card of ['visa']) test('takes ' + card, {run});"),
        format!("const all = ['takes visa']; for (const name of all) it(name, {run});"),
        format!("const all = ['takes visa']; for (const name of all) test(name, {run});"),
        format!("it.each(['visa'])('takes %s', {run});"),
        format!("it.each`card\n${{'visa'}}`('takes $card', {run});"),
    ];
    for source in script {
        unsure("p.test.js", &source, "takes visa");
        nothing("p.test.js", &source, "gives amex");
    }
    let go = [
        "for _, c := range []struct{ name string }{{\"takes visa\"}} { t.Run(c.name, run) }",
        "t.Run(\"takes \"+kind(\"visa\"), run)",
        "t.Run(fmt.Sprintf(\"takes %s\", \"visa\"), run)",
    ];
    for body in go {
        let source = format!("func TestPay(t *testing.T) {{\n {body}\n t.Error(1)\n}}");
        unsure("p_test.go", &source, "takes visa");
        nothing("p_test.go", &source, "gives amex");
        // Its own name stands there.
        assert_eq!(one("p_test.go", &source, "TestPay"), (1, false));
    }
    let rust =
        "mod tests {\n    case!(takes_visa, 1);\n    #[test]\n    fn b() { eq!(takes_amex); }\n}";
    unsure("p.rs", rust, "takes_visa");
    nothing("p.rs", rust, "takes_amex");
    let java = "class PTest { @TestFactory Object b() { return dynamicTest(\"takes visa\", c); } }";
    unsure("src/test/PTest.java", java, "takes visa");
}

/// The table can stand in another file, so no word of it is here.
#[test]
fn a_name_that_fits_a_made_one_is_unsure_without_its_words() {
    let script = [
        "import cards from './cards.json';\nit.each(cards)('takes $name', () => {});",
        "for (const c of cards) { it(`takes ${c.name}`, () => {}); }",
        "for (const c of cards) { it('takes ' + c.name, () => {}); }",
        "it.each(cards)('$name', () => { takes(); });\nit.each(cards)('%s visa', () => {});",
        "it.each(cards)('takes%s', () => {});",
    ];
    for source in script {
        unsure("p.test.js", source, "takes visa");
        nothing("p.test.js", source, "gives amex");
    }
    let go = [
        "t.Run(\"takes \"+c.name, run)",
        "t.Run(fmt.Sprintf(\"takes %s\", c.name), run)",
    ];
    for body in go {
        let source = format!("func TestPay(t *testing.T) {{\n {body}\n}}");
        unsure("p_test.go", &source, "takes visa");
        unsure("p_test.go", &source, "takes_visa");
        nothing("p_test.go", &source, "gives amex");
    }
    let java = "class PTest { @ParameterizedTest(name = \"takes {0}\") @MethodSource(\"cards\") \
        void a(Card c) {} }";
    unsure("src/test/PTest.java", java, "takes visa");
    nothing("src/test/PTest.java", java, "gives amex");
    // Without any fixed part it could be every name, so only the words of the file count.
    for title in ["name", "`${name}`", "`(${name})`"] {
        let source = format!("for (const name of all) it({title}, () => {{}});");
        nothing("p.test.js", &source, "(visa)");
        nothing("p.test.js", &source, "visa");
    }
}

#[test]
fn numbers_in_a_name_can_come_from_a_table() {
    let source = "it.each([[1, 2]])('adds %i + %i', () => {});";
    unsure("p.test.js", source, "adds 1 + 2");
}

/// A macro in another one ends before the names that follow it.
#[test]
fn every_name_that_a_macro_is_given_is_unsure() {
    let source = "cases! {\n    kind!(a);\n    takes_visa => 1,\n}";
    unsure("p.rs", source, "takes_visa");
    unsure("p.rs", source, "a");
}

/// The words of the name are there, but nothing makes a test of them.
#[test]
fn other_calls_make_no_names() {
    let script = [
        "describe(kind, () => { it('b', () => { pay('takes visa'); }); });",
        "describe.each(['takes visa'])('c %s', () => { it('b', () => {}); });",
        "it('b', ctx => { ctx.skip(old, 'takes visa'); });",
        "it('b', async () => { await test.step(kind, () => { pay('takes visa'); }); });",
        "it('b', () => { run('takes visa'); test(kind); });",
    ];
    for source in script {
        nothing("p.test.js", source, "takes visa");
    }
    let go = "func TestB(t *testing.T) { Run(kind, \"takes visa\") }";
    nothing("p_test.go", go, "takes visa");
}

/// What the code calls it is no name of a test.
#[test]
fn the_word_for_a_made_name_is_no_name() {
    nothing(
        "p.test.js",
        "it(name, () => { expect(1).toBe(1); });",
        "name",
    );
    let source = "it(name, () => { pay('name', 1); });";
    let named = search("p.test.js", source, &["name"]);
    assert_eq!((named.found.len(), unsure_names(&named)), (0, vec!["name"]));
    let source = "it.runIf('CI' in env)('takes visa', () => { expect(1).toBe(1); });";
    assert_eq!(one("p.test.js", source, "takes visa"), (1, false));
}

/// Otherwise no file with a table would have a proof.
#[test]
fn a_name_that_stands_there_is_sure_beside_made_ones() {
    let source = "for (const name of all) it(name, () => { expect(1).toBe(1); });\n\
        it('takes visa', () => { expect(1).toBe(1); });\n\
        it.each([1, 2])('gives %i', () => { expect(1).toBe(1); });";
    assert_eq!(one("p.test.js", source, "takes visa"), (2, false));
    assert_eq!(one("p.test.js", source, "gives %i"), (3, false));

    let rust = "#[test]\nfn takes_visa() { assert!(b()); }\nproptest! {\n    #[test]\n    fn takes_amex(a in b()) \
        { assert!(a); }\n}";
    assert_eq!(one("p.rs", rust, "takes_visa"), (2, false));
    assert_eq!(one("p.rs", rust, "takes_amex"), (5, false));
    // The table has the same name once more.
    let twice = "for (const name of ['takes visa']) it(name, () => { expect(1).toBe(1); });\nit('takes visa', () => { expect(1).toBe(1); });";
    let named = search("p.test.js", twice, &["takes visa"]);
    assert_eq!((named.found.len(), named.unsure.len()), (1, 1));
}

#[test]
fn a_file_that_nobody_can_follow_is_unsure_for_the_names_in_it() {
    let broken = "it('takes visa', () => { expect(1).toBe(1);";
    let ruby = "test 'takes visa' do\nend";
    let kotlin = "@Test fun `it's paid`() {}";
    let cases = [
        ("p.test.js", broken, "takes visa", "takes amex"),
        ("test/pay_test.rb", ruby, "takes visa", "takes amex"),
        (
            "test/pay_test.rb",
            ruby,
            "test_takes_visa",
            "test_takes_amex",
        ),
        ("src/test/PayTest.kt", kotlin, "it's paid", "it's lost"),
    ];
    for (path, source, name, other) in cases {
        let named = search(path, source, &[other, name]);
        assert_eq!(
            (named.found.len(), unsure_names(&named)),
            (0, vec![name]),
            "{path}"
        );
    }
    // With letters written as numbers, nobody can look for a word.
    unsure("p.test.js", "it('Z\\u00fcrich', () => {", "Zürich");
    nothing("p.test.js", "it('Z\\u00fcrich', () => {", "takes visa");
    // Nothing in this name can be looked for.
    unsure("p.test.js", broken, "1 + 1");
}

#[test]
fn a_file_without_its_text_is_unsure_for_every_name() {
    let large = "a ".repeat(MB / 2 + 1);
    let names = ["takes visa", "a"];
    let search = |path, text: &Text, is_meant| {
        unsure_names(&tests_named(
            path,
            text,
            &names,
            is_meant,
            &mut Budget::default(),
        ))
    };

    for text in [Text::TooLarge(String::new()), Text::NotText(String::new())] {
        assert_eq!(search("p.test.js", &text, false), names);
        assert_eq!(search("p.rs", &text, false), names);
        assert_eq!(search("test/pay_test.rb", &text, false), names);
        // No runner looks there, unless somebody says so.
        assert_eq!(search("dist/pay.js", &text, false), [""; 0]);
        assert_eq!(search("dist/pay.js", &text, true), names);
    }
    let nothing = search("logo.png", &Text::NotText(String::new()), false);
    assert_eq!(nothing, [""; 0]);
    // This one can at least be searched.
    let large = Text::Whole(large);
    assert_eq!(search("p.test.js", &large, false), ["a"]);
    assert_eq!(search("dist/pay.js", &large, false), [""; 0]);
    let link = Text::Link("../pay.test.js".into());
    assert_eq!(search("p.test.js", &link, false), names);
}

#[test]
fn only_files_that_can_have_tests_are_read() {
    for path in [
        "src/pay.rs",
        "a/b.tsx",
        "a.py",
        "test/pay_test.rb",
        "a.bats",
        // No language that is known here, but the name says enough.
        "tests/pay_test.zig",
        "test/pay_test.gleam",
        "src/pay.test.vue",
        "tests/pay.robot",
        "test/pay.coffee",
    ] {
        assert!(can_have_tests(path), "{path}");
    }
    for path in [
        "pay.go",
        "README.md",
        "logo.png",
        "lib/pay.rb",
        "Cargo.lock",
        "tests/a.json",
        "tests/pay_test.json",
        "pay_test.snap",
        "test.log",
        "docs/test.md",
        ".github/workflows/test.yml",
        "lib/pay.zig",
        "latest.zig",
    ] {
        assert!(!can_have_tests(path), "{path}");
    }
}

/// Two of one name are as good as a thousand: nobody can tell which one is meant.
#[test]
fn very_many_tests_take_no_more_time_than_their_text() {
    let cases = [
        ("it('a', t => { t.skip(); });\n", 2),
        ("it(name, t => { t.skip('a'); });\n", 0),
    ];
    for (line, count) in cases {
        let steps = |times| {
            let source = line.repeat(times);
            work::take();
            assert_eq!(search("p.test.js", &source, &["a"]).found.len(), count);
            work::take()
        };
        let (few, many) = (steps(500), steps(5000));
        assert!(many < 12 * few, "{few} and {many} for {line}");
    }
}
