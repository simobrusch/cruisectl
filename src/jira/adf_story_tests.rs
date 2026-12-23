//! Whole stories as people write them: a clear one never stops, an unclear one
//! always does.

use serde_json::Value;

use super::criteria_cases::found;
use super::criteria_unread_cases::said;
use super::{node, para};
use crate::jira::adf::from_markdown;

/// Double brackets stand around the text of a panel.
fn story(markdown: &str) -> Vec<Value> {
    let blocks = |text: &str| {
        let document = from_markdown(text);
        let blocks = document["content"].as_array();
        blocks.expect("a document").clone()
    };
    let Some((before, rest)) = markdown.split_once("[[") else {
        return blocks(markdown);
    };
    let (inside, after) = rest.split_once("]]").expect("the end of the panel");
    let panel = node("panel", &blocks(inside));
    [blocks(before), vec![panel], blocks(after)].concat()
}

/// In a list of criteria, this comes behind it.
const AFTER_A_LIST: [&str; 19] = [
    "The export is used by finance.",
    "Thanks!",
    "Priorities were agreed with sales.",
    "Die Reihenfolge ist mit dem Vertrieb besprochen.",
    "The old page stays until June.\n\nPlease ask the shop team for test cards.",
    "Design: https://design.example/pay",
    "See [the concept](https://docs.example/pay) for details.",
    "https://docs.example/pay",
    "Estimate: 3 points",
    "**Priority:** high",
    "**Testing**\n\nTry it on a phone too.",
    "**Rollout**\n\nWith the next release.",
    "**Aufwand**\n\nZwei Wochen.\n\n**Ansprechpartner**\n\nDas Shop-Team.\n\n**Browser**\n\nChrome.",
    "See the screenshot below:\n\n[image]",
    "Example response:\n\n```json\n{\"paid\": true}\n```",
    "[[The bank is closed on Sundays.]]",
    "> We lost 40 payments last week.",
    "**Must be live before 1 March!**",
    "For admins the following is also needed.\n\n- Admins see all payments",
];

const CLEAR: [(&str, &str); 22] = [
    (
        "list",
        "## Acceptance criteria\n\n- Visa works\n- Amex works",
    ),
    (
        "checklist",
        "## Acceptance criteria\n\n- [ ] Visa works\n- [x] Amex works",
    ),
    ("numbers", "## AC\n\n1. Visa works\n2. Amex works"),
    (
        "table",
        "## Acceptance criteria\n\n| # | Criterion |\n|---|---|\n| 1 | Visa works |\n| 2 | Amex works |",
    ),
    (
        "smaller headings",
        "## Acceptance criteria\n\n### Cards\n\n- Visa works\n\n### Errors\n\n- Shows a message",
    ),
    (
        "bold groups",
        "**Acceptance criteria**\n\n**Cards**\n\n- Visa works\n\n**Errors**\n\n- Shows a message",
    ),
    (
        "sentences",
        "## Acceptance criteria\n\nVisa works.\n\nAmex works.",
    ),
    (
        "scenario in paragraphs",
        "## Acceptance criteria\n\nGiven a card\n\nWhen I pay\n\nThen it works",
    ),
    (
        "scenario in a list",
        "## Akzeptanzkriterien\n\n- Angenommen es gibt eine Karte\n- Wenn ich zahle\n- Dann geht es",
    ),
    (
        "scenario in code",
        "## Acceptance criteria\n\n```gherkin\nScenario: Visa\n  Given a card\n  Then it works\n```",
    ),
    (
        "bug",
        "## Steps to reproduce\n\n1. Pay\n\n## Expected result\n\nIt works.\n\n## Actual result\n\nIt crashes.",
    ),
    (
        "bug in lines",
        "Expected result: It works\n\nActual result: It crashes",
    ),
    (
        "note",
        "## Acceptance criteria\n\n- Visa works\n\nNote: amounts are in CHF.",
    ),
    (
        "own headings",
        "## Goal\n\nMore sales.\n\n## Acceptance criteria\n\n- Visa works\n\n## Notes\n\n- Ask the bank",
    ),
    (
        "known bold sections",
        "**Acceptance criteria**\n\n- Visa works\n\n**Out of scope**\n\n- Amex\n\n**Notes**\n\nAsk the bank.",
    ),
    (
        "description around",
        "**Description**\n\nBuyers want cards.\n\n**Acceptance criteria**\n\n- Visa works\n\n**Environment**\n\n- Chrome",
    ),
    (
        "plain title",
        "Buyers want cards.\n\nAcceptance criteria:\n\n- Visa works",
    ),
    // From here on they are our own ones.
    (
        "sentences with Given",
        "## Acceptance criteria\n\n- Given I am logged in, when I click Save, the form is saved\n- Given I am \
         offline, when I click Save, I see a hint\n\nAgreed with sales.",
    ),
    (
        "two sections",
        "## Backend\n\n### Acceptance criteria\n\n- 200 with a token\n\n## Frontend\n\n### Acceptance \
         criteria\n\n- A spinner while loading\n\nDesign: https://design.example/pay",
    ),
    (
        "numbered scenarios",
        "## AC\n\n- AC1: Given a card\n- When I pay\n- Then it works\n- AC2: Given no card\n- When I pay\n- \
         Then I see a hint",
    ),
    (
        "table of steps",
        "## Akzeptanzkriterien\n\n| | |\n|---|---|\n| Angenommen | eine Karte |\n| Wenn | ich zahle |\n| \
         Dann | geht es |",
    ),
    (
        "picture in a scenario",
        "## Acceptance criteria\n\nGiven a card\n\n[image]\n\nWhen I pay\n\nThen it works\n\nEstimate: 2 points",
    ),
];

