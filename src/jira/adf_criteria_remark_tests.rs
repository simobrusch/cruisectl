//! What wasn't read stops a story only if it has the form of criteria.
//! Everything else is a remark.

use serde_json::{Value, json};

use super::criteria_cases::{bold_line, bullets, expand, found, heading};
use super::criteria_group_cases::at_level;
use super::criteria_scope_cases::{bold, code, line, table};
use super::criteria_unread_cases::{names, said};
use super::{doc, node, para, text};
use crate::domain::read_criteria;
use crate::jira::adf::read;

pub(super) fn remarks(content: &[Value]) -> Vec<String> {
    read_criteria(&read(&doc(content))).remarks
}

fn picture() -> Value {
    node("mediaSingle", &[node("media", &[])])
}

#[test]
fn what_has_no_form_of_criteria_is_a_remark() {
    let card = json!({"type":"blockCard","attrs":{"url":"https://docs.example/1"}});
    for (rest, name) in [
        (para("Thanks!"), "Thanks!"),
        (para("Estimate: 3 points"), "Estimate: 3 points"),
        (card, "https://docs.example/1"),
        (picture(), "[image]"),
        (node("blockquote", &[para("We need it")]), "We need it"),
        (
            node("panel", &[para("Closed on Sundays")]),
            "Closed on Sundays",
        ),
        (code("fn pay()"), "fn pay()"),
        (bold_line("Live before March!"), "Live before March!"),
        (at_level(3, "Refunds"), "Refunds"),
        (line(&[bold("Priority:"), text(" high")]), "Priority: high"),
    ] {
        let content = [heading("AC"), bullets(&["Visa"]), rest];
        assert_eq!(found(&content), ["Visa"], "{name}");
        assert_eq!(said(&content), "", "{name}");
        assert_eq!(remarks(&content), [name]);
    }
}

#[test]
fn only_a_list_a_table_or_a_scenario_below_an_unknown_title_stops() {
    let below = |inside: &[Value]| {
        let start = [bold_line("AC"), para("Visa"), bold_line("Refunds")];
        [&start[..], inside].concat()
    };
    for inside in [
        vec![bullets(&["Money comes back"])],
        vec![para("All of it."), bullets(&["Money comes back"])],
        vec![table(&[&["1", "Money comes back"]])],
        vec![para("Given a card"), para("Then money comes back")],
        vec![para("Given a card"), para("When I return it")],
    ] {
        let content = below(&inside);
        assert_eq!(found(&content), ["Visa"]);
        names(&content, "Refunds");
        assert!(remarks(&content).is_empty());
    }
    let content = below(&[para("Money comes back"), picture()]);
    assert_eq!(said(&content), "");
    assert_eq!(remarks(&content), ["Refunds"]);
}

#[test]
fn a_part_that_nobody_can_read_stops() {
    let part = |kind: &str| json!({"type": kind, "attrs": {}});
    let inline = |kind: &str| line(&[text("See "), part(kind)]);
    for (unread, name) in [
        (part("syncBlock"), "[synced block]"),
        (part("extension"), "[extension]"),
        (part("hologram"), "[unknown content]"),
        (node("hologram", &[text("Amex works")]), "Amex works"),
        (inline("inlineExtension"), "See [extension]"),
        (line(&[part("inlineExtension")]), "[extension]"),
    ] {
        let content = [heading("AC"), bullets(&["Visa"]), unread.clone()];
        assert_eq!(found(&content), ["Visa"]);
        names(&content, name);
        // A sentence with such a part is a criterion there.
        if !name.starts_with("See") {
            let alone = [heading("AC"), bold_line("API"), unread];
            assert!(said(&alone).contains(&format!("“{name}”")), "{name}");
        }
    }
}

#[test]
fn a_closed_group_with_a_list_is_a_remark() {
    for title in [
        "Attachments",
        "Links",
        "Notes",
        "Abhängigkeiten",
        "Steps to reproduce",
    ] {
        let group = |inside| {
            let title = at_level(3, title);
            [heading("AC"), bullets(&["Visa"]), title, inside]
        };
        for inside in [bullets(&["At most 5 MB"]), table(&[&["At most", "5 MB"]])] {
            let content = group(inside);
            assert_eq!(found(&content), ["Visa"]);
            assert_eq!(said(&content), "");
            assert_eq!(remarks(&content), [title]);
        }
        assert!(remarks(&group(para("Ask the bank"))).is_empty());
    }
    for title in ["Out of scope", "Later", "Nicht-Ziele", "Won't do"] {
        for of in [at_level(3, title), bold_line(title), expand(title, &[])] {
            let content = [heading("AC"), para("Visa"), of, bullets(&["Amex"])];
            assert!(remarks(&content).is_empty(), "{title}");
        }
    }
}

#[test]
fn an_open_entry_beside_criteria_is_named() {
    for open in ["TBD", "TODO", "tbd", "Todo:", "tba"] {
        let name = open.trim_end_matches(':');
        for form in [bullets(&["Visa", open]), bullets(&[open, "Visa"])] {
            let content = [heading("AC"), form];
            assert_eq!(found(&content), ["Visa"]);
            names(&content, name);
        }
        names(&[heading("AC"), bullets(&["Visa"]), para(open)], name);
        let rows = table(&[&["1", "Visa"], &["2", open]]);
        names(&[heading("AC"), rows], &format!("2 | {name}"));
    }
    for nothing in ["-", "...", "none", "n/a"] {
        let content = [heading("AC"), bullets(&["Visa", nothing])];
        assert_eq!(said(&content), "", "{nothing}");
    }
    // Where nothing is wanted, nothing is open.
    let aside = [
        heading("AC"),
        para("Visa"),
        at_level(3, "Notes"),
        para("TBD"),
    ];
    assert_eq!(said(&aside), "");
}

/// Otherwise the first text below it would pass for the criteria.
#[test]
fn an_empty_title_for_criteria_does_not_take_the_next_section() {
    for next in ["Description", "User Story", "Umgebung"] {
        let content = [bold_line("AC"), bold_line(next), para("Buyers want cards")];
        assert!(found(&content).is_empty(), "{next}");
        assert!(!said(&content).is_empty());
    }
}

#[test]
fn a_story_without_criteria_names_what_stood_there() {
    for (inside, name) in [
        (vec![picture()], "[image]"),
        (
            vec![node("blockquote", &[para("Visa works")])],
            "Visa works",
        ),
        (vec![at_level(3, "Notes"), bullets(&["Ask"])], "Notes"),
        (vec![para("Given a card")], "Given a card"),
    ] {
        let content = [&[heading("AC")], &inside[..]].concat();
        let said = said(&content);
        assert!(
            said.contains("could be read as acceptance criteria"),
            "{said}"
        );
        assert!(said.contains(&format!("“{name}”")), "{said}");
    }
}
