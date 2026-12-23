//! Forms in which steps are hard to tell from sentences, and very long ones.

use std::time::{Duration, Instant};

use serde_json::json;

use super::criteria_cases::{bold_line, bullets, found, heading, row};
use super::criteria_remark_cases::remarks;
use super::criteria_scope_cases::{code, table};
use super::scenario_cases::{all, paras, unread};
use super::{node, para};

const SENTENCES: [&str; 3] = [
    "Given I am logged in, when I click Save, the form is saved",
    "Given I am logged out, when I click Save, I see the login",
    "Given I am offline, when I click Save, I see a hint",
];
const GERMAN: [&str; 3] = [
    "Angenommen ich bin angemeldet, wenn ich speichere, wird das Formular gespeichert",
    "Angenommen, ich bin offline, wenn ich speichere, dann kommt der Hinweis",
    "Gegeben sei eine Karte, wenn ich zahle, geht es",
];

#[test]
fn a_sentence_with_given_is_one_criterion() {
    let cards = [
        "Given an expired card, the payment is refused",
        "Given a stolen card, the payment is refused",
    ];
    let and = [cards[0], "And the user sees a message", cards[1]];
    let hint = [cards[0], "When offline, show a hint"];
    for sentences in [&SENTENCES[..], &GERMAN, &cards, &and, &hint] {
        all(&[bullets(sentences)], sentences);
        all(&paras(sentences), sentences);
        all(&[bullets(sentences), para("Thanks!")], sentences);
        let mixed = [&["Visa works"], sentences, &["Amex works"]].concat();
        all(&[bullets(&mixed)], &mixed);
    }
    let steps = ["Given a card", "When I pay", "Then it works"];
    let mixed = [&SENTENCES[..1], &steps, &SENTENCES[1..]].concat();
    let expected = [SENTENCES[0], &steps.join("\n"), SENTENCES[1], SENTENCES[2]];
    all(&[bullets(&mixed)], &expected);
    let entry = node(
        "listItem",
        &[para(cards[0]), bullets(&["by the bank", "at once"])],
    );
    all(
        &[node("bulletList", &[entry])],
        &[cards[0], "by the bank", "at once"],
    );
}

#[test]
fn a_step_with_a_comma_still_opens_a_scenario() {
    for steps in [
        &[
            "Given a card, which is valid",
            "When I pay",
            "Then it works",
        ][..],
        &["Given a card, which is valid", "Then it works"],
        &[
            "Given a card, which is valid",
            "And money",
            "When I pay, then it works",
        ],
        &[
            "Angenommen, die Karte, die neu ist, geht",
            "Und Geld",
            "Wenn ich zahle",
            "Dann geht es",
        ],
    ] {
        all(&paras(steps), &[&steps.join("\n")]);
        all(&[bullets(steps)], &[&steps.join("\n")]);
    }
    let half = paras(&["Visa", "Given a card, which is valid", "When I pay"]);
    unread(&half, &["Visa"], "Given a card, which is valid");
}

#[test]
fn a_sentence_can_have_the_title_of_a_scenario() {
    for (title, sentence) in [("Scenario: Save", SENTENCES[0]), ("Szenario 1", GERMAN[0])] {
        for of in [heading, bold_line, para] {
            let expected = format!("{title}\n{sentence}");
            all(&[of(title), para(sentence)], &[&expected]);
        }
    }
}

#[test]
fn a_number_can_stand_before_a_step() {
    for (one, two) in [
        ("AC1:", "AC2:"),
        ("AC 1:", "AC 2:"),
        ("AC-1 -", "AC-2 -"),
        ("(AC1)", "(AC2)"),
        ("AK1.", "AK2."),
        ("1.1:", "1.2:"),
        ("Test 1.1:", "Test 1.2:"),
    ] {
        let steps = |number| {
            [
                format!("{number} Given a card"),
                "When I pay".into(),
                "Then it works".into(),
            ]
        };
        let both = [steps(one), steps(two)].concat();
        let lines: Vec<_> = both.iter().map(String::as_str).collect();
        let expected = [lines[..3].join("\n"), lines[3..].join("\n")];
        let expected = [&*expected[0], &expected[1]];
        all(&[bullets(&lines)], &expected);
        all(&paras(&lines), &expected);
        let sentence = format!("{one} {}", SENTENCES[0]);
        all(&[bullets(&[&sentence, &sentence])], &[&sentence, &sentence]);
    }
    let german = [
        "AK1: Angenommen, die Karte fehlt",
        "Wenn ich zahle",
        "Dann kommt der Hinweis",
    ];
    all(&paras(&german), &[&german.join("\n")]);
}

#[test]
fn a_table_with_a_step_in_each_row_has_scenarios() {
    let steps = [
        &["Given", "a card"][..],
        &["And", "it is valid"],
        &["When", "I pay"],
        &["Then", "it works"],
        &["Given", "no card"],
        &["Then", "I see a hint"],
    ];
    let expected = [
        "Given a card\nAnd it is valid\nWhen I pay\nThen it works",
        "Given no card\nThen I see a hint",
    ];
    all(&[table(&steps)], &expected);
    all(
        &[para("Visa"), table(&steps), para("[image]")],
        &["Visa", expected[0], expected[1]],
    );
    let numbered: Vec<_> = ["1", "2", "3", "4", "5", "6"]
        .iter()
        .zip(steps)
        .map(|(number, step)| row("tableCell", &[&[*number], step].concat()))
        .collect();
    let head = row("tableHeader", &["#", "Step", "What"]);
    let with_head = node("table", &[&[head][..], &numbered].concat());
    let count = found(&[heading("AC"), with_head]).len();
    assert_eq!(count, 2);
    let german = table(&[
        &["Szenario", "Visa"],
        &["Angenommen", "eine Karte"],
        &["Dann", "geht es"],
    ]);
    all(
        &[german],
        &["Szenario Visa\nAngenommen eine Karte\nDann geht es"],
    );
    let half = table(&[&["Given", "a card"], &["When", "I pay"]]);
    unread(&[para("Visa"), half], &["Visa"], "Given a card");
    let sentences = table(&[&[SENTENCES[0]], &[SENTENCES[1]]]);
    all(&[sentences], &SENTENCES[..2]);
}