const UNCLEAR: [(&str, &str); 16] = [
    ("no description", ""),
    ("no criteria", "Buyers want to pay by card."),
    ("nothing decided", "## Acceptance criteria\n\nTBD"),
    ("only a picture", "## Acceptance criteria\n\n[image]"),
    (
        "only a definition of done",
        "## Definition of done\n\n- Reviewed",
    ),
    (
        "only questions",
        "## Acceptance criteria\n\n### Questions\n\n- Which cards?",
    ),
    (
        "only a quote",
        "## Acceptance criteria\n\n> Visa should work",
    ),
    (
        "half a scenario alone",
        "## AC\n\nGiven a card\n\nWhen I pay",
    ),
    (
        "list below a plain title",
        "## AC\n\n- Visa works\n\nOut of scope:\n\n- Amex\n\nErrors:\n\n- Shows a message",
    ),
    (
        "table below an unknown title",
        "**AC**\n\n- Visa works\n\n**Errors**\n\n| 1 | Shows a message |\n|---|---|\n| 2 | Logs it |",
    ),
    (
        "empty section above another one",
        "**Acceptance criteria**\n\n**User story**\n\nAs a buyer I want to pay by card.",
    ),
    // From here on they are our own ones.
    (
        "list below an unknown title",
        "**Acceptance criteria**\n\n- Visa works\n\n**Refunds**\n\n- Money comes back",
    ),
    (
        "an open entry",
        "## Acceptance criteria\n\n- Visa works\n- TBD",
    ),
    (
        "half a scenario beside criteria",
        "## Akzeptanzkriterien\n\n- Visa geht\n\n### Szenario: Amex\n\n- Angenommen es gibt eine Karte\n- \
         Wenn ich zahle",
    ),
    (
        "a scenario after another section",
        "## Acceptance criteria\n\n- Visa works\n\n## Notes\n\nAsk the bank.\n\n## Scenario: Amex\n\n- \
         Given a card\n- Then it works",
    ),
    (
        "a scenario that is quoted",
        "## Acceptance criteria\n\n- Visa works\n\n> Given a card\n>\n> Then it works",
    ),
];

#[test]
fn a_clear_story_never_stops() {
    let mut stopped = Vec::new();
    let mut check = |name: &str, markdown: &str| {
        let story = story(markdown);
        let why = said(&story);
        if !why.is_empty() || found(&story).is_empty() {
            stopped.push(format!("{name}: {why}"));
        }
    };
    for (name, markdown) in CLEAR {
        check(name, markdown);
    }
    for rest in AFTER_A_LIST {
        for title in ["## Acceptance criteria", "**Acceptance criteria**"] {
            check(rest, &format!("{title}\n\n- Visa works\n\n{rest}"));
        }
    }
    assert!(stopped.is_empty(), "{stopped:#?}");
}

#[test]
fn an_unclear_story_always_stops() {
    let is_missed = |markdown: &str| said(&story(markdown)).is_empty();
    let missed = UNCLEAR.iter().filter(|(_, markdown)| is_missed(markdown));
    let missed: Vec<_> = missed.map(|(name, _)| name).collect();
    assert!(missed.is_empty(), "{missed:?}");
    let synced = node("syncBlock", &[]);
    let with_more = [story("## AC\n\n- Visa works"), vec![synced]].concat();
    assert!(said(&with_more).contains("[synced block]"));
    assert!(!said(&[para("Buyers want cards.")]).is_empty());
}
