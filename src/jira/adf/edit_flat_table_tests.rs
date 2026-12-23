//! Tables that Markdown can't bring back as tables are not saved as plain text.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde_json::json;

use super::*;
use crate::jira::adf::from_markdown;
use crate::jira::adf::plain_table::{PlainTables, WITHOUT_TABLES, most_filled_cells};

/// A head of so many cells and so many short rows.
fn table(width: usize, rows: usize) -> String {
    let head = format!("{}|\n{}|\n", "|a".repeat(width), "|-".repeat(width));
    head + &"|b|\n".repeat(rows)
}

/// A table of Jira with two rows and two columns.
fn small() -> Value {
    let row = |kind: &str, words: [&str; 2]| {
        node("tableRow", &words.map(|words| node(kind, &[para(words)])))
    };
    json!({"type":"table","attrs":{"layout":"center"},"content":[
        row("tableHeader", ["A", "B"]), row("tableCell", ["one", "two"])]})
}

fn code(words: &str) -> Value {
    node("codeBlock", &[text(words)])
}

fn flat(story: &Editable, text: &str) -> Vec<usize> {
    let problem = story.close(text).expect_err("a table would become text");
    assert!(!problem.can_be_confirmed());
    assert_eq!(story.close_without(text, &[]), Err(problem.clone()));
    problem.flat_tables
}

#[test]
fn a_table_beside_very_wide_code_is_refused_only_if_edited() {
    let lines = |width: usize| format!("{}\n{}", "|".repeat(width), "x\n".repeat(400));
    let story = opened(&[small(), para("x"), code(&lines(700))]);
    assert_eq!(flat(&story, &story.text().replace("one", "new")), [2]);
    let new = closed(&story, &story.text().replace("x\n\n", "other\n\n"));
    assert_eq!((&new[0], &new[1]), (&small(), &para("other")));
    // The way out that the message gives.
    let shorter = story.text().replace(&lines(700), &lines(600));
    let new = closed(&story, &shorter.replace("one", "new"));
    assert_eq!(new[0]["type"], "table");
    assert_eq!(new[0]["attrs"], json!({"layout":"center"}));
}

/// Without tables, this is a heading with code below it. With them, all lines
/// are rows.
#[test]
fn a_table_that_looks_like_a_heading_with_code_does_not_break_the_parser() {
    let rows = "    |b|\n".repeat(520);
    let text = format!("{}===\n{rows}\n# Next\n", table(600, 0));
    let new = from_markdown(&text);
    let last = new["content"].as_array().and_then(|all| all.last());
    let next = json!({"type":"heading","attrs":{"level":1},"content":[text_node("Next")]});
    assert_eq!(last, Some(&next));
    assert_eq!(flat(&opened(&[]), &text), [2]);
}

#[test]
fn a_table_is_found_although_something_spans_its_lines() {
    let spans = [("`", "`"), ("<b x=\"", "\">"), ("[a](x \"", "\")")];
    for (start, end) in spans {
        let head = format!(
            "| Key {start}{}|\n{}|\n",
            "| b ".repeat(2999),
            "|-".repeat(3000)
        );
        let text = format!("{head}| x{end} | y |\n{}", "|b|\n".repeat(3000));
        assert_eq!(flat(&opened(&[]), &text), [2], "{start}");
        let nested = text.replace('\n', "\n  ");
        assert_eq!(flat(&opened(&[]), &format!("- {nested}")), [2], "{start}");
    }
}

