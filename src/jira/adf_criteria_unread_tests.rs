//! What stands in the section of the criteria is read, or it is named.

use serde_json::Value;

use super::criteria_cases::{bold_line, bullets, expand, found, heading};
use super::criteria_group_cases::at_level;
use super::criteria_remark_cases::remarks;
use super::criteria_scope_cases::{SCENARIO, code, table};
use super::{doc, node, para};
use crate::domain::{Readiness, StoryDetails, fixtures, samples};
use crate::jira::adf::{criteria, read};
use crate::ready::rules;

/// What the rules say about a story with this description, or nothing if an AI
/// has to judge it.
pub(super) fn said(content: &[Value]) -> String {
    let description = read(&doc(content));
    let details = StoryDetails {
        criteria: criteria(&description),
        description,
        comments_problem: None,
        ..samples::details()
    };
    match rules(&fixtures::story("PAY-1"), &details) {
        Some(Readiness::Unclear(why)) => why,
        None => String::new(),
        other => panic!("{other:?}"),
    }
}

pub(super) fn names(content: &[Value], name: &str) {
    let said = said(content);
    let is_named = said.starts_with("Not everything") && said.contains(&format!("“{name}”"));
    assert!(is_named, "{name}: {said}");
}

#[test]
fn bold_lines_below_a_heading_are_groups_after_a_sentence_or_a_list() {
    for first in [
        para("The following must be true for all cards."),
        bullets(&["The following must be true for all cards."]),
    ] {
        let content = [
            heading("Acceptance criteria"),
            first,
            bold_line("Payment"),
            bullets(&["Visa works"]),
            bold_line("AC2"),
            para("Money comes back"),
        ];
        let all = [
            "The following must be true for all cards.",
            "Visa works",
            "Money comes back",
        ];
        assert_eq!(found(&content), all);
        assert_eq!(said(&content), "");
    }
}

#[test]
fn titles_of_what_surrounds_the_criteria_are_asides() {
    for words in [
        "Background",
        "Context",
        "Technical details",
        "Technical notes",
        "Implementation",
        "Hints",
        "Dependencies",
        "Links",
        "Attachments",
        "Design",
        "Hintergrund",
        "Kontext:",
        "Ausgangslage",
        "Technische Details",
        "Technische Hinweise",
        "UMSETZUNG",
        "Hinweise",
        "Abhängigkeiten",
        "Anhänge",
    ] {
        for title in [at_level(3, words), bold_line(words)] {
            for inside in [bullets(&["not this"]), para("not this")] {
                let content = [
                    heading("AC"),
                    para("Visa"),
                    title.clone(),
                    inside,
                    at_level(3, "Errors"),
                    para("Shows a message"),
                ];
                assert_eq!(found(&content), ["Visa", "Shows a message"], "{words}");
                assert_eq!(said(&content), "", "{words}");
            }
        }
    }
    // With its text in the same line, it can be a criterion.
    for words in ["Links: open in a new tab", "Anhänge: höchstens 5 MB"] {
        assert_eq!(found(&[heading("AC"), para(words)]), [words]);
    }
}

#[test]
fn a_part_below_an_unknown_bold_title_is_named() {
    let content = [
        bold_line("Akzeptanzkriterien"),
        para("Visa geht"),
        bold_line("Erstattung"),
        para("Das Geld kommt zurück"),
    ];
    assert_eq!(found(&content), ["Visa geht"]);
    assert_eq!(remarks(&content), ["Erstattung"]);
    // Sections that every story can have are known.
    for words in ["User Story", "Beschreibung", "Environment", "Testdaten"] {
        let content = [bold_line("AC"), para("Visa"), bold_line(words), para("x")];
        assert_eq!(found(&content), ["Visa"], "{words}");
        assert_eq!(said(&content), "", "{words}");
    }
}

#[test]
fn a_text_after_a_list_and_a_quote_are_remarks() {
    let quote = node("blockquote", &[para("Refunds work")]);
    for rest in [para("Refunds work"), quote] {
        let content = [heading("AC"), bullets(&["Visa"]), rest];
        assert_eq!(found(&content), ["Visa"]);
        assert_eq!(remarks(&content), ["Refunds work"]);
    }
}

#[test]
fn a_title_with_nothing_below_it_is_a_remark() {
    for title in [bold_line("Refunds work"), at_level(3, "Refunds work")] {
        let at_the_end = [heading("AC"), bullets(&["Visa"]), title.clone()];
        let before_another = [
            heading("AC"),
            bullets(&["Visa"]),
            title,
            at_level(3, "Errors"),
            bullets(&["A message"]),
        ];
        assert_eq!(remarks(&at_the_end), ["Refunds work"]);
        assert_eq!(remarks(&before_another), ["Refunds work"]);
    }
    let nested = [
        heading("AC"),
        at_level(3, "API"),
        at_level(4, "GET"),
        bold_line("Cards"),
        para("200"),
    ];
    assert!(remarks(&nested).is_empty());
}

