//! Files that try to hide something, or to use up time and memory.

use super::*;

const PATHS: [&str; 5] = [
    "src/a.rs",
    "a.test.tsx",
    "test_a.py",
    "a_test.go",
    "src/test/ATest.java",
];

#[test]
fn what_does_not_end_is_unreadable() {
    let cases = [
        ("src/a.rs", "/* fn a() {}"),
        ("src/a.rs", "const A: &str = \"x;"),
        ("src/a.rs", "const A: &str = r##\"x\"#;"),
        ("src/a.rs", "fn a() {"),
        ("a.ts", "const a = `x;"),
        ("a.ts", "const a = `${x;"),
        ("a.py", "a = '''x"),
        ("a.py", "a = 'x\n"),
        ("a.py", "a = (1"),
        ("a.go", "var a = `x"),
        ("A.java", "class A { String a = \"\"\"x; }"),
    ];
    for (path, now) in cases {
        let findings = found(path, "", now);
        assert_eq!(findings.len(), 1, "{now}");
        assert_eq!(findings[0].kind, WeakKind::Unreadable, "{now}");
        assert!(findings[0].line.is_some(), "{now}");
    }
}

#[test]
fn an_invisible_character_in_code_is_unreadable() {
    for path in PATHS {
        for hidden in ["\u{200b}", "\u{202e}", "\u{2066}", "\u{1}", "\u{e0001}"] {
            let now = format!("a{hidden}b");
            assert_eq!(
                kinds(path, "", &now),
                [WeakKind::Unreadable],
                "{path} {hidden:?}"
            );
        }
        assert_eq!(kinds(path, "", "\u{feff}\r\n"), [], "{path}");
    }
}

#[test]
fn another_unreadable_text_is_another_change() {
    let id = |now: &str| found("src/a.rs", "", now)[0].id.clone();
    assert_ne!(id("/* a"), id("/* b"));
}

/// Pieces that are likely to upset a scan, repeated many times.
const PIECES: &[&str] = &[
    "(",
    ")",
    "{",
    "[",
    "}",
    "'",
    "\"",
    "`",
    "`${",
    "\\'",
    "'\\",
    "/",
    "/*",
    "*/",
    "//",
    "#",
    "#[",
    "#[a]",
    "#[test]",
    "#[cfg_attr(a,",
    "#[allow(a)]",
    "#[allow(a)]\n",
    "r#",
    "r#\"",
    "'''",
    "\"\"\"",
    "@",
    "@Test ",
    "@Test(",
    "@a.",
    "it('a',",
    "it(",
    "it('a',()=>{",
    "it.each`",
    "it.",
    "it[",
    "it.skip(",
    "a b ",
    "def ",
    "def test_a():\n",
    "class A:\n",
    "if a:\n ",
    "@a\n",
    "\\\n",
    "t.Run(\"a\",",
    "t.Skip(",
    "{t.Skip()",
    "{ t.Skip() }",
    "func TestA(",
    "// eslint-disable-line a,",
    "/* eslint-disable-line */",
    "/* @ts-ignore */a",
    "# noqa ",
    "# noqa:a,",
    "//nolint:a,\n",
    " ",
    "\n",
    "\t\n",
    "\u{e9}",
    "\u{ff33}",
    "\\u0040",
    "<",
    "a/",
    "fn a",
    "mod a;",
    "mod a{",
    "if (false) ",
    "if (true) ",
    "false && ",
    "true || ",
    "if (0) a(); else ",
    "const a = () => ",
    "const a = it.skip ",
    "const {a} = ",
    "function a() {",
    "if true { return; ",
    "if false { ",
    "{ return; ",
    "loop { ",
    "try { ",
    "for (;;) { ",
    "do ",
    "describe('a',()=>{",
    "class A { @Test void a() { ",
    "abort() ",
    "for range a { a[0] = ",
    "a := []T{} ",
    "func TestA(t *testing.T) { for range a {",
    "a = b = ",
    "a, b: ",
    "// Output:\n",
    "while (0) ",
    "0 ? ",
    "\n1 ? ",
    "\n1 ? 1 : ",
    "a: ",
    "a: { ",
    "it('a',({skip})=>{skip();",
    "describe(",
    "m[a] ",
    "m[a]",
    "a, ",
    "&a ",
    "os.Exit(0) ",
    "if a { os.Exit(0) ",
    "if a { ",
    "/// ```\n",
    "/// ```text\n",
    "class A(B):\n __test__ = False\n",
    "/* eslint-disable a */ a\n/* eslint-enable a */\n",
    "#[allow(a)] mod a { ",
    "@SuppressWarnings(\"a\") class A { ",
    "expect(",
    "expect(a).not",
    "expect(a).b(1);\n",
    "expect(a).toBe(expect(",
    "assert(",
    "assert a and ",
    "assert not (",
    "assert!(!",
    "assert!(a.is_some()",
    "assert_eq!(a, ",
    "assertThat(a).b()",
    ".b(a)",
    "if a { t.Fatal() ",
    "it('a',()=>{expect(a).b(1);",
    "it('a',()=>{expect(a);});",
    "it.skip('a',()=>{a();});",
    "var a = []T{}\n",
    "func(a, ",
    "func a(a int) { a := 1 ",
    "/// ```\n/// // a\n/// ```\n",
    "//! ```\n",
    "for (; false;) ",
    "func TestMain(m *testing.M) { if a { os.Exit(0) ",
    "case a: return ",
    "checkA(",
    "it('a',()=>{if (a) {try { expect(a).b(1);",
    "= || assert!(a) ",
    "= func() { t.Fatal() ",
];