#[test]
fn placeholders_in_a_table_that_is_refused_are_not_judged() {
    let story = opened(&[code("x"), node("paragraph", &[text("Ask "), anna()])]);
    for (width, rows) in [(101, 99), (3000, 3000)] {
        let large = table(width, rows);
        let written = "| \\{{code 1}} {{card 9}} \\{{mention 1: @Anna}} |\n";
        let text = format!("{}\n{large}{written}", story.text());
        let problem = story.close(&text).expect_err("too large");
        assert!(problem.unknown.is_empty(), "{:?}", problem.unknown);
        assert_eq!((problem.doubled, problem.missing), (vec![], vec![]));
        assert_eq!(problem.flat_tables, [8]);
        let nested = format!(
            "{}\n- a | {{{{card 9}}}}\n  :- | -\n  - x\n\n{large}",
            story.text()
        );
        let problem = story.close(&nested).expect_err("too large");
        assert_eq!(problem.unknown.is_empty(), rows == 3000);
        // Text beside the table is.
        let problem = story.close(&format!("{text}\n{{{{card 8}}}}\n"));
        assert_eq!(problem.expect_err("two problems").unknown, ["{{card 8}}"]);
    }
}

#[test]
fn a_table_above_the_most_number_of_cells_is_refused() {
    let story = opened(&[para("x"), small()]);
    // Too many cells, one row of them, and beyond what the parser can take.
    for (width, rows) in [(101, 99), (20_000, 0), (20_000, 1), (3000, 3000)] {
        let text = format!("{}\n{}", story.text(), table(width, rows));
        assert_eq!(flat(&story, &text), [8], "{width} x {rows}");
        let nested: String = table(width, rows)
            .lines()
            .map(|line| format!("> {line}\n"))
            .collect();
        assert_eq!(flat(&story, &format!("new\n\n{nested}")), [4]);
    }
    let problem = story.close(&format!("|a|\n|-|\n{}|\n", "|b".repeat(20_000)));
    assert_eq!(problem.expect_err("a wide row").wide_rows, [3]);
}

#[test]
fn an_edit_that_makes_a_table_too_large_is_refused() {
    let row = |kind: &str| node("tableRow", &vec![node(kind, &[para("b")]); 100]);
    let rows: Vec<_> = std::iter::once(row("tableHeader"))
        .chain((1..100).map(|_| row("tableCell")))
        .collect();
    let story = opened(&[node("table", &rows)]);
    let last = story.text().lines().last().expect("a row").to_string();
    assert_eq!(flat(&story, &format!("{}{last}\n", story.text())), [2]);
}

#[test]
fn a_small_table_beside_a_too_large_one_is_refused_only_if_edited() {
    let story = opened(&[small(), para("x")]);
    let large = table(3000, 3000);
    let same = format!("{}\n{large}", story.text());
    assert_eq!(flat(&story, &same), [8]);
    let both = same.replace("one", "new");
    assert_eq!(flat(&story, &both), [2, 8]);
}

#[test]
fn beside_a_too_large_table_only_tables_are_refused() {
    let large = table(3000, 3000);
    let line = large.lines().count();
    let story = opened(&[]);
    let after =
        "a | b\nc | d\n\n- x\n\n  ```\n  | a |\n  | - |\n  ```\n\n- p | q\n  :- | -\n  1 | 2\n";
    let text = format!("{large}\n{after}");
    assert_eq!(flat(&story, &text), [2, line + 13]);
    // Rows keep their lines, other text does not.
    let new = from_markdown(&text);
    assert_eq!(new["content"][1], para("a | b c | d"));
    let list = new["content"][2]["content"].as_array().expect("entries");
    let last = &list[1]["content"][0]["content"];
    let end = json!({"type":"hardBreak"});
    let rows = [
        text_node("p | q"),
        end.clone(),
        text_node(":- | -"),
        end,
        text_node("1 | 2"),
    ];
    assert_eq!(*last, json!(rows));
    let new = from_markdown(&format!("{large}\nfirst\nwords\n| a |\n| - |\n"));
    let words = new["content"][1]["content"].as_array().expect("words");
    assert_eq!(
        (&words[0], &words[2]),
        (&text_node("first words"), &text_node("| a |"))
    );
}

fn text_node(words: &str) -> Value {
    text(words)
}

