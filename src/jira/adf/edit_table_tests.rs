//! Tables that are too wide, too large or edited.

use serde_json::json;

use super::*;
use crate::jira::adf::from_markdown;

const MANY: usize = 2000;

fn row(kind: &str, words: &[&str]) -> Value {
    let cells: Vec<_> = words.iter().map(|w| node(kind, &[para(w)])).collect();
    node("tableRow", &cells)
}

/// A table of Jira with a head and rows of these widths.
fn sized(head: usize, rows: &[usize]) -> Value {
    let rows = rows
        .iter()
        .map(|width| row("tableCell", &vec!["b"; *width]));
    let head = std::iter::once(row("tableHeader", &vec!["a"; head]));
    node("table", &head.chain(rows).collect::<Vec<_>>())
}

/// Many short rows and one wide row below them.
fn one_wide_row() -> String {
    format!("|a|\n|-|\n{}{}|\n", "|b|\n".repeat(MANY), "|c".repeat(MANY))
}

/// A wide head and many short rows below it.
fn wide_head() -> String {
    let head = format!("{}|\n{}|\n", "|a".repeat(3000), "|-".repeat(3000));
    head + &"|b|\n".repeat(3000)
}

/// How often a letter stands in the texts of a document.
fn count(json: &Value, letter: char) -> usize {
    match json {
        Value::Array(all) => all.iter().map(|json| count(json, letter)).sum(),
        Value::Object(fields) => {
            let own = fields.get("text").and_then(Value::as_str).unwrap_or("");
            let deeper = fields.get("content").map_or(0, |json| count(json, letter));
            own.matches(letter).count() + deeper
        }
        _ => 0,
    }
}

#[test]
fn a_row_wider_than_its_table_is_a_problem() {
    let table = node(
        "table",
        &[
            row("tableHeader", &["A", "B"]),
            row("tableCell", &["one", "two"]),
        ],
    );
    let story = opened(&[para("x"), table]);
    let wide = story
        .text()
        .replace("| one | two |", "| one | more | two |");
    let problem = story.close(&wide).expect_err("a cell would get lost");
    assert_eq!(problem.wide_rows, [5]);
    assert!(!problem.can_be_confirmed());
    assert_eq!(
        problem.to_string(),
        "Line 5 has more cells than the first row of its table. For a sign inside a cell, write \\|."
    );
    // A new table, in a list, without signs at the edges.
    let story = opened(&[]);
    let new = "- x\n\n  A | B\n  --- | ---\n  1 | 2 \\| 3\n  1 | 2 | 3";
    let problem = story.close(new).expect_err("a cell would get lost");
    assert_eq!(problem.wide_rows, [6]);
    assert!(
        story
            .close("| A | B |\n| - | - |\n| 1 |\n| `a\\|b` | 2 |  \n")
            .is_ok()
    );
}

#[test]
fn many_wide_rows_make_a_short_message() {
    let wide = |rows: usize| {
        let text = format!("|a|\n|-|\n{}", "|b|c|\n".repeat(rows));
        let problem = opened(&[]).close(&text).expect_err("cells would get lost");
        assert_eq!(problem.wide_rows.len(), rows);
        problem.to_string()
    };
    let three = "Line 3 has more cells than the first row of its table. \
        Line 4 has more cells than the first row of its table. \
        Line 5 has more cells than the first row of its table.";
    let hint = "For a sign inside a cell, write \\|.";
    assert_eq!(wide(3), format!("{three} {hint}"));
    assert_eq!(wide(4), format!("{three} So does 1 more line. {hint}"));
    assert_eq!(wide(900), format!("{three} So do 897 more lines. {hint}"));
}

#[test]
fn one_wide_row_does_not_widen_the_others() {
    let text = one_wide_row();
    let new = from_markdown(&text);
    assert_eq!(problems(&new), [] as [&str; 0]);
    let rows = new["content"][0]["content"].as_array().expect("a table");
    assert_eq!(rows.len(), MANY + 2);
    for row in rows {
        assert_eq!(row["content"].as_array().map(Vec::len), Some(1));
    }
    assert_eq!((count(&new, 'b'), count(&new, 'c')), (MANY, MANY));
    let size = new.to_string().len();
    assert!(size < 60 * text.len(), "{size} bytes");

    let problem = opened(&[]).close(&text).expect_err("not a clean table");
    assert_eq!(problem.wide_rows, [MANY + 3]);
    assert!(problem.to_string().len() < 200);

    let rows: Vec<_> = std::iter::repeat_n(1, MANY).chain([MANY]).collect();
    let jira = [sized(1, &rows)];
    let story = opened(&jira);
    assert_eq!(
        story.text(),
        "{{table 1: \"a b b b b b b b b b b b b b b b…\"}}\n"
    );
    assert_eq!(closed(&story, story.text()), json!(jira));
}

