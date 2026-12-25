use serde_json::{Value, json};

use super::{PostText, opened, post_text};
use crate::domain::Person;

fn person(name: &str) -> Person {
    Person {
        id: format!("id of {name}"),
        name: name.into(),
    }
}

fn doc(content: &Value) -> Value {
    json!({"type": "doc", "version": 1, "content": content})
}

fn mention(name: &str) -> Value {
    json!({"type": "mention", "attrs": {"id": format!("id of {name}"), "text": format!("@{name}")}})
}

fn written(typed: &str, people: &[Person]) -> PostText {
    post_text(typed, people, None).expect("a text that Jira takes")
}

#[test]
fn only_people_that_were_picked_are_mentioned() {
    let text = written(
        "Hi @Anna Lee, and @Anna! Not @Ben.",
        &[person("Anna"), person("Anna Lee")],
    );

    let expected = doc(&json!([{"type": "paragraph", "content": [
        {"type": "text", "text": "Hi "},
        mention("Anna Lee"),
        {"type": "text", "text": ", and "},
        mention("Anna"),
        {"type": "text", "text": "! Not @Ben."},
    ]}]));
    assert_eq!(text.body, expected);
    assert_eq!(text.mentions, ["Anna Lee", "Anna"]);
}

#[test]
fn a_name_in_code_in_a_link_or_in_an_address_stays_text() {
    for typed in [
        "`@Anna`",
        "```\n@Anna\n```",
        "[@Anna](https://shop.example)",
        "team@Anna",
        "@Annabel",
    ] {
        let text = written(typed, &[person("Anna")]);
        assert_eq!(text.mentions, [] as [&str; 0], "{typed}");
        assert!(!text.body.to_string().contains("mention"), "{typed}");
    }
}

#[test]
fn a_mention_in_a_list_keeps_the_text_around_it_bold() {
    let text = written("- **ask @Anna now**", &[person("Anna")]);

    let json = text.body.to_string();
    assert_eq!(text.mentions, ["Anna"]);
    assert_eq!(json.matches("strong").count(), 2, "{json}");
}

#[test]
fn what_jira_can_not_hold_is_refused_with_the_reason() {
    let error = post_text("| a |\n|---|\n| b | c |", &[], None).expect_err("a lost cell");

    assert!(error.contains("Line 3 has more cells"), "{error}");
}

#[test]
fn what_markdown_can_not_say_comes_back_from_an_edit() {
    let status = json!({"type": "status", "attrs": {"text": "READY", "color": "green"}});
    let before = doc(&json!([{"type": "paragraph", "content": [
        {"type": "text", "text": "It is "}, status, {"type": "text", "text": " for "},
        mention("Ben"),
    ]}]));
    let text = opened(&before).expect("editable").text;
    assert!(text.contains("{{status 1: READY}}"), "{text}");

    let longer = post_text(&format!("{text} and more"), &[], Some(&before)).expect("a text");
    assert_eq!(longer.gone, [] as [&str; 0]);
    let json = longer.body.to_string();
    assert!(
        json.contains("READY") && json.contains("id of Ben"),
        "{json}"
    );

    let shorter = post_text("It is done", &[], Some(&before)).expect("a text");
    assert_eq!(shorter.gone, ["{{status 1: READY}}", "{{mention 2: @Ben}}"]);
}
