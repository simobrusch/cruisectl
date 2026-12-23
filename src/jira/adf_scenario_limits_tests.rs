//! What is no scenario, and what stands around one.

use serde_json::Value;

use super::criteria_cases::{bold_line, bullets, found, heading};
use super::criteria_group_cases::at_level;
use super::criteria_remark_cases::remarks;
use super::criteria_scope_cases::code;
use super::criteria_unread_cases::said;
use super::scenario_cases::{ENGLISH, GERMAN, all, paras, unread};
use super::{doc, node, para};
use crate::domain::{StoryDetails, samples};
use crate::jira::adf::{criteria, read};

#[test]
fn code_that_is_no_scenario_stays_what_it_was() {
    let program = "when (card) {\n  valid -> pay()\n}";
    all(&[code(program)], &[program]);
    let data = "{\n  \"given\": 1,\n  \"then\": 2\n}";
    all(&[code(data)], &[data]);
    let beside = [heading("AC"), para("Visa"), code(program)];
    assert_eq!(found(&beside), ["Visa"]);
    assert_eq!(remarks(&beside), ["when (card) { valid -> pay() }"]);
}

#[test]
fn a_bold_title_of_the_criteria_can_have_scenarios() {
    let content = [
        bold_line("Akzeptanzkriterien"),
        para("Alles gilt."),
        bold_line("Szenario: Visa"),
        bullets(&GERMAN),
        bold_line("Out of scope"),
        para("Given no card"),
        para("Then nothing happens"),
        bold_line("Szenario: Amex"),
        bullets(&GERMAN),
    ];
    let of = |name: &str| format!("Szenario: {name}\n{}", GERMAN.join("\n"));
    assert_eq!(
        found(&content),
        ["Alles gilt.".to_string(), of("Visa"), of("Amex")]
    );
    assert_eq!(said(&content), "");
}

/// Nothing gets lost if there are no steps.
#[test]
fn a_scenario_with_other_criteria_is_a_group() {
    for title in [at_level(3, "Scenario: Visa"), heading("Szenario: Visa")] {
        all(
            &[para("a"), title, bullets(&["Works offline"])],
            &["a", "Works offline"],
        );
    }
    let hint = "When offline, show a hint";
    all(&[at_level(3, "Scenario 1"), bullets(&[hint])], &[hint]);
}

#[test]
fn a_background_without_steps_or_scenarios() {
    for name in ["Background", "Hintergrund"] {
        let content = [para("Visa"), bold_line(name), para("Customers complained")];
        all(&content, &["Visa"]);
        let steps = [para("Visa"), bold_line(name), para("Given a shop")];
        unread(&steps, &["Visa"], name);
    }
    // It ends with the part it stands in.
    let content = [
        at_level(3, "Cards"),
        bold_line("Background"),
        para("Given a shop"),
        at_level(3, "Refunds"),
        para("When I return it"),
        para("Then I get money"),
    ];
    unread(
        &content,
        &["When I return it\nThen I get money"],
        "Background",
    );
}

#[test]
fn sentences_that_start_like_steps_stay_criteria() {
    let sentences = [
        "When offline, show a hint",
        "Wenn die Karte abgelaufen ist, kommt eine Meldung",
        "When online, hide it",
        "Then the mail is sent",
        "And the page is fast",
        "Und alles ist schnell",
        "Given the new design, the button is blue",
        "Angenommen, die Karte fehlt, kommt eine Meldung",
    ];
    for sentence in sentences {
        for form in [para(sentence), bullets(&[sentence])] {
            all(&[form], &[sentence]);
        }
    }
    all(&[bullets(&sentences[..3])], &sentences[..3]);
    all(&paras(&sentences[..3]), &sentences[..3]);
    let after = [&ENGLISH[..4], &sentences[..1]].concat();
    all(
        &[bullets(&after)],
        &[&ENGLISH[..4].join("\n"), sentences[0]],
    );
}

#[test]
fn a_scenario_without_a_result_is_named() {
    unread(
        &[para("Visa"), para("Given a card")],
        &["Visa"],
        "Given a card",
    );
    let content = [
        para("Visa"),
        bold_line("Szenario: Amex"),
        bullets(&GERMAN[..3]),
    ];
    unread(&content, &["Visa"], "Szenario: Amex");
    let words = "Scenario: Amex\nGiven a card\nScenario: Visa\nGiven a\nThen b";
    unread(
        &[code(words)],
        &["Scenario: Visa\nGiven a\nThen b"],
        "Scenario: Amex",
    );
    let alone = [heading("AC"), para("Given a card"), para("When I pay")];
    assert!(found(&alone).is_empty());
    assert!(said(&alone).contains("could be read"), "{}", said(&alone));
}

#[test]
fn scenarios_that_are_not_wanted_do_not_count() {
    let content = [
        para("Visa"),
        at_level(3, "Out of scope"),
        bold_line("Scenario: Amex"),
        bullets(&ENGLISH),
        at_level(3, "Scenario: Diners"),
        bullets(&ENGLISH),
    ];
    let expected = format!("Scenario: Diners\n{}", ENGLISH.join("\n"));
    all(&content, &["Visa", &expected]);
    let entry = |words: &str, below: Value| node("listItem", &[para(words), below]);
    let list = [
        entry("Cards", bullets(&["Visa"])),
        entry("Out of scope:", bullets(&ENGLISH)),
    ];
    all(&[node("bulletList", &list)], &["Cards", "Visa"]);
}

/// Otherwise the detail view would show them a second time.
#[test]
fn scenarios_are_found_in_the_description() {
    let content = [
        heading("AC"),
        para("Visa"),
        bold_line("Background"),
        para("Given a shop"),
        bold_line("Scenario: Amex"),
        bullets(&ENGLISH),
    ];
    let description = read(&doc(&content));
    let details = StoryDetails {
        criteria: criteria(&description),
        description,
        ..samples::details()
    };
    assert_eq!(details.criteria.len(), 2);
    assert!(details.has_criteria_in_description());
}

#[test]
fn thousands_of_scenarios_are_read_fast() {
    let started = std::time::Instant::now();
    let many = 20_000;
    let steps = "Given a\nWhen b\nThen c\n".repeat(many);
    for form in [code(&steps), para(&steps)] {
        assert_eq!(found(&[heading("AC"), form]).len(), many);
    }
    for odd in [
        "Rule: a\n",
        "Scenario: a\n",
        "When a\n",
        "Given a\n",
        "Then a\n",
    ] {
        for form in [code, para] {
            let content = [heading("AC"), form(&odd.repeat(many))];
            assert!(found(&content).len() <= many);
        }
    }
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(20), "{took:?}");
}