#[test]
fn a_wide_head_does_not_widen_many_short_rows() {
    let text = wide_head();
    let new = from_markdown(&text);
    assert_eq!(problems(&new), [] as [&str; 0]);
    let words = &new["content"][0];
    assert_eq!(words["type"], "paragraph");
    assert_eq!((count(words, 'a'), count(words, 'b')), (3000, 3000));
    // Each row stays in its line.
    let breaks = words["content"].as_array().expect("words").iter();
    let breaks = breaks.filter(|word| word["type"] == "hardBreak");
    assert_eq!(breaks.count(), 3001);
    let size = new.to_string().len();
    assert!(size < 20 * text.len(), "{size} bytes");
    let story = opened(&[sized(3000, &vec![1; 3000])]);
    assert!(story.text().starts_with("{{table 1: "), "{}", story.text());
    assert!(story.text().len() < 100);
}

#[test]
fn what_follows_a_very_wide_table_stays_behind_it() {
    let table = wide_head();
    let new = from_markdown(&format!(
        "{table}\n# Next\n\n---\n\nafter\n\n| x |\n| - |\n"
    ));
    assert_eq!(problems(&new), [] as [&str; 0]);
    let blocks = new["content"].as_array().expect("blocks");
    let kinds: Vec<_> = blocks.iter().map(|block| block["type"].clone()).collect();
    let paragraph = "paragraph";
    // The small table is not read as one either.
    let expected = [paragraph, "heading", "rule", paragraph, paragraph];
    assert_eq!(kinds, expected);
    assert_eq!(
        (count(&blocks[0], 'a'), count(&blocks[0], 'b')),
        (3000, 3000)
    );
    let quoted: String = table.lines().map(|line| format!("> {line}\n")).collect();
    let new = from_markdown(&format!("{quoted}\nafter\n"));
    assert_eq!(problems(&new), [] as [&str; 0]);
    assert_eq!(count(&new, 'b'), 3000);
    assert_eq!(new["content"][1], para("after"));
    // A table that wasn't touched is still known.
    let jira = [table_of_jira(), para("old")];
    let story = opened(&jira);
    let problem = story.close(&format!("{}\n{table}", story.text()));
    assert_eq!(
        problem.expect_err("one table is too large").flat_tables,
        [8]
    );
}

#[test]
fn other_text_does_not_count_for_a_table() {
    let wide = format!("{}|\n{}|\n", "|a".repeat(500), "|-".repeat(500));
    let new = from_markdown(&format!("{wide}\n{}", "- more\n".repeat(600)));
    assert_eq!(new["content"][0]["type"], "table");
}

fn table_of_jira() -> Value {
    json!({"type":"table","attrs":{"layout":"center"},
        "content":[row("tableHeader", &["A"]), row("tableCell", &["one"])]})
}

#[test]
fn a_table_has_a_most_number_of_cells() {
    // With the head, 100 rows of 100 cells are allowed.
    let most = sized(100, &[100; 99]);
    let story = opened(std::slice::from_ref(&most));
    assert!(story.text().starts_with("| a | a |"));
    let new = from_markdown(story.text());
    assert_eq!(new["content"], json!([most]));

    let story = opened(&[sized(100, &[100; 100])]);
    assert!(story.text().starts_with("{{table 1: "));
}

#[test]
fn a_table_that_is_too_large_stays_as_it_was_typed() {
    let rows = "> | *b* | c |\n".repeat(5000);
    let story = opened(&[node("paragraph", &[text("x "), anna()])]);
    let held = "{{mention 1: @Anna}}";
    let typed = format!("> | a | {held} |\n> | --- | --- |\n{rows}> | d | e | f |\n");
    let problem = story.close(&typed).expect_err("too large");
    assert_eq!((problem.flat_tables, problem.missing), (vec![2], vec![]));

    let document = from_markdown(&typed.replace(held, "x"));
    let words = &document["content"][0]["content"][0]["content"];
    assert_eq!(words[0], text("| a | x |"));
    assert_eq!(words[1], json!({"type":"hardBreak"}));
    assert_eq!(words[2], text("| --- | --- |"));
    assert_eq!(words[4], text("| *b* | c |"));
    let last = words.as_array().and_then(|all| all.last());
    assert_eq!(last, Some(&text("| d | e | f |")));
}

#[test]
fn an_edited_table_gets_no_empty_attributes() {
    let table = |attrs: Value| {
        let rows = [row("tableHeader", &["A"]), row("tableCell", &["one"])];
        json!({"type":"table","attrs":attrs,"content":rows})
    };
    let attrs = json!({"layout":"center","localId":null,"width":null});
    let new = edited(&[table(attrs)], "one", "two");
    assert_eq!(new[0]["attrs"], json!({"layout":"center"}));
    let new = edited(&[table(json!({"localId":null}))], "one", "two");
    assert_eq!(new[0].get("attrs"), None);
}

#[test]
fn many_tables_have_a_common_most_number_of_cells() {
    let head = format!("{}|\n{}|\n", "|a".repeat(100), "|-".repeat(100));
    let text = format!("{head}{}\n", "|b|\n".repeat(98)).repeat(20);
    let new = from_markdown(&text);
    let blocks = new["content"].as_array().expect("blocks");
    let tables = blocks.iter().filter(|block| block["type"] == "table");
    assert_eq!((tables.count(), blocks.len()), (1, 20));
    assert_eq!((count(&new, 'a'), count(&new, 'b')), (2000, 20 * 98));
    let size = new.to_string().len();
    assert!(size < 60 * text.len(), "{size} bytes");
}
