use super::*;

fn without_hints(text: &str) -> String {
    plain(text).text
}

/// The lines of the problems, and whether the text may be sent.
fn problems(text: &str) -> (Vec<usize>, bool) {
    let plain = plain(text);
    assert!(plain.problems.iter().all(|problem| problem.serious));
    let lines = plain.problems.iter().map(|problem| problem.line);
    let is_ready = !plain.problems.iter().any(|problem| problem.must_change);
    (lines.collect(), is_ready)
}

fn same(text: &str) {
    assert_eq!(without_hints(text), text);
}

#[test]
fn hints_are_removed() {
    assert_eq!(without_hints("a <!-- why? --> b"), "a  b");
    assert_eq!(without_hints("<!-- a -->x<!-- b -->"), "x");
    // The shortest ones that HTML knows.
    assert_eq!(without_hints("a<!-->b<!--->c<!---->d"), "abcd");
}

#[test]
fn a_line_with_only_a_hint_disappears() {
    assert_eq!(without_hints("a\n\n  <!-- b --> \nc\n"), "a\n\nc\n");
    assert_eq!(without_hints("a\n<!-- b --> <!-- c -->\nd"), "a\n\nd");
    assert_eq!(without_hints("a <!-- b -->\nc"), "a\nc");
}

#[test]
fn a_hint_can_span_lines() {
    assert_eq!(without_hints("a\n<!-- b\n\n# c\n-->\nd"), "a\n\nd");
    assert_eq!(without_hints("a <!-- b\n\nc --> d"), "a  d");
}

#[test]
fn a_hint_that_is_not_closed_goes_on_to_the_end() {
    assert_eq!(without_hints("a\n<!-- b\n\n# c\n"), "a\n");
    assert_eq!(without_hints("a <!-- b"), "a");
    assert_eq!(
        problems("a <!-- b -->\n\nc\n<!-- d\n\n# e"),
        (vec![4], true)
    );
    assert_eq!(problems("a <!-- b -->"), (vec![], true));
    assert_eq!(problems("```\n<!-- b\n```\n"), (vec![], true));
}

#[test]
fn a_hint_in_code_is_text() {
    same("```html\n<!-- a -->\n```\n");
    same("~~~\n<!-- a\n~~~\nb\n");
    same("- a\n\n  ```\n  <!-- b -->\n  ```\n");
    same("> ```\n> <!-- a -->\n> ```\n");
    same("a\n\n    <!-- b -->\n");
    same("write `<!-- a -->` here");
}

#[test]
fn a_hint_after_code_is_a_hint() {
    let code = "```\n<!-- a -->\n```\n";
    assert_eq!(without_hints(&format!("{code}<!-- b -->\n")), code);
    // The quote ends the code in it.
    let quote = "> ```\n> a\n\n";
    assert_eq!(without_hints(&format!("{quote}<!-- b -->\n")), quote);
    assert_eq!(without_hints("a ` b <!-- c -->"), "a ` b");
}

#[test]
fn code_in_a_hint_is_part_of_the_hint() {
    assert_eq!(without_hints("<!--\n```\na\n```\n-->\nb"), "b");
    // The empty line ends the paragraph, so Markdown sees code from here on.
    let text = "a <!-- b\n\n```\n-->\nc <!-- d --> e";
    assert_eq!(without_hints(text), "a\nc  e");
    let text = "a <!-- b\n\n```\n-->\n```\n<!-- c -->\n```\n";
    assert_eq!(without_hints(text), "a\n```\n<!-- c -->\n```\n");
}

/// Markdown reads the hint as the end of the paragraph.
#[test]
fn a_hint_between_two_lines_leaves_an_empty_line() {
    assert_eq!(without_hints("a\n<!-- b -->\nc"), "a\n\nc");
    assert_eq!(without_hints("a\n<!-- b -->\n  <!-- c -->\nd"), "a\n\nd");
    assert_eq!(without_hints("a\n<!-- b -->\n\nc"), "a\n\nc");
    assert_eq!(without_hints("a\n<!-- b -->\n<!-- c -->\n"), "a\n");
    assert_eq!(without_hints("<!-- b -->\nc"), "c");
}

#[test]
fn inline_code_keeps_only_a_whole_hint() {
    same("`<!-- a --> <!-- b -->`");
    assert_eq!(without_hints("`a <!-- b` c --> d"), "`a  d");
    assert_eq!(without_hints("`<!-- a --> <!-- b` c --> d"), "`  d");
    assert_eq!(problems("`<!--` opens one"), (vec![1], true));
}

