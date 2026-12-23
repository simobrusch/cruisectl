//! A scenario is one criterion with all its steps, in every form that people
//! write it in.

use serde_json::Value;

use super::criteria_cases::{bold_line, bullets, expand, found, heading, row};
use super::criteria_group_cases::at_level;
use super::criteria_scope_cases::{bold, code, line, new_line, table};
use super::criteria_unread_cases::said;
use super::{node, para, text};

pub(super) const ENGLISH: [&str; 5] = [
    "Given a card",
    "And it is valid",
    "When I pay",
    "Then it works",
    "But no mail is sent",
];
pub(super) const GERMAN: [&str; 5] = [
    "Angenommen, die Karte ist gültig",
    "Und Geld ist da",
    "Wenn ich zahle",
    "Dann geht es",
    "Aber es kommt keine Mail",
];

pub(super) fn paras(lines: &[&str]) -> Vec<Value> {
    lines.iter().map(|words| para(words)).collect()
}

/// Below a title for criteria. Nothing of it may stay unread.
#[track_caller]
pub(super) fn all(content: &[Value], expected: &[&str]) {
    let content = [&[heading("Acceptance criteria")], content].concat();
    assert_eq!(found(&content), expected);
    assert_eq!(said(&content), "", "{expected:?}");
}

/// Its criteria are these, and one part with this name isn't read.
#[track_caller]
pub(super) fn unread(content: &[Value], expected: &[&str], name: &str) {
    let content = [&[heading("AC")], content].concat();
    assert_eq!(found(&content), expected);
    let said = said(&content);
    assert!(said.contains(&format!("“{name}”")), "{said}");
}

#[test]
fn steps_as_paragraphs() {
    for steps in [ENGLISH, GERMAN] {
        all(&paras(&steps), &[&steps.join("\n")]);
        let short = [steps[0], steps[2], steps[3]];
        all(&paras(&short), &[&short.join("\n")]);
        let bold_word = |words: &str| {
            let (first, rest) = words.split_once(' ').expect("two words");
            line(&[bold(first), text(&format!(" {rest}"))])
        };
        all(&short.map(bold_word), &[&short.join("\n")]);
        all(&short.map(bold_line), &[&short.join("\n")]);
    }
    let loud = ["GIVEN: a card", "when: I pay", "Then: it works"];
    all(&paras(&loud), &[&loud.join("\n")]);
    for start in ["Gegeben sei eine Karte", "Gegeben seien zwei Karten"] {
        let steps = [start, GERMAN[2], GERMAN[3]];
        all(&paras(&steps), &[&steps.join("\n")]);
    }
}

#[test]
fn several_scenarios_as_paragraphs() {
    for steps in [ENGLISH, GERMAN] {
        let two = [&steps[..], &steps].concat();
        let one = steps.join("\n");
        all(&paras(&two), &[&one, &one]);
        let again = [&steps[..4], &steps[2..4]].concat();
        all(
            &paras(&again),
            &[&steps[..4].join("\n"), &steps[2..4].join("\n")],
        );
        let with_others = [&["Visa works"], &steps[..4], &["Amex works"]].concat();
        let expected = ["Visa works", &steps[..4].join("\n"), "Amex works"];
        all(&paras(&with_others), &expected);
    }
}

#[test]
fn steps_with_breaks_in_one_paragraph() {
    for steps in [ENGLISH, GERMAN] {
        let one = steps.join("\n");
        all(&[para(&one)], &[&one]);
        let two = format!("{one}\n{one}");
        all(&[para(&two)], &[&one, &one]);
        let named = format!("Scenario: Visa\n{one}");
        all(&[para(&named)], &[&named]);
        // The line without a word of its own goes on with the step before.
        let more = format!("{one}\nfor now");
        all(&[para(&more)], &[&more]);
    }
}

#[test]
fn steps_as_entries_of_a_list() {
    for steps in [ENGLISH, GERMAN] {
        all(&[bullets(&steps)], &[&steps.join("\n")]);
        let entry = |words: &str, below: &[Value]| {
            let inside = [&[para(words)], below].concat();
            node("bulletList", &[node("listItem", &inside)])
        };
        let nested = entry(steps[0], &[entry(steps[2], &[entry(steps[3], &[])])]);
        let short = [steps[0], steps[2], steps[3]].join("\n");
        all(&[nested], &[&short]);
        all(&[entry(&short, &[])], &[&short]);
        let named = entry("Szenario: Visa", &[bullets(&steps)]);
        all(
            &[named],
            &[&format!("Szenario: Visa\n{}", steps.join("\n"))],
        );
    }
    let sentence = "Given a card, when I pay, then it works";
    all(&[bullets(&[sentence, sentence])], &[sentence, sentence]);
    let sentence = "Wenn ich zahle, dann geht es";
    all(&[bullets(&[sentence, sentence])], &[sentence, sentence]);
}

