use super::*;
use crate::domain::Sha;
use crate::domain::pr_text::private::nothing_private;
use crate::domain::pr_text::{
    SecondReview, Section, SummaryFacts, Template, TestsRun, accepted, add_part, fill, own_part,
    summary,
};

const PAGE: &str = "https://shop.example/browse/PAY-12";

fn with<'a>(change: impl FnOnce(&mut PartFacts<'a>)) -> String {
    let mut facts = PartFacts {
        key: "PAY-12",
        address: Some(PAGE),
        agent: "Claude Code",
        model: Some("opus"),
        user: "alex",
        template: None,
        summary: "### Checked\n",
        accepted: None,
    };
    change(&mut facts);
    our_part(&facts)
}

fn filling(empty: &[&str], has_boxes: bool) -> Filling {
    let empty = empty.iter().map(ToString::to_string).collect();
    Filling::Filled { empty, has_boxes }
}

#[test]
fn the_story_is_linked_and_the_agent_named() {
    let expected = "\
---

Story: [PAY-12](https://shop.example/browse/PAY-12)

Written by `Claude Code` with `opus`, started by `alex` in cruisectl.

### Checked
";
    assert_eq!(with(|_| {}), expected);
    let short = with(|facts| facts.summary = "");
    assert!(short.ends_with(" in cruisectl.\n"), "{short:?}");
}

#[test]
fn an_unknown_model_is_said() {
    let text = with(|facts| facts.model = None);
    let expected =
        "Written by `Claude Code`, which named no model, started by `alex` in cruisectl.";
    assert!(text.contains(expected), "{text}");
    assert_eq!(with(|facts| facts.model = Some(" ")), text);
}

#[test]
fn only_a_harmless_address_becomes_a_link() {
    for address in [
        "http://shop.example/browse/PAY-12",
        "javascript:alert(1)",
        "https://shop.example/a) @anna",
        "https://shop.example/a)",
        "https://shop.example/<a",
        "https://shop.example/a\nb",
        "https://alex:pass@shop.example/a",
        "https://",
        "",
    ] {
        let text = with(|facts| facts.address = Some(address));
        assert!(text.contains("\nStory: `PAY-12`\n"), "{text}");
    }
    let part = with(|facts| facts.address = None);
    assert!(part.contains("\nStory: `PAY-12`\n"), "{part}");
    let facts = PartFacts {
        key: "PAY-1](x) @anna",
        address: Some(PAGE),
        agent: "",
        model: None,
        user: "@lena",
        template: None,
        summary: "",
        accepted: None,
    };
    let part = our_part(&facts);
    assert!(part.contains("\nStory: `PAY-1](x) @anna`\n"), "{part}");
    assert!(
        part.contains(
            "Written by an agent whose name nobody knows, which named no model, started by `@lena`"
        ),
        "{part}"
    );
}

#[test]
fn what_is_left_of_the_template_is_told() {
    let told = |filling: &Filling| {
        let text = with(|facts| facts.template = Some(filling));
        let (_, rest) = text.split_once("in cruisectl.\n\n").expect("a line");
        rest.split("### Checked")
            .next()
            .expect("a start")
            .trim_end()
            .to_string()
    };
    for (filling, expected) in [
        (Filling::NoTemplate, ""),
        (
            filling(&[], false),
            "The agent has filled in the template of this repository.",
        ),
        (
            filling(&["A", "@b"], true),
            "The agent has filled in the template of this repository, except for `A` and `@b`. The boxes are for a person to tick.",
        ),
        (
            filling(&["A", "B", "C"], false),
            "The agent has filled in the template of this repository, except for `A`, `B` and `C`.",
        ),
        (
            Filling::Empty { has_boxes: true },
            "Nobody has filled in the template of this repository yet. The boxes are for a person to tick.",
        ),
        (
            Filling::Several,
            "This repository has several templates for pull requests, so somebody has to choose one.",
        ),
        (
            Filling::Unread,
            "cruisectl couldn't read the template of this repository for pull requests, so it isn't filled in.",
        ),
        (
            Filling::TooLong,
            "The template of this repository for pull requests is too long for cruisectl, so it isn't filled in.",
        ),
    ] {
        assert_eq!(told(&filling), expected);
    }
    let many: Vec<String> = (0..30).map(|at| format!("H{at}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let text = told(&filling(&many, false));
    assert!(text.ends_with("`H9` and 20 more."), "{text}");
}

#[test]
fn accepted_ones_stand_before_the_words_of_the_agent() {
    let text = with(|facts| facts.accepted = Some("### Weakened checks\n\nx\n"));
    assert!(
        text.ends_with("### Weakened checks\n\nx\n\n### Checked\n"),
        "{text}"
    );
}

#[test]
fn no_secret_and_no_mark_gets_in() {
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let marks = add_part("", "").expect("marks");
    let summary = format!("```\n{marks}```\n{token}");
    let text = with(|facts| facts.summary = &summary);
    assert!(
        !text.contains(&token) && text.contains("(hidden)"),
        "{text}"
    );
    let whole = add_part("", &text).expect("a place");
    let part = own_part(&whole).expect("one part");
    assert!(part.ends_with("(hidden)"), "{part}");
}

#[test]
fn our_part_closes_nothing_and_skips_no_checks() {
    let text = with(|facts| facts.summary = "Fixes #12 [skip ci]");
    assert!(text.ends_with("\n\nFixes # 12 (skip ci)\n"), "{text}");
}

/// GitHub refuses more than 65,536 characters.
#[test]
fn the_longest_text_fits() {
    let words = "fixes #1 @a ".repeat(20_000);
    let sections: Vec<Section> = (0..50)
        .map(|_| Section {
            heading: "A".into(),
            text: words.clone(),
        })
        .collect();
    let heads = "# A\n".repeat(50);
    let above = format!("{heads}{}", "a".repeat(19_800));
    let above = fill(Template::Text(&above), &sections, &nothing_private());
    let commit = Sha("0".repeat(40));
    let line = format!("* `{}`\n", "a".repeat(60));
    let reviewed = line.repeat(98);
    let facts = SummaryFacts {
        commit: &commit,
        tests: TestsRun::Passed,
        review: SecondReview::NotYet,
        reviewed: Some(&reviewed),
        is_clean: true,
        said: Some(&words),
        is_withheld: false,
    };
    let accepted = accepted(None).map(|text| text + &"fixes # 1 ".repeat(2_200));
    let summary = summary(&facts, &nothing_private());
    let part = with(|facts| {
        facts.template = Some(&above.state);
        facts.summary = &summary;
        facts.accepted = accepted.as_deref();
    });
    let whole = add_part(&above.text, &part).expect("a place");
    assert!(
        (60_000..=65_536).contains(&whole.chars().count()),
        "{}",
        whole.chars().count()
    );
}