#[test]
fn the_message_names_the_first_tables_and_a_way_out() {
    let message = |tables: usize| {
        let text = format!("{}\n", table(101, 99)).repeat(tables);
        let problem = opened(&[]).close(&text).expect_err("too large");
        assert_eq!(problem.flat_tables.len(), tables);
        problem.to_string()
    };
    let end = "would become plain text, because there are too many cells. \
        Split a large table, or shorten long lines of |.";
    assert_eq!(message(1), format!("The table in line 2 {end}"));
    assert_eq!(message(2), format!("The tables in lines 2, 104 {end}"));
    assert_eq!(
        message(5),
        format!("The tables in lines 2, 104, 206 and 2 more {end}")
    );
}

fn random_text(random: &mut fastrand::Rng) -> String {
    let wide = |cell: &str| cell.repeat(60) + "|";
    let wide = [
        wide("|a"),
        wide("|-"),
        wide("|:-"),
        wide("    |b"),
        wide("|a").repeat(2),
    ];
    let wide = wide.iter().map(String::as_str);
    let parts = [
        "|a|b|c|",
        "|-|-|-|",
        "|:-:|--|",
        "a|b",
        "-|-",
        "|a|",
        "|-|",
        "x",
        "",
        "",
        "```",
        "~~~",
        "    |-|-|",
        "    |x|y|",
        "> |a|b|",
        "> |-|-|",
        ">",
        "- |a|b|",
        "  |-|-|",
        "- ```",
        "  ```",
        "> ```",
        "---",
        "# h",
        "[a]: b",
        "<b>",
        "*a*|`b`",
        "|a|b|  ",
        ":-",
        "|a\\|b|",
        "===",
        "=",
        "--",
        "<div>",
        "    |b|",
        "|`a|b|",
        "|x`|",
        "`",
        "|a|<b x=\"|",
        "|\">|",
    ];
    let parts: Vec<&str> = parts.into_iter().chain(wide).collect();
    let lines = (0..random.usize(2..14)).map(|_| parts[random.usize(..parts.len())]);
    lines.collect::<Vec<_>>().join("\n")
}

/// Too low a guess would let the parser give up on a table.
#[test]
fn the_guess_of_the_cells_is_never_too_low() {
    let mut random = fastrand::Rng::with_seed(7);
    for _ in 0..20_000 {
        let text = random_text(&mut random);
        let events = Parser::new_ext(&text, WITHOUT_TABLES | Options::ENABLE_TABLES);
        let made = events.filter(|event| matches!(event, Event::End(TagEnd::TableCell)));
        let made = made.count();
        let guess = most_filled_cells(&text);
        assert!(guess >= made, "{guess} for {made} in\n{text}");
    }
}

#[test]
fn every_table_is_found_in_plain_text() {
    let mut random = fastrand::Rng::with_seed(8);
    for _ in 0..20_000 {
        let text = random_text(&mut random);
        let mut real = PlainTables::default();
        let events = Parser::new_ext(&text, WITHOUT_TABLES | Options::ENABLE_TABLES);
        for (event, range) in events.into_offset_iter() {
            if matches!(event, Event::Start(Tag::Table(_))) {
                real.add(&text, range.start);
            }
        }
        let mut plain = PlainTables::new(WITHOUT_TABLES);
        for (event, range) in Parser::new_ext(&text, WITHOUT_TABLES).into_offset_iter() {
            plain.follow(&text, &event, &range);
        }
        // Of rows that all look like dividers, it may take an earlier one.
        let is_near = |from: usize, to: usize| from <= to && !text[from..to].contains("\n\n");
        let is_missed = |at: &&usize| !plain.found.iter().any(|from| is_near(*from, **at));
        let missed: Vec<_> = real.found.iter().filter(is_missed).collect();
        assert!(
            missed.is_empty(),
            "{missed:?}, found {:?} in\n{text}",
            plain.found
        );
    }
}