#[test]
fn a_step_keeps_what_stands_below_it() {
    let given = node(
        "listItem",
        &[para("Given these cards"), bullets(&["Visa", "Amex"])],
    );
    let rest = ["When I pay", "Then it works"].map(|words| node("listItem", &[para(words)]));
    let list = node("bulletList", &[&[given][..], &rest].concat());
    let expected = "Given these cards\n- Visa\n- Amex\nWhen I pay\nThen it works";
    all(&[list], &[expected]);
    let content = [
        para("Given these cards:"),
        bullets(&["Visa", "Amex"]),
        para("When I pay"),
        para("Then it works"),
        bullets(&["Fast"]),
    ];
    let expected = "Given these cards:\n- Visa\n- Amex\nWhen I pay\nThen it works";
    all(&content, &[expected, "Fast"]);
    let values = [
        para("Angenommen es gibt Karten"),
        table(&[&["Name", "Geld"], &["Visa", "5"]]),
        para("Dann geht es"),
    ];
    all(
        &values,
        &["Angenommen es gibt Karten\nName | Geld\nVisa | 5\nDann geht es"],
    );
}

const CODE: &str = "Feature: Pay\n  As a buyer\n\n  @smoke\n  Scenario: Visa\n    Given a card\n    \
    * it is valid\n    When I pay\n    Then it works\n\n  Scenario: Amex\n    Given another card\n    \
    Then it works";
const VISA: &str =
    "Scenario: Visa\n    Given a card\n    * it is valid\n    When I pay\n    Then it works";
const AMEX: &str = "Scenario: Amex\n    Given another card\n    Then it works";

#[test]
fn scenarios_in_code() {
    all(&[code(CODE)], &[VISA, AMEX]);
    all(
        &[para("These must pass."), code(CODE)],
        &["These must pass.", VISA, AMEX],
    );
    all(&[bullets(&["Fast"]), code(CODE)], &["Fast", VISA, AMEX]);
    let german = "# language: de\nFunktionalität: Zahlen\nSzenario: Visa\n  Angenommen eine Karte\n  \
        Wenn ich zahle\n  Dann geht es";
    let (_, scenario) = german.split_once("Zahlen\n").expect("a title");
    all(&[code(german)], &[scenario]);
    let steps = ENGLISH.join("\n");
    all(&[code(&format!("{steps}\n{steps}"))], &[&steps, &steps]);
}

#[test]
fn the_title_of_a_scenario_is_its_first_line() {
    for (name, steps) in [
        ("Scenario: Visa", ENGLISH),
        ("Scenario 1", ENGLISH),
        ("Example: Visa", ENGLISH),
        ("Szenario: Visa", GERMAN),
        ("Beispiel: Visa", GERMAN),
    ] {
        let expected = format!("{name}\n{}", steps.join("\n"));
        let forms = [
            paras(&steps),
            vec![bullets(&steps)],
            vec![para(&steps.join("\n"))],
        ];
        for steps in forms {
            // The heading of the criteria has level 2.
            for title in [
                at_level(3, name),
                at_level(2, name),
                at_level(1, name),
                bold_line(name),
                para(name),
            ] {
                let one = [&[title], &steps[..]].concat();
                all(&one, &[&expected]);
                all(&[&one[..], &one].concat(), &[&expected, &expected]);
                let later = [&[para("All must hold.")], &one[..], &[para("Fast")]].concat();
                all(&later, &["All must hold.", &expected, "Fast"]);
            }
            all(&[expand(name, &steps)], &[&expected]);
        }
    }
}

#[test]
fn the_words_can_stand_alone() {
    for words in [["Given", "When", "Then"], ["Gegeben sei", "Wenn", "Dann"]] {
        let [given, when, then] = words;
        let expected = format!("{given} a card\n{when} I pay\n{then} it works");
        for title in [bold_line, para] {
            let content = [
                title(given),
                para("a card"),
                title(when),
                para("I pay"),
                title(then),
                para("it works"),
                para("Fast"),
            ];
            all(&content, &[&expected, "Fast"]);
        }
        let one = |word: &str, rest: &str| line(&[bold(word), new_line(), text(rest)]);
        let content = [
            one(given, "a card"),
            one(when, "I pay"),
            one(then, "it works"),
        ];
        all(&content, &[&expected]);
        let lists = [
            bold_line(given),
            bullets(&["a card", "money"]),
            bold_line(then),
            bullets(&["it works"]),
        ];
        let expected = format!("{given}\n- a card\n- money\n{then}\n- it works");
        all(&lists, &[&expected]);
    }
}