#[test]
fn what_says_nothing_is_not_named() {
    let content = [
        heading("AC"),
        para("These cards:"),
        bullets(&["Visa"]),
        para("..."),
        node("rule", &[]),
        table(&[&["#", "Criterion"], &["1", "Amex"]]),
    ];
    assert_eq!(found(&content), ["Visa", "1 | Amex"]);
    assert_eq!(said(&content), "");
    assert!(remarks(&content).is_empty());
}

#[test]
fn only_the_first_names_are_told() {
    let words = ["one", "two", "three", "four", "five"];
    let mut content = vec![bold_line("AC"), bullets(&["Visa"])];
    content.extend(
        words
            .iter()
            .flat_map(|name| [bold_line(name), bullets(&["a"])]),
    );
    let text = said(&content);
    assert!(text.contains("“one”, “two”, “three” and 2 more"), "{text}");
    let long = "a ".repeat(500);
    let long = [bold_line(&long), bullets(&["a"])];
    let content = [&[bold_line("AC"), bullets(&["Visa"])], &long[..]].concat();
    names(&content, &format!("{}…", "a ".repeat(29) + "a"));
    assert!(said(&content).chars().count() < 300);
}

#[test]
fn a_line_with_a_colon_below_an_aside_is_named() {
    for title in ["Out of scope:", "Notizen:"] {
        let content = [
            heading("AC"),
            bullets(&["one"]),
            para(title),
            bullets(&["Amex"]),
            para("Errors:"),
            bullets(&["two"]),
        ];
        assert_eq!(found(&content), ["one"]);
        names(&content, "Errors");
    }
    // Here it only leads to what isn't wanted.
    for content in [
        [
            para("Out of scope:"),
            para("These cards:"),
            bullets(&["Amex"]),
        ],
        [
            para("Out of scope: these cards:"),
            bullets(&["Amex"]),
            para("TBD"),
        ],
        [
            bold_line("Out of scope"),
            para("Cards:"),
            bullets(&["Amex"]),
        ],
    ] {
        let content = [&[heading("AC"), para("one")], &content[..]].concat();
        assert_eq!(found(&content), ["one"]);
        assert_eq!(said(&content), "");
    }
}

#[test]
fn an_aside_in_a_frame_closes_only_the_frame() {
    let inside = [bold_line("Notes"), para("Ask the bank")];
    for frame in [
        node("panel", &inside),
        node("blockquote", &inside),
        expand("Good to know", &inside),
        expand("Out of scope", &[para("Amex")]),
    ] {
        for start in [heading("AC"), bold_line("AC")] {
            let content = [
                start,
                bullets(&["Visa"]),
                frame.clone(),
                bullets(&["Diners"]),
            ];
            assert_eq!(found(&content), ["Visa", "Diners"]);
            assert_eq!(said(&content), "");
        }
        // It opens nothing that was closed around it.
        let content = [
            heading("AC"),
            bullets(&["Visa"]),
            bold_line("Out of scope"),
            frame,
            bullets(&["Diners"]),
        ];
        assert_eq!(found(&content), ["Visa"]);
    }
}

#[test]
fn a_list_below_a_title_that_is_no_title_for_criteria_is_named() {
    let nested = node("listItem", &[para("Notes"), bullets(&["can be saved"])]);
    for (content, name) in [
        (
            vec![at_level(3, "Questions"), bullets(&["at most five"])],
            "Questions",
        ),
        (vec![bold_line("Notizen"), bullets(&["x"])], "Notizen"),
        (vec![node("bulletList", &[nested])], "Notes"),
    ] {
        let content = [&[heading("AC")], &content[..]].concat();
        assert!(found(&content).is_empty());
        let said = said(&content);
        assert!(said.contains(&format!("“{name}”")), "{said}");
    }
    let done = [
        heading("AC"),
        para("TBD"),
        heading("Definition of done"),
        bullets(&["Reviewed"]),
    ];
    assert!(said(&done).contains("only has a general"));
}

#[test]
fn a_scenario_in_code_counts_beside_other_criteria() {
    for other in [para("These must pass."), bullets(&["These must pass."])] {
        let content = [heading("AC"), other, code(SCENARIO)];
        assert_eq!(found(&content), ["These must pass.", SCENARIO]);
        assert_eq!(said(&content), "");
    }
    let groups = [
        heading("AC"),
        at_level(3, "Visa"),
        code(SCENARIO),
        at_level(3, "Amex"),
        bullets(&["Amex works"]),
    ];
    assert_eq!(found(&groups), [SCENARIO, "Amex works"]);
}

#[test]
fn other_code_beside_criteria_is_a_remark() {
    let content = [heading("AC"), para("It answers"), code("{\"paid\": true}")];
    assert_eq!(found(&content), ["It answers"]);
    assert_eq!(remarks(&content), ["{\"paid\": true}"]);
}