/// What the user typed as code is left out here.
#[test]
fn a_hint_that_starts_in_code_and_ends_after_it_is_a_problem() {
    let text = "a\n\nuse `<!--` to open and `-->` to close\n";
    assert_eq!(without_hints(text), "a\n\nuse `` to close\n");
    assert_eq!(problems(text), (vec![3], true));
    assert_eq!(problems("`a <!-- b` c --> d"), (vec![1], true));
    // Code for us, but perhaps not for Jira.
    let table = "|---|\n| ` | <!-- a --> | ` |\n";
    assert_eq!(problems(table), (vec![2], true));
    assert_eq!(problems("`<!-- a -->` <!-- b --> `c`"), (vec![], true));
}

/// The first one was perhaps meant to end before the text in between.
#[test]
fn a_hint_in_a_hint_is_a_problem() {
    let text = "<!-- a -->\n<!-- who\n\nA buyer\n\n<!-- why -->\nTo pay\n<!-- b\n<!-- c -->";
    assert_eq!(without_hints(text), "To pay\n");
    assert_eq!(problems(text), (vec![2, 8], true));
    // One problem is enough for one hint.
    assert_eq!(problems("a `<!-- b` <!-- c --> d"), (vec![1], true));
    assert_eq!(problems("a <!-- b <!-- c"), (vec![1], true));
    assert_eq!(problems("a <!--> b <!-- c -->"), (vec![], true));
}

/// Nobody typed it as one.
#[test]
fn what_turns_into_a_hint_is_a_problem() {
    assert_eq!(problems("a\n<!<!-- a -->-- b -->c"), (vec![2], true));
}

/// In a table the first `|` ends the code.
#[test]
fn code_that_a_table_cuts_keeps_no_hint() {
    let table = |row: &str| format!("text\n\n| a | b |\n|---|:-:|\n{row}\n");

    assert_eq!(
        without_hints(&table("| ` | <!-- a --> | ` |")),
        table("| ` |  | ` |")
    );
    same(&table("| `<!-- a -->` |"));
    same(&table("| `x \\| <!-- a -->` |"));
    same("a `b | <!-- c -->` d");
}

#[test]
fn nothing_that_is_left_reads_as_a_hint() {
    assert_eq!(without_hints("<!<!-- a -->-- b -->c"), "c");
    assert_eq!(problems("a\n<!<!-- a -->-- b"), (vec![2], true));
}

/// It was code before, so it still has to be code.
#[test]
fn code_after_a_removed_hint_stays_code() {
    let text = "a\n<!-- b -->\n    <!-- c -->\n";

    assert_eq!(without_hints(text), "a\n\n    <!-- c -->\n");
}

/// Each empty line makes the parser start again. Without a limit this takes
/// minutes; the time leaves room for a busy computer.
#[test]
fn a_text_with_too_many_hints_is_not_ready() {
    let started = std::time::Instant::now();
    let many = format!("a\n{}", "b <!--\n\n-->".repeat(6_000));
    let nested = [
        "a\n",
        &"<!".repeat(20),
        "<!-- b -->",
        &"-- c -->".repeat(20),
    ]
    .concat();

    for text in [&many, &nested] {
        let plain = plain(text);
        assert_eq!(&plain.text, text, "nothing is removed");

        let [problem] = &plain.problems[..] else {
            panic!("{:?}", plain.problems);
        };
        assert!(problem.serious && problem.must_change);
        assert!(problem.line > 1 && problem.line < 200);
        assert!(problem.message.contains("too many hints"), "{problem:?}");
    }

    let took = started.elapsed();
    assert!(took.as_secs() < 30, "{took:?}");
    let some = "b <!--\n\n-->".repeat(40);
    assert!(plain(&some).problems.is_empty());
    assert_eq!(without_hints(&some), "b ".repeat(39) + "b");
}

#[test]
fn random_text_never_keeps_a_hint_outside_of_code() {
    const PARTS: [&str; 16] = [
        "<!--", "-->", "\n", "\n\n", "```\n", "`", "    ", "- ", "> ", "# ", "a", " ", "|", "~~~",
        "<", "é",
    ];
    let mut random = fastrand::Rng::with_seed(7);
    for _ in 0..20_000 {
        let length = random.usize(1..14);
        let text: String = (0..length).map(|_| PARTS[random.usize(..16)]).collect();

        let sent = plain(&text);
        assert!(!sent.problems.iter().any(|problem| problem.must_change));
        let sent = sent.text;

        assert_eq!(without_hints(&sent), sent, "{text:?}");
        assert_eq!(problems(&sent), (vec![], true), "{text:?}");
        let has_code = ["`", "~~~", "    "].iter().any(|mark| text.contains(mark));
        assert!(has_code || !sent.contains("<!--"), "{text:?}");
    }
}
