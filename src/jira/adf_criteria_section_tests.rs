//! Several sections with criteria, and scenarios outside of them.

use super::criteria_cases::{bold_line, bullets, expand, found, heading};
use super::criteria_group_cases::at_level;
use super::criteria_remark_cases::remarks;
use super::criteria_unread_cases::{names, said};
use super::para;

#[test]
fn every_section_with_criteria_is_read() {
    let content = [
        heading("Acceptance criteria (API)"),
        bullets(&["200 with a token"]),
        heading("Notes"),
        bullets(&["not this"]),
        heading("Acceptance criteria (UI)"),
        bullets(&["A spinner", "A hint"]),
    ];
    let all = [
        "Acceptance criteria (API): 200 with a token",
        "Acceptance criteria (UI): A spinner",
        "Acceptance criteria (UI): A hint",
    ];
    assert_eq!(found(&content), all);
    assert_eq!(said(&content), "");
    // With only one there is nothing to tell apart.
    assert_eq!(found(&content[..3]), ["200 with a token"]);
}

#[test]
fn a_section_has_the_name_of_the_heading_above_it() {
    for title in [
        at_level(3, "Acceptance criteria"),
        bold_line("AC"),
        para("AC:"),
        expand("AC", &[]),
    ] {
        let content = [
            heading("Backend"),
            para("The part of the server."),
            title.clone(),
            bullets(&["200 with a token"]),
            heading("Frontend"),
            title,
            bullets(&["A spinner"]),
        ];
        let all = ["Backend: 200 with a token", "Frontend: A spinner"];
        assert_eq!(found(&content), all);
        assert_eq!(said(&content), "");
    }
    let bugs = [
        heading("Visa"),
        para("Expected result: it works"),
        heading("Amex"),
        para("Expected result: it says no"),
    ];
    assert_eq!(found(&bugs), ["Visa: it works", "Amex: it says no"]);
}

#[test]
fn a_heading_that_starts_with_a_title_for_criteria_is_one() {
    for title in [
        "Acceptance criteria for admins",
        "Acceptance criteria: API",
        "Acceptance criteria - API",
        "Akzeptanzkriterien Backend",
        "Abnahmekriterien für Admins",
        "AC for admins",
        "2. AC (API)",
    ] {
        for of in [heading, bold_line] {
            // In a bold line, the text behind the colon is a criterion.
            if of(title) == bold_line("Acceptance criteria: API") {
                continue;
            }
            assert_eq!(found(&[of(title), bullets(&["a"])]), ["a"], "{title}");
            let two = [of("Acceptance criteria"), para("b"), of(title), para("a")];
            let count = found(&two).len();
            assert_eq!(count, 2, "{title}");
            assert_eq!(said(&two), "");
        }
    }
    let first = [
        heading("Acceptance criteria"),
        bullets(&["Visa"]),
        heading("Acceptance criteria for admins"),
        bullets(&["All payments"]),
    ];
    let all = ["Visa", "Acceptance criteria for admins: All payments"];
    assert_eq!(found(&first), all);
    for other in ["AC / DC", "Account", "AC/DC power", "Accept criteria"] {
        let content = [heading(other), bullets(&["a"])];
        assert!(found(&content).is_empty(), "{other}");
    }
    let sentence = bold_line("Acceptance criteria come from the bank.");
    assert!(found(&[sentence, bullets(&["a"])]).is_empty());
}

/// Such a title can be the whole criterion.
#[test]
fn a_similar_title_with_nothing_below_it_is_named() {
    let content = [
        heading("AC"),
        bullets(&["Visa"]),
        at_level(3, "AC 2: Refunds work"),
    ];
    assert_eq!(remarks(&content), ["AC 2: Refunds work"]);
    let alone = [
        para("Buyers want cards."),
        heading("AC 1: Visa works"),
        heading("AC 2: Refunds work"),
    ];
    assert!(found(&alone).is_empty());
    assert!(said(&alone).contains("“AC 1: Visa works”"));
}

#[test]
fn what_an_empty_section_holds_is_named() {
    let of = |inside: &[serde_json::Value]| {
        let start = [
            heading("Acceptance criteria (API)"),
            bullets(&["200"]),
            heading("Acceptance criteria (UI)"),
        ];
        [&start[..], inside].concat()
    };
    names(&of(&[para("TBD")]), "TBD");
    names(&of(&[para("Given a card")]), "Given a card");
    assert_eq!(remarks(&of(&[para("[image]")])), ["[image]"]);
    assert_eq!(remarks(&of(&[])), ["Acceptance criteria (UI)"]);
    assert_eq!(found(&of(&[])), ["200"]);
}

#[test]
fn no_section_is_lost_when_there_are_many() {
    let one = [heading("AC"), bullets(&["a"]), heading("Notes")];
    let content = vec![one; 300].concat();
    let count = found(&content).len();
    assert!(count == 300 || !said(&content).is_empty(), "{count}");
}

#[test]
fn scenarios_below_headings_count_without_a_section() {
    let steps = [para("Given a card"), para("Then it works")];
    let scenario = |name: &str| [&[heading(name)], &steps[..]].concat();
    let content = [
        &[heading("Goal"), para("More sales")],
        &scenario("Scenario: Visa")[..],
        &[heading("Notes"), para("Ask the bank")],
        &scenario("Szenario: Amex"),
    ]
    .concat();
    let all = ["Visa", "Amex"].map(|card| {
        let word = if card == "Visa" {
            "Scenario"
        } else {
            "Szenario"
        };
        format!("{word}: {card}\nGiven a card\nThen it works")
    });
    assert_eq!(found(&content), all);
    assert_eq!(said(&content), "");
    // Without a heading, it isn't clear that they are the criteria.
    assert!(found(&steps).is_empty());
    let half = [heading("Scenario: Visa"), para("Given a card")];
    assert!(found(&half).is_empty());
    assert!(said(&half).contains("“Scenario: Visa”"), "{}", said(&half));
    let below = at_level(3, "Scenario: Diners");
    let unwanted = [&[heading("Out of scope"), below], &steps[..]].concat();
    assert!(found(&unwanted).is_empty());
}

#[test]
fn a_scenario_outside_of_the_section_is_named() {
    let scenario = |level| {
        let steps = [para("Given a card"), para("Then it works")];
        [&[at_level(level, "Scenario: Amex")], &steps[..]].concat()
    };
    for start in ["AC", "Expected result"] {
        let with = |title: &str, level| {
            let start = [heading(start), bullets(&["Visa"]), heading(title)];
            [&start[..], &scenario(level)].concat()
        };
        for level in [1, 2, 3] {
            let content = with("Notes", level);
            assert_eq!(found(&content), ["Visa"]);
            names(&content, "Scenario: Amex");
        }
        names(&with("Out of scope", 2), "Scenario: Amex");
        assert_eq!(said(&with("Out of scope", 3)), "");
    }
}
