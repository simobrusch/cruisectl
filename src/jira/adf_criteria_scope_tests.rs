//! Where a section with criteria starts and ends, and what in it is one.

use serde_json::{Value, json};

use super::criteria_cases::{bold_line, bullets, expand, found, heading, row};
use super::{node, para, text};
use crate::domain::samples;
use crate::domain::{Block, StoryDetails};
use crate::jira::adf::{criteria, read};

pub(super) fn bold(words: &str) -> Value {
    json!({"type":"text","text":words,"marks":[{"type":"strong"}]})
}

pub(super) fn line(parts: &[Value]) -> Value {
    node("paragraph", parts)
}

pub(super) fn new_line() -> Value {
    json!({"type":"hardBreak"})
}

pub(super) fn code(words: &str) -> Value {
    node("codeBlock", &[text(words)])
}

pub(super) fn table(rows: &[&[&str]]) -> Value {
    let rows: Vec<_> = rows.iter().map(|cells| row("tableCell", cells)).collect();
    node("table", &rows)
}

#[test]
fn a_known_other_title_ends_the_section() {
    for words in [
        "Out of scope",
        "Not in scope:",
        "Non-goals",
        "Open questions (2)",
        "Questions",
        "📝 Notes",
        "Design",
        "Links",
        "Nicht im Umfang",
        "Offene Fragen",
        "Notizen",
        "Hinweise",
    ] {
        for title in [heading(words), bold_line(words), expand(words, &[])] {
            let content = [
                heading("AC"),
                bullets(&["a"]),
                title,
                bullets(&["not this"]),
            ];
            assert_eq!(found(&content), ["a"], "{words}");
        }
    }
    let inside = [bullets(&["a"]), bold_line("Notes"), bullets(&["not this"])];
    assert_eq!(found(&[expand("AC", &inside)]), ["a"]);
    let same_line = line(&[bold("Out of scope:"), text(" Amex")]);
    assert_eq!(found(&[heading("AC"), para("Visa"), same_line]), ["Visa"]);
}

#[test]
fn a_sentence_that_starts_like_a_title_is_none() {
    let sentence = line(&[bold("Notes"), text(" can be saved")]);
    assert_eq!(found(&[heading("AC"), sentence]), ["Notes can be saved"]);
    let content = [line(&[bold("AC"), text(" power works")]), bullets(&["a"])];
    assert!(found(&content).is_empty());
}

#[test]
fn paragraphs_after_a_list_do_not_count() {
    let content = [
        heading("AC"),
        para("first"),
        bullets(&["a"]),
        para("Ask Lena."),
        table(&[&["b"]]),
        para("Ask Priya."),
        bullets(&["c"]),
    ];
    assert_eq!(found(&content), ["first", "a", "b", "c"]);
}

#[test]
fn placeholders_are_no_criteria() {
    let hint = json!({"type":"placeholder","attrs":{"text":"Write them here"}});
    let blank = ["TBD", "Todo:", "n/a", "None.", "-", "...", "…", "(tbd)"];
    for words in blank {
        let list = bullets(&[words]);
        for content in [para(words), list, table(&[&["1", words]]), code(words)] {
            assert!(found(&[heading("AC"), content]).is_empty(), "{words}");
        }
    }
    assert!(found(&[heading("AC"), line(&[hint])]).is_empty());
    assert_eq!(
        found(&[heading("AC"), para("None is lost")]),
        ["None is lost"]
    );
}

#[test]
fn a_row_needs_words() {
    let rows = table(&[&["1", ""], &["2", "3"], &["4", "Visa works"], &["Amex", ""]]);
    assert_eq!(found(&[heading("AC"), rows]), ["4 | Visa works", "Amex"]);
}

#[test]
fn a_first_row_of_short_titles_is_no_criterion() {
    for titles in [
        ["No.", "Criterion"],
        ["Criteria", "Done"],
        ["#", "Kriterium"],
        ["Given", "Then"],
    ] {
        let rows = table(&[&titles, &["1", "Visa works"]]);
        assert_eq!(
            found(&[heading("AC"), rows]),
            ["1 | Visa works"],
            "{titles:?}"
        );
    }
    let long = "Criteria of the bank are met whenever somebody pays by card";
    let rows = table(&[&["Criterion", long], &["2", "Visa works"]]);
    assert_eq!(found(&[heading("AC"), rows]).len(), 2);
}