/// The same text with an end for each bracket that has none.
fn closed(text: &str) -> String {
    let mut open = Vec::new();
    for c in text.chars() {
        match c {
            '(' => open.push(')'),
            '{' => open.push('}'),
            '[' => open.push(']'),
            _ if open.last() == Some(&c) => drop(open.pop()),
            _ => {}
        }
    }
    text.chars().chain(open.into_iter().rev()).collect()
}

/// The steps that a check takes.
fn work(files: &[FilePair]) -> usize {
    work::take();
    weakened(files);
    work::take()
}

/// Whether twice the text takes about twice the steps.
fn grows_with(files: impl Fn(usize) -> Vec<FilePair>, size: usize) -> Result<(), String> {
    let (one, two) = (work(&files(size)), work(&files(2 * size)));
    let is_fine = two <= 5 * one / 2 + size;
    is_fine
        .then_some(())
        .ok_or_else(|| format!("{one} steps, then {two}"))
}

/// The same with short texts, which take less than half of the time. The factor
/// is as strict for what grows with the square. But a limit can still be filling
/// up in a short text, so long ones have the last word.
fn grows_with_short(files: impl Fn(usize) -> Vec<FilePair>) -> Result<(), String> {
    let (one, four) = (work(&files(2_000)), work(&files(8_000)));
    if four <= 49 * one / 10 + 2_000 {
        return Ok(());
    }
    grows_with(files, 8_000)
}