#[test]
fn the_steps_of_a_background_go_before_each_scenario() {
    for (name, title, steps) in [
        (
            "Background",
            "Scenario",
            ["Given a shop", "And a buyer", "When I pay", "Then it works"],
        ),
        (
            "Hintergrund:",
            "Szenario",
            [
                "Gegeben sei der Laden",
                "Und ich",
                "Wenn ich zahle",
                "Dann geht es",
            ],
        ),
        (
            "Grundlage",
            "Szenario",
            [
                "Angenommen der Laden ist da",
                "Und ich",
                "Wenn ich zahle",
                "Dann geht es",
            ],
        ),
    ] {
        let one = |number: u8| format!("{title} {number}\n{}", steps.join("\n"));
        for of in [bold_line, para, heading] {
            let content = [
                of(name),
                bullets(&steps[..2]),
                of(&format!("{title} 1")),
                bullets(&steps[2..]),
                of(&format!("{title} 2")),
                para(steps[2]),
                para(steps[3]),
            ];
            all(&content, &[&one(1), &one(2)]);
        }
    }
    let words = "Background:\n  Given a shop\nScenario: Visa\n  When I pay\n  Then it works";
    all(
        &[code(words)],
        &["Scenario: Visa\n  Given a shop\n  When I pay\n  Then it works"],
    );
}

#[test]
fn the_examples_of_an_outline_belong_to_it() {
    let rows = table(&[&["card", "result"], &["Visa", "works"]]);
    for (name, examples, steps) in [
        (
            "Scenario Outline: cards",
            "Examples:",
            ["Given <card>", "When I pay", "Then <result>"],
        ),
        (
            "Szenariogrundriss: Karten",
            "Beispiele",
            ["Gegeben sei <card>", "Wenn ich zahle", "Dann <result>"],
        ),
    ] {
        for of in [bold_line, para, heading] {
            let content = [
                of(name),
                bullets(&steps),
                of(examples),
                rows.clone(),
                para("Fast"),
            ];
            let expected = format!(
                "{name}\n{}\n{examples}\ncard | result\nVisa | works",
                steps.join("\n")
            );
            let content = [&[para("a")], &content[..]].concat();
            let read = [&["a"], &[&*expected, "Fast"][..]].concat();
            all(&content, &read);
        }
    }
    let words = "Scenario Outline: cards\n  Given <card>\n  Then it works\n  Examples:\n    | card |\n    | Visa |";
    all(&[code(words)], &[words]);
    // Without a table they still belong to the text around them.
    let words = "Given <card>\nThen it works\nExamples:\nVisa, Amex";
    all(&[para(words)], &[words]);
    all(&[code(words)], &[words]);
    let words = "Given <card>\nThen it works\nExamples:\n| Visa |\nor others";
    all(&[code(words)], &[words]);
}

#[test]
fn a_rule_is_a_group_of_scenarios() {
    for name in ["Rule: Cards", "Regel: Karten"] {
        for title in [at_level(3, name), bold_line(name), para(name)] {
            let content = [
                title,
                bold_line("Scenario: Visa"),
                para("Given a"),
                para("Then b"),
            ];
            all(&content, &["Scenario: Visa\nGiven a\nThen b"]);
        }
        let group = format!("{name}\n  Scenario: Visa\n    Given a\n    Then b");
        let visa = "Scenario: Visa\n    Given a\n    Then b";
        all(&[code(&format!("{group}\n{group}"))], &[visa, visa]);
        // Otherwise it is one itself.
        all(&[para(name)], &[name]);
    }
}

#[test]
fn a_table_of_steps_has_one_criterion_in_each_row() {
    for titles in [["Given", "When", "Then"], ["Angenommen", "Wenn", "Dann"]] {
        for kind in ["tableHeader", "tableCell"] {
            let rows = [
                row(kind, &titles),
                row("tableCell", &["a card", "I pay", "it works"]),
                row("tableCell", &["no card", "I pay", "it fails"]),
            ];
            let expected = ["a card | I pay | it works", "no card | I pay | it fails"];
            all(&[node("table", &rows)], &expected);
        }
    }
}
