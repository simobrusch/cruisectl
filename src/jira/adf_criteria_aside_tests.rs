//! What stands between the criteria without being one.

use serde_json::{Value, json};

use super::criteria_cases::{bold_line, bullets, expand, found, heading};
use super::criteria_group_cases::at_level;
use super::criteria_scope_cases::{bold, line, new_line, table};
use super::{node, para, text};

const ASIDES: [&str; 40] = [
    "Out of scope",
    "OUT-OF-SCOPE:",
    "Excluded",
    "Exclusions",
    "Not included",
    "Not part of this story",
    "Won't do",
    "Won’t do",
    "Will not do",
    "Future work",
    "Follow-ups",
    "Follow ups",
    "Later",
    "Nicht enthalten",
    "Nicht im Scope",
    "Nicht Teil dieser Story",
    "Nicht-Ziele",
    "Nichtziele",
    "Abgrenzung",
    "ausgeschlossen :",
    "Ausserhalb des Umfangs",
    "Außerhalb des Umfangs",
    "Später",
    "Folgearbeiten",
    "Open questions",
    "Offene Fragen",
    "Questions",
    "Fragen",
    "Notes",
    "Notizen",
    "Hinweise",
    "Actual result",
    "Observed behavior",
    "Current behaviour",
    "Aktuelles Verhalten",
    "Tatsächliches Ergebnis",
    "Steps to reproduce",
    "Schritte zur Reproduktion",
    "🚫 Out of scope (for now)",
    "Out of scope / Later",
];

#[test]
fn a_part_that_is_not_wanted_gives_no_criteria() {
    for words in ASIDES {
        let with_colon = format!("{}:", words.trim_end_matches([':', ' ']));
        for title in [at_level(3, words), bold_line(words), para(&with_colon)] {
            for inside in [bullets(&["Amex"]), para("Amex")] {
                let content = [
                    heading("AC"),
                    at_level(3, "API"),
                    para("Returns 200"),
                    title.clone(),
                    inside,
                    at_level(3, "Errors"),
                    para("Shows a message"),
                ];
                assert_eq!(
                    found(&content),
                    ["Returns 200", "Shows a message"],
                    "{title}"
                );
            }
        }
    }
}

#[test]
fn criteria_count_again_after_an_aside_and_a_list() {
    let content = [
        heading("AC"),
        bullets(&["Visa"]),
        bold_line("Out of scope"),
        bullets(&["Amex"]),
        at_level(3, "Errors"),
        para("Shows a message"),
    ];
    assert_eq!(found(&content), ["Visa", "Shows a message"]);
}

#[test]
fn criteria_count_again_in_the_next_group() {
    for start in [heading("AC"), bold_line("AC")] {
        let content = [
            start,
            bold_line("API"),
            bullets(&["Returns 200"]),
            bold_line("Nicht im Scope"),
            bullets(&["Amex"]),
            bold_line("Buttons"),
            para("Blue"),
        ];
        assert_eq!(found(&content), ["Returns 200", "Blue"]);
    }
}

#[test]
fn a_heading_can_name_the_aside_and_its_topic() {
    for words in [
        "Out of scope: cards",
        "Hinweis: Karten",
        "Steps to reproduce: cards",
        "Definition of done: cards",
    ] {
        for title in [at_level(3, words), expand(words, &[])] {
            let content = [heading("AC"), title, para("Amex")];
            assert!(found(&content).is_empty(), "{words}");
        }
    }
    let topic = [heading("AC"), at_level(3, "Links: cards"), para("Amex")];
    assert_eq!(found(&topic), ["Amex"]);
}

/// A smaller title below it doesn't end it.
#[test]
fn an_aside_holds_its_smaller_titles() {
    for smaller in [at_level(4, "Cards"), bold_line("Cards"), bold_line("Notes")] {
        let content = [
            heading("AC"),
            bold_line("Must have"),
            bullets(&["Visa"]),
            at_level(3, "Out of scope"),
            smaller,
            bullets(&["Amex"]),
            at_level(3, "Errors"),
            bullets(&["Shows a message"]),
        ];
        assert_eq!(found(&content), ["Visa", "Shows a message"]);
    }
}

