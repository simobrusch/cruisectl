//! Which of several titles counts, and what ends the group below it.

use serde_json::{Value, json};

use super::criteria_cases::{bold_line, bullets, expand, found, heading, row};
use super::criteria_scope_cases::{SCENARIO, bold, code, line, new_line, table};
use super::{node, para, text};

pub(super) fn at_level(level: u8, words: &str) -> Value {
    json!({"type":"heading","attrs":{"level":level},"content":[text(words)]})
}

#[test]
fn a_definition_of_done_never_replaces_the_criteria() {
    let done = || {
        [
            heading("Definition of done"),
            bullets(&["Code is reviewed"]),
        ]
    };
    let [title, list] = done();
    assert!(found(&[title, list]).is_empty());
    for blank in [
        vec![heading("Acceptance criteria"), para("TBD")],
        vec![heading("Acceptance criteria")],
        vec![bold_line("Acceptance criteria"), bullets(&["..."])],
        vec![expand("Acceptance criteria", &[])],
        vec![para("Acceptance criteria: TBD")],
        vec![node("panel", &[heading("AC")])],
    ] {
        let [title, list] = done();
        for title in [
            title,
            at_level(4, "DoD"),
            bold_line("Definition of done"),
            para("Definition of done:"),
            expand("Definition of done", &[]),
        ] {
            let content = [&blank[..], &[title, list.clone()]].concat();
            assert!(found(&content).is_empty(), "{content:?}");
        }
    }
    let together = [heading("Acceptance criteria / DoD"), bullets(&["a"])];
    assert_eq!(found(&together), ["a"]);
}

#[test]
fn empty_criteria_are_not_filled_from_another_title() {
    let content = [
        heading("Expected result"),
        para("The page opens"),
        heading("Acceptance criteria"),
        para("TBD"),
    ];
    assert!(found(&content).is_empty());
    assert_eq!(found(&content[..2]), ["The page opens"]);
}

#[test]
fn a_smaller_heading_belongs_to_the_criteria() {
    let content = [
        heading("AC"),
        at_level(3, "Buttons"),
        bullets(&["Button is blue"]),
        at_level(3, "API"),
        bullets(&["Returns 200"]),
        at_level(4, "New links"),
        bullets(&["Open in a new tab"]),
        at_level(3, "Definition of done"),
        bullets(&["Reviewed"]),
        heading("Design"),
        bullets(&["not this"]),
    ];
    let all = [
        "Button is blue",
        "Returns 200",
        "Open in a new tab",
        "Reviewed",
    ];
    assert_eq!(found(&content), all);
}

#[test]
fn only_a_known_bold_title_ends_the_group() {
    let content = [
        bold_line("Acceptance criteria"),
        bold_line("API"),
        bullets(&["Returns 200"]),
        bold_line("Buttons"),
        bullets(&["Blue"]),
        bold_line("Links"),
        bullets(&["not this"]),
    ];
    assert_eq!(found(&content), ["Returns 200", "Blue"]);
}

#[test]
fn a_criterion_can_start_with_its_topic() {
    let links = line(&[bold("Links:"), text(" open in a new tab")]);
    let content = [heading("AC"), links, para("Design: as in the picture")];
    assert_eq!(
        found(&content),
        ["Links: open in a new tab", "Design: as in the picture"]
    );
}

#[test]
fn the_actual_result_is_no_criterion() {
    for other in [
        "Actual result",
        "Actual results",
        "Actual behavior",
        "Actual behaviour",
        "What happens",
        "Steps to reproduce",
        "How to reproduce",
        "Tatsächliches Verhalten",
        "Schritte",
    ] {
        let title = format!("{other}:");
        let expected = [bold("Expected result:"), text(" The page opens")];
        let actual = [bold(&title), text(" It crashes")];
        let one = [&expected[..], &[new_line()], &actual].concat();
        let plain = format!("Expected result: The page opens\n{title} It crashes");
        for content in [
            vec![line(&expected), line(&actual)],
            vec![line(&one)],
            vec![para(&plain)],
            vec![
                para("Expected result: The page opens"),
                para(&title),
                para("It crashes"),
            ],
        ] {
            assert_eq!(found(&content), ["The page opens"], "{content:?}");
        }
    }
}

#[test]
fn a_known_title_can_start_a_plain_paragraph() {
    assert_eq!(
        found(&[para("Expected result: The page opens")]),
        ["The page opens"]
    );
    let below = [
        para("Acceptance criteria:"),
        para("Visa works"),
        para("Amex works"),
    ];
    assert_eq!(found(&below), ["Visa works", "Amex works"]);
    let bold_all = line(&[bold("AC: Visa works")]);
    assert_eq!(found(&[bold_all]), ["Visa works"]);
    let inside = para("As I said\nExpected result: The page opens");
    assert_eq!(found(&[inside]), ["The page opens"]);
    for none in ["We need acceptance criteria: soon", "Account: Visa works"] {
        assert!(found(&[para(none)]).is_empty(), "{none}");
    }
}

#[test]
fn a_first_row_with_a_criterion_is_kept() {
    for rows in [
        &[&["Scenario", "Pay by Visa"][..], &["Expected", "It works"]][..],
        &[&["Criterion", "Visa works"]],
    ] {
        assert_eq!(
            found(&[heading("AC"), table(rows)]).len(),
            rows.len(),
            "{rows:?}"
        );
    }
    let head_only = table(&[&["#", "Criterion"]]);
    assert!(found(&[heading("AC"), head_only]).is_empty());
    let one_row = node("table", &[row("tableHeader", &["1", "Visa works"])]);
    assert_eq!(found(&[heading("AC"), one_row]), ["1 | Visa works"]);
}

#[test]
fn a_scenario_can_start_with_tags_and_comments() {
    for before in ["@smoke", "# language: de", "@a @b\n\n  # why"] {
        let words = format!("{before}\n{SCENARIO}");
        let content = [heading("Expected result"), code(&words)];
        assert_eq!(found(&content), [SCENARIO]);
    }
    let program = code("# Scenario\nfn main() {}");
    assert!(found(&[heading("Expected result"), program]).is_empty());
}

/// An address isn't a part of the title.
#[test]
fn a_title_can_be_a_link() {
    for href in [
        "/wiki/spaces/SHOP/pages/1234567890/Criteria",
        "file://share/a-long-name/criteria.pdf",
    ] {
        let marks = json!([{"type":"link","attrs":{"href":href}}]);
        let words = json!({"type":"text","text":"Acceptance criteria","marks":marks});
        let title = json!({"type":"heading","attrs":{"level":2},"content":[words]});
        assert_eq!(found(&[title, bullets(&["a"])]), ["a"], "{href}");
    }
}