#[test]
fn what_stands_between_two_steps_is_a_remark() {
    let steps = ["Given a card", "When I pay", "Then it works"];
    let one = steps.join("\n");
    for between in ["[image]", "Most buyers have one.", "It is\nvalid."] {
        for at in [1, 2] {
            let mut content = paras(&steps);
            content.insert(at, para(between));
            content.push(para("Fast"));
            all(&content, &[&one, "Fast"]);
            let content = [&[heading("AC")], &content[..]].concat();
            assert_eq!(remarks(&content), [between.replace('\n', " ")]);
        }
        let lists = [bullets(&steps[..1]), para(between), bullets(&steps[1..])];
        all(&lists, &[&one]);
        let named = [&[bold_line("Scenario: Visa")], &lists[..]].concat();
        all(&named, &[&format!("Scenario: Visa\n{one}")]);
    }
    let when = [para(steps[1]), para("[image]"), para(steps[2])];
    all(&when, &[&steps[1..].join("\n")]);
    let after = [
        &paras(&steps)[..],
        &[para("[image]"), para("And a mail is sent")],
    ]
    .concat();
    all(&after, &[&format!("{one}\nAnd a mail is sent")]);
}

#[test]
fn criteria_next_to_a_scenario_are_no_remarks() {
    let done = [
        "Given a card",
        "Then it works",
        "Amex works",
        "And the page is fast",
    ];
    let expected = [
        "Given a card\nThen it works",
        "Amex works",
        "And the page is fast",
    ];
    all(&paras(&done), &expected);
    let next = [
        "Given a card",
        "Then it works",
        "Amex works",
        "When I pay",
        "Then I see it",
    ];
    let expected = [
        "Given a card\nThen it works",
        "Amex works",
        "When I pay\nThen I see it",
    ];
    all(&paras(&next), &expected);
    let many = paras(&[
        "Given a card",
        "one",
        "two",
        "three",
        "four",
        "When I pay",
        "Then b",
    ]);
    let read = found(&[&[heading("AC")], &many[..]].concat());
    assert!(read.contains(&"two".to_string()), "{read:?}");
}

/// In bytes, of all criteria together.
const MOST: usize = 256 * 1024;

fn size(criteria: &[String]) -> usize {
    criteria.iter().map(String::len).sum()
}

#[test]
fn a_long_background_is_kept_once() {
    let step = "Given a shop with many things\n";
    let scenarios = "Scenario: a\nWhen b\nThen c\n".repeat(400);
    let text = |steps: usize| format!("Background:\n{}{scenarios}", step.repeat(steps));
    for form in [code, para] {
        let short = found(&[heading("AC"), form(&text(1))]);
        assert_eq!(short.len(), 400);
        assert!(short.iter().all(|one| one.contains(step.trim())));
        let long = found(&[heading("AC"), form(&text(1000))]);
        assert_eq!(long.len(), 401);
        assert!(long[0].starts_with("Background: (applies to every scenario)\nGiven a shop"));
        assert_eq!(long[0].matches(step.trim()).count(), 1000);
        assert!(
            long[1..]
                .iter()
                .all(|one| one == "Scenario: a\nWhen b\nThen c")
        );
        assert!(size(&long) < MOST);
    }
}

#[test]
fn names_of_sections_do_not_grow_without_limit() {
    let name = format!("Acceptance criteria {}", "ü".repeat(200));
    let steps = "Given a\nThen b\n".repeat(20_000);
    let content = [heading(&name), code(&steps), heading("AC"), para("Visa")];
    let read = found(&content);
    assert_eq!(read.len(), 20_001);
    assert!(read[0].starts_with("Acceptance criteria ü"), "{}", read[0]);
    assert!(size(&read) < steps.len() + MOST);
}

/// A busy machine needs longer than the three seconds that it may take. With
/// quadratic time it would be minutes.
#[test]
fn a_megabyte_is_read_in_linear_time() {
    let megabyte = |line: &str| line.repeat(1_000_000 / line.len());
    let background = format!(
        "Background:\n{}{}",
        "Given a shop\n".repeat(40_000),
        "Scenario: a\nWhen b\nThen c\n".repeat(18_000)
    );
    for text in [
        megabyte("AC: a\n"),
        megabyte("Given a\nb c\nWhen d\n"),
        megabyte("AC1: Given a\nWhen b\nThen c\n"),
        background,
    ] {
        let content = [heading("AC"), para(&text)];
        let started = Instant::now();
        let read = found(&content);
        let took = started.elapsed();
        let start: String = text.chars().take(20).collect();
        assert!(took < Duration::from_secs(20), "{start}: {took:?}");
        assert!(size(&read) <= text.len() + MOST, "{start}");
    }
}

/// Each line has the address of its link.
#[test]
fn a_long_address_does_not_grow_with_the_lines() {
    let href = format!("https://docs.example/{}", "a".repeat(100_000));
    let link = json!([{"type":"link","attrs":{"href":href}}]);
    let words = json!({"type":"text","text":"AC: a\n".repeat(20_000),"marks":link});
    let read = found(&[heading("AC"), node("paragraph", &[words])]);
    assert_eq!(read.len(), 20_000);
    assert!(read[0].chars().count() < 250, "{}", read[0]);
}