#[test]
fn an_unknown_smaller_heading_stays_with_the_criteria() {
    for words in ["Buttons", "Description", "Scenario 1", "Later payments"] {
        let content = [heading("AC"), at_level(3, words), bullets(&["a"])];
        assert_eq!(found(&content), ["a"], "{words}");
    }
}

#[test]
fn an_entry_can_be_the_title_of_an_aside() {
    let outer = |words: &str, inner: &[&str]| node("listItem", &[para(words), bullets(inner)]);
    let entries = [
        outer("Cards", &["Visa"]),
        outer("Out of scope:", &["Amex"]),
        outer("Errors", &["A message"]),
    ];
    let content = [heading("AC"), node("bulletList", &entries)];
    assert_eq!(found(&content), ["Cards", "Visa", "Errors", "A message"]);
    // Without anything below it, it can be the name of a thing to build.
    let tabs = [heading("AC"), bullets(&["Notes", "Questions"])];
    assert_eq!(found(&tabs), ["Notes", "Questions"]);
    let last = [outer("Nicht-Ziele", &["Amex"])];
    let content = [
        heading("AC"),
        node("bulletList", &last),
        table(&[&["1", "Visa"]]),
    ];
    assert_eq!(found(&content), ["1 | Visa"]);
}

#[test]
fn an_unknown_bold_title_ends_criteria_without_groups() {
    for (start, first) in [
        ("Akzeptanzkriterien", "Visa geht"),
        ("Expected result", "It opens"),
    ] {
        for next in [
            "Hintergrund",
            "Technical notes",
            "Description:",
            "Umsetzung",
            "User Story",
            "Observed behavior",
            "Tatsächliches Ergebnis",
        ] {
            for first_block in [para(first), bullets(&[first])] {
                let split = [bold_line(next), para("not this")];
                let joined = [line(&[bold(next), new_line(), text("not this")])];
                for rest in [&split[..], &joined] {
                    let start = [bold_line(start), first_block.clone()];
                    assert_eq!(found(&[&start[..], rest].concat()), [first], "{next}");
                }
            }
        }
    }
}

#[test]
fn bold_titles_right_below_are_groups() {
    let scenario = |name: &str, words: &str| line(&[bold(name), new_line(), text(words)]);
    for start in [heading("AC"), bold_line("AC"), para("AC:")] {
        let content = [
            start,
            para("All of these:"),
            scenario("Scenario 1", "Visa works"),
            scenario("Scenario 2", "Amex works"),
        ];
        assert_eq!(found(&content), ["Visa works", "Amex works"]);
    }
    let below_a_heading = [
        heading("AC"),
        at_level(3, "API"),
        bold_line("GET"),
        para("200"),
        para("in JSON"),
        bold_line("POST"),
        para("creates it"),
    ];
    assert_eq!(found(&below_a_heading), ["200", "in JSON", "creates it"]);
}

/// Then the bold lines are the titles of the whole description.
#[test]
fn a_known_bold_title_right_below_starts_no_groups() {
    let content = [
        bold_line("Expected result"),
        bold_line("Actual result"),
        para("It crashes"),
        bold_line("Environment"),
        para("Chrome"),
    ];
    assert!(found(&content).is_empty());
}