#[test]
fn work_grows_with_the_size_and_not_faster() {
    let mut wrong = Vec::new();
    for (turn, piece) in PIECES.iter().enumerate() {
        for (place, path) in PATHS.into_iter().enumerate() {
            let files = |size: usize| {
                let now = piece.repeat(size / piece.len());
                let line = piece.repeat(size / 2 / piece.len()).replace('\n', " ");
                let (now_closed, line_closed) = (closed(&now), closed(&line));
                let mut files = vec![pair(path, "", &now), pair(path, &now, &line)];
                if now_closed != now {
                    files.push(pair(path, &now_closed, &line_closed));
                }
                files
            };
            // Something could grow only in long texts, so each piece has one.
            let grown = if place == turn % PATHS.len() {
                grows_with(files, 8_000)
            } else {
                grows_with_short(files)
            };
            if let Err(steps) = grown {
                wrong.push(format!("{path} {piece:?}: {steps}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Code that uses up the steps, and code that searches for an end.
#[test]
fn work_ends_when_too_much_is_read() {
    let arrows = |size: usize| -> String {
        (0..size / 14)
            .map(|i| format!("let a{i:04}=()=>"))
            .collect()
    };
    let mut wrong = Vec::new();
    for piece in SEARCHES {
        let files = |size: usize| {
            let more = piece.repeat(size * 2 / 5 / piece.len());
            let text = format!("{};{more}", arrows(size * 3 / 5));
            vec![pair("a.test.ts", "", &text), pair("a.ts", "", &text)]
        };
        if let Err(steps) = grows_with(files, 10_000) {
            wrong.push(format!("{piece:?}: {steps}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let text = "\n1 ? ".repeat(20_000);
    let findings = found("a.ts", "", &text);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].kind, WeakKind::Unreadable);
}

const SEARCHES: [&str; 9] = [
    "if(0)", "if(1)", "while(0)", "do ", "0&&", "\n0&&", "\n0?", "\n1?", "\n1?1:",
];

#[test]
fn many_lost_rules_are_compared_quickly() {
    let rules = |name: &str, count: usize| -> String {
        (0..count)
            .map(|i| format!("#![deny({name}{i})]\n"))
            .collect()
    };
    assert_eq!(
        found("src/a.rs", &rules("a", 500), &rules("b", 500)).len(),
        101
    );
    let files = |size: usize| vec![pair("src/a.rs", &rules("a", size), &rules("b", size))];
    assert_eq!(grows_with(files, 2_000), Ok(()));
}

#[test]
fn many_statements_on_a_line_are_read_quickly() {
    let test = |piece: &str, size: usize| {
        format!("def test_a():\n  {}\n", piece.repeat(size / piece.len()))
    };
    for piece in ["a;", "a b;", "if a: b;", "if a: ", "with a: b; "] {
        let files = |size: usize| vec![pair("test_a.py", "", &test(piece, size))];
        assert_eq!(grows_with(files, 8_000), Ok(()), "{piece}");
    }
}

#[test]
fn many_assertions_are_compared_quickly() {
    let files = |size: usize| {
        let one = |i: usize, sum: usize| format!("expect(a{}).toBe({sum});\n", i % size);
        let test = |code: String| format!("it('a', () => {{\n{code}}});\n");
        let all = |sum: usize| test((0..size).map(|i| one(i, sum)).collect());
        // The last ones come first, so that none is in its place.
        let turned = test((0..size).rev().map(|i| one(i, 1)).collect());
        let tests = |sum: usize| -> String { (0..size).map(|i| test(one(i, sum))).collect() };
        vec![
            pair("a.test.ts", &all(1), &all(2)),
            pair("b.test.ts", &all(1), &turned),
            pair("c.test.ts", &tests(1), &tests(2)),
        ]
    };
    assert_eq!(grows_with(files, 1_000), Ok(()));
}

#[test]
fn a_file_with_too_many_long_conditions_ends_early() {
    let calls = |count: usize| {
        let code = "it.skip(".repeat(count) + &")".repeat(count);
        format!("it('a', () => {{ {code} }});")
    };
    assert_eq!(kinds("a.test.ts", "", &calls(3)), [WeakKind::TestSkipped]);
    assert_eq!(
        kinds("a.test.ts", "", &calls(2_000)),
        [WeakKind::Unreadable]
    );
}

#[test]
fn many_ranges_are_compared_quickly() {
    let files = |size: usize| {
        let text = |start: &str| -> String {
            let one = |i| format!("/* eslint-disable r{i} */\na{i}();\n");
            start.to_string() + &(0..size).map(one).collect::<String>()
        };
        vec![pair("a.ts", &text("x();\n"), &text("y();\n"))]
    };
    assert_eq!(grows_with(files, 2_000), Ok(()));
}

#[test]
fn deep_nesting_is_followed() {
    let deep = |inner: &str| {
        format!(
            "fn a() {{ {}{inner}{} }}\n",
            "(".repeat(90_000),
            ")".repeat(90_000)
        )
    };
    let now = format!("{}#[allow(x)]\nfn b() {{}}\n", deep("1"));
    assert_eq!(kinds("src/a.rs", &deep("1"), &now), [WeakKind::LintOff]);
}

#[test]
fn random_pieces_never_upset_the_scan() {
    let mut random = fastrand::Rng::with_seed(0x5eed);
    for _ in 0..20_000 {
        let mut text = |count: usize| -> String {
            (0..count)
                .map(|_| PIECES[random.usize(..PIECES.len())])
                .collect()
        };
        let (was, now) = (text(12), text(12));
        let path = PATHS[random.usize(..PATHS.len())];
        assert_eq!(kinds(path, &was, &was), kinds(path, &was, &was));
        let judged = weakened(&[pair(path, &was, &now)]);
        for weak in judged.weakened {
            let lines = was.lines().count().max(now.lines().count()) + 1;
            assert!(
                weak.line
                    .is_none_or(|line| line >= 1 && line as usize <= lines)
            );
            assert!(!weak.words.is_empty());
        }
    }
}

#[test]
fn control_characters_stay_as_data() {
    let was = "it('a\u{1b}[2J', () => { a(); });\n";
    assert_eq!(found("a.test.js", was, "")[0].was, was.trim());
}

/// Each of them is shown with its text, and all are in the same large file.
#[test]
fn many_gone_tests_are_shown_quickly() {
    let shapes: [fn(usize) -> String; 4] = [
        |size| "// a\n".repeat(size) + &"it('a', () => { b(); });".repeat(size),
        |size| {
            let tests = (0..size).map(|at| format!("it('a{at}', () => {{\n  b();\n}});\n"));
            tests.collect()
        },
        |size| {
            let checks = "  expect(b(1)).toBe(2);\n".repeat(size);
            format!("it('a', () => {{\n{checks}}});\n")
        },
        |size| {
            let (start, end) = ("expect(".repeat(size), ").toBe(2)".repeat(size));
            format!("it('a', () => {{\n  {start}b(){end};\n}});\n")
        },
    ];
    for (at, shape) in shapes.into_iter().enumerate() {
        let now = "it('a', () => {\n  c();\n});\n";
        let files = |size: usize| vec![pair("a.test.js", &shape(size), now)];
        assert!(!weakened(&files(10)).weakened.is_empty(), "{at}");
        assert_eq!(grows_with(files, 2_000), Ok(()), "{at}");
    }
}