#[test]
fn bold_criteria_count_in_lists_and_tables() {
    let entry = node("listItem", &[line(&[bold("Visa works")])]);
    let list = node("bulletList", &[entry]);
    assert_eq!(found(&[heading("AC"), list]), ["Visa works"]);
    let bold_row = |words: &str| node("tableRow", &[node("tableCell", &[line(&[bold(words)])])]);
    let all = node("table", &[bold_row("Visa works"), bold_row("Amex works")]);
    assert_eq!(found(&[heading("AC"), all]), ["Visa works", "Amex works"]);
    let one = node("table", &[row("tableCell", &["Fast"]), bold_row("Safe")]);
    assert_eq!(found(&[heading("AC"), one]), ["Fast", "Safe"]);
    let unfilled = node("table", &[bold_row("Result"), row("tableCell", &[""])]);
    assert!(found(&[heading("AC"), unfilled]).is_empty());
}

#[test]
fn a_title_can_share_the_paragraph_with_its_text() {
    let forms = [
        line(&[bold("Acceptance criteria:"), text(" Visa works")]),
        line(&[bold("Acceptance criteria"), text(": Visa works")]),
        line(&[bold("Acceptance criteria"), new_line(), text("Visa works")]),
        line(&[text("Acceptance criteria:"), new_line(), text("Visa works")]),
    ];
    for form in forms {
        assert_eq!(found(std::slice::from_ref(&form)), ["Visa works"], "{form}");
        let content = [form, para("Amex works"), bold_line("Notes"), para("no")];
        assert_eq!(found(&content), ["Visa works", "Amex works"]);
    }
}

#[test]
fn a_plain_line_right_above_a_list_is_a_title() {
    let title = para("Acceptance criteria:");
    for list in [bullets(&["a"]), table(&[&["a"]]), code("a")] {
        assert_eq!(found(&[title.clone(), list]), ["a"]);
    }
    assert!(found(&[para("Acceptance criteria"), bullets(&["b"])]).is_empty());
}

pub(super) const SCENARIO: &str = "Scenario: pay\n  Given a card\n  Then it works";

#[test]
fn code_counts_only_without_other_criteria() {
    let both = [heading("AC"), code(SCENARIO), code("fn pay()")];
    assert_eq!(found(&both), [SCENARIO, "fn pay()"]);
    for other in [para("Visa works"), bullets(&["Visa works"])] {
        let content = [heading("AC"), other, code("fn pay()")];
        assert_eq!(found(&content), ["Visa works"]);
    }
    let quoted = node("blockquote", &[code(SCENARIO)]);
    assert!(found(&[heading("AC"), quoted]).is_empty());
}

#[test]
fn code_after_a_colon_counts() {
    let content = [heading("AC"), para("All of these:"), code(SCENARIO)];
    assert_eq!(found(&content), [SCENARIO]);
}

#[test]
fn code_in_an_entry_is_only_a_criterion_as_a_scenario() {
    let entry = |inside| node("listItem", &[para("Visa works"), code(inside)]);
    let list = |inside| node("bulletList", &[entry(inside)]);
    assert_eq!(found(&[heading("AC"), list("fn pay()")]), ["Visa works"]);
    let both = found(&[heading("AC"), list(SCENARIO)]);
    assert_eq!(both, ["Visa works", SCENARIO]);
}

#[test]
fn code_in_a_bug_has_to_be_a_scenario() {
    let title = || heading("What should happen");
    for start in [
        "Given",
        "When",
        "Then",
        "Scenario:",
        "scenario outline:",
        "Feature:",
        "Angenommen",
        "Wenn",
        "Dann",
        "Szenario:",
    ] {
        let words = format!("\n  {start} a card\n  Given b\n  Then it works");
        assert_eq!(found(&[title(), code(&words)]).len(), 1, "{start}");
    }
    for words in ["thenable()", "panic at card.rs:3"] {
        assert!(found(&[title(), code(words)]).is_empty(), "{words}");
    }
}

/// The detail view shows criteria of their own only if they aren't there yet.
#[test]
fn criteria_of_the_description_are_found_in_it() {
    let entry = node("listItem", &[para("a"), bullets(&["x"]), para("tail of a")]);
    let contents = [
        vec![heading("AC"), node("bulletList", &[entry])],
        vec![heading("AC"), code(SCENARIO)],
        vec![line(&[bold("AC:"), text(" Visa works")])],
        vec![line(&[text("AC:"), new_line(), text("Visa works")])],
        vec![line(&[
            text("AC:"),
            new_line(),
            text("Visa"),
            new_line(),
            text("Amex"),
        ])],
        vec![para(
            "Expected result: Visa works\nActual result: It crashes",
        )],
        vec![heading("AC"), table(&[&["1", "Visa works"]])],
        vec![heading("AC"), node("panel", &[para("Visa works")])],
    ];
    for content in contents {
        let description: Vec<Block> = read(&super::doc(&content));
        let details = StoryDetails {
            criteria: criteria(&description),
            description,
            ..samples::details()
        };
        assert!(!details.criteria.is_empty(), "{content:?}");
        assert!(details.has_criteria_in_description(), "{content:?}");
    }
}