#[test]
fn an_expected_result_belongs_to_the_criteria() {
    let plain = [
        para("Case 1: open the page"),
        para("Expected result: it opens"),
        para("Case 2: pay"),
        para("Erwartetes Verhalten: it pays"),
    ];
    let all = [
        "Case 1: open the page",
        "it opens",
        "Case 2: pay",
        "it pays",
    ];
    for start in ["Acceptance criteria", "Done when"] {
        for title in [heading(start), bold_line(start)] {
            assert_eq!(found(&[&[title], &plain[..]].concat()), all);
        }
    }
    let headings = [
        heading("AC"),
        at_level(3, "Scenario 1"),
        bullets(&["Open the page"]),
        line(&[bold("Expected result:"), text(" it opens")]),
        at_level(3, "Scenario 2"),
        para("Expected result: it pays"),
        para("Actual result: it crashes"),
        para("and burns"),
    ];
    assert_eq!(found(&headings), ["Open the page", "it opens", "it pays"]);
}

#[test]
fn a_remark_in_one_line_is_left_out_alone() {
    for remark in [
        "Notes: amounts in CHF",
        "Hinweis: Beträge in CHF",
        "Out of scope: Amex",
        "Questions: at most 5 are shown",
    ] {
        let (name, rest) = remark.split_once(':').expect("a colon");
        let half = line(&[bold(&format!("{name}:")), text(rest)]);
        for form in [para(remark), half, bold_line(remark)] {
            let content = [heading("AC"), para("Visa"), form, para("Diners")];
            assert_eq!(found(&content), ["Visa", "Diners"], "{content:?}");
        }
        let one = para(&format!("Visa\n{remark}\nDiners"));
        assert_eq!(found(&[heading("AC"), one]), ["Visa", "Diners"]);
    }
}

#[test]
fn a_remark_that_leads_to_a_list_takes_it_along() {
    let content = [
        heading("AC"),
        para("Visa"),
        para("Out of scope: these cards:"),
        bullets(&["Amex"]),
    ];
    assert_eq!(found(&content), ["Visa"]);
}

#[test]
fn what_a_bug_does_ends_only_at_the_next_title() {
    let content = [
        para("Expected result: it opens"),
        para("Actual: it crashes"),
        para("and burns"),
        expand("Observed result", &[para("smoke")]),
    ];
    assert_eq!(found(&content), ["it opens"]);
}

#[test]
fn a_title_row_can_have_unknown_names() {
    for titles in [
        ["#", "Criterion", "Comment"],
        ["Nr.", "Kriterium", "Priorität"],
        ["Test", "Acceptance criteria", "Team"],
    ] {
        let rows = table(&[&titles, &["1", "Visa works", "soon"]]);
        let content = [heading("AC"), rows];
        assert_eq!(found(&content), ["1 | Visa works | soon"], "{titles:?}");
    }
    let two = table(&[&["Kriterium", "Kommentar"], &["Visa works", "soon"]]);
    assert_eq!(found(&[heading("AC"), two]), ["Visa works | soon"]);
}

#[test]
fn a_row_that_names_only_itself_is_a_criterion() {
    let long = "Everything that the bank wants is shown before paying";
    for rows in [
        &[
            &["Criterion", "Visa works", "Open"][..],
            &["Criterion", "Amex works", "Closed"],
        ][..],
        &[&["Criterion", long, "Open"], &["2", "Visa works", "Open"]],
        &[&["1", "All criteria are shown", "Open"], &["2", "b", "c"]],
        &[&["Criterion", "Visa works", "Open"]],
    ] {
        let count = found(&[heading("AC"), table(rows)]).len();
        assert_eq!(count, rows.len(), "{rows:?}");
    }
}

#[test]
fn an_address_in_jira_is_not_shown_in_a_criterion() {
    let link = |href: &str| {
        let marks = json!([{"type":"link","attrs":{"href":href}}]);
        let words: Value = json!({"type":"text","text":"PAY-1","marks":marks});
        found(&[heading("AC"), line(&[text("As in "), words])])
    };
    assert_eq!(
        link("https://pay.atlassian.net/browse/PAY-1"),
        ["As in PAY-1"]
    );
    let foreign = "https://atlassian.net.example.com/PAY-1";
    assert_eq!(link(foreign), [format!("As in PAY-1 ({foreign})")]);
}
