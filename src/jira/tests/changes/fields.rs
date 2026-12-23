//! What Jira wants to know before a move.

use super::*;
use crate::domain::FieldAnswer;

/// A field on the screen of the way to Done.
fn field(name: &str, kind: &Value, rest: &Value) -> Value {
    let mut field = json!({"required": true, "name": name, "schema": kind});
    for (name, value) in rest.as_object().into_iter().flatten() {
        field[name] = value.clone();
    }
    field
}

fn resolution() -> Value {
    let values = json!([
        {"id": "1", "name": "Fixed"},
        {"id": "2", "name": "Old", "disabled": true},
        {"id": "3", "value": "Won't\u{1b} do"},
    ]);
    field(
        "Resolution",
        &json!({"type": "resolution"}),
        &json!({"allowedValues": values}),
    )
}

async fn with(fields: Value) -> Reader {
    let mut data = Data::scrum();
    data.writes.ways[3].fields = fields;
    Reader::once(data).await.0
}

/// Moves the story to Done with these answers.
async fn finish(reader: &Reader, answers: &[(&str, &str)]) -> Result<Status, PortError> {
    let answer = |(id, value): &(&str, &str)| FieldAnswer {
        id: (*id).into(),
        value: (*value).into(),
    };
    let change = StatusMove {
        fields: answers.iter().map(answer).collect(),
        ..to_status(1, TO_DO, &["4"])
    };
    reader.jira.move_story(&change).await
}

#[tokio::test(start_paused = true)]
async fn a_required_field_is_asked_for() {
    let number = field("Hours", &json!({"type": "number"}), &json!({}));
    let reason = field("Reason", &json!({"type": "string"}), &json!({}));
    let long = json!({"type": "string", "custom": "com.example:textarea"});
    let long = field("Notes", &long, &json!({}));
    let optional = json!({"required": false, "name": "Extra", "schema": {"type": "string"}});
    let reader = with(json!({
        "resolution": resolution(), "customfield_1": number, "customfield_2": reason,
        "customfield_3": long, "customfield_4": optional,
    }))
    .await;

    let Err(PortError::NeedsFields(asks)) = finish(&reader, &[]).await else {
        panic!("should ask");
    };

    let asks: Vec<(String, Vec<String>)> = asks
        .into_iter()
        .map(|x| (x.name, x.options.into_iter().map(|x| x.label).collect()))
        .collect();
    let options = vec!["Fixed".to_string(), "Won't do".into()];
    assert_eq!(asks.len(), 4);
    for asked in [
        ("Resolution".to_string(), options),
        ("Hours".into(), vec![]),
        ("Reason".into(), vec![]),
        ("Notes".into(), vec![]),
    ] {
        assert!(asks.contains(&asked), "{asks:?}");
    }
    assert_eq!(reader.changes(), Vec::<Value>::new());

    let answers = [
        ("resolution", "3"),
        ("customfield_1", " 2.5 "),
        ("customfield_2", "Shipped"),
        ("customfield_3", "One\n\nTwo"),
        ("unknown", "x"),
    ];
    finish(&reader, &answers).await.expect("should move");

    let text =
        |text: &str| json!({"type": "paragraph", "content": [{"type": "text", "text": text}]});
    let empty = json!({"type": "paragraph", "content": []});
    let fields = json!({
        "resolution": {"id": "3"},
        "customfield_1": 2.5,
        "customfield_2": "Shipped",
        "customfield_3": {"type": "doc", "version": 1, "content": [text("One"), empty, text("Two")]},
    });
    assert_eq!(
        reader.changes(),
        [json!({"transition": {"id": "41"}, "fields": fields})]
    );
}

/// Jira takes the old value if none is sent.
#[tokio::test(start_paused = true)]
async fn a_field_that_the_story_has_is_not_asked_for() {
    let summary = field("Summary", &json!({"type": "string"}), &json!({}));
    let due = field("Due date", &json!({"type": "date"}), &json!({}));
    let reader = with(json!({"summary": summary, "duedate": due})).await;
    reader
        .fake
        .edit(|data| data.set(1, "duedate", json!("2026-12-31")));

    finish(&reader, &[]).await.expect("should move");

    assert_eq!(reader.changes(), [json!({"transition": {"id": "41"}})]);
}

#[tokio::test(start_paused = true)]
async fn a_field_that_we_cannot_fill_in_leads_to_the_browser() {
    let users = json!({"type": "array", "items": "user"});
    let several = json!({"allowedValues": [{"id": "1", "value": "Web"}]});
    for (kind, rest) in [
        (json!({"type": "date"}), json!({})),
        (json!({"type": "datetime"}), json!({})),
        (json!({"type": "user"}), json!({})),
        (users, json!({})),
        (json!({"type": "array", "items": "option"}), several.clone()),
        (json!({"type": "option-with-child"}), several.clone()),
        // There is nothing to choose from.
        (json!({"type": "option"}), json!({"allowedValues": []})),
        (json!({"type": "string"}), several),
        (Value::Null, json!({})),
    ] {
        let odd = field("Odd", &kind, &rest);
        let reader = with(json!({"resolution": resolution(), "customfield_1": odd})).await;

        let moved = finish(&reader, &[]).await;

        let text = "Jira needs Odd for this, which can't be filled in here. \
                    Press o to open the story in your browser.";
        assert_eq!(moved, refused(text), "{kind}");
    }
}

/// Then Jira may know what to do, and it says so if it doesn't.
#[tokio::test(start_paused = true)]
async fn a_default_of_such_a_field_is_left_to_jira() {
    let rest = json!({"hasDefaultValue": true});
    let odd = field("Due date", &json!({"type": "date"}), &rest);
    let reader = with(json!({ "duedate": odd })).await;

    let moved = finish(&reader, &[]).await;

    assert_eq!(moved, refused("duedate: Due date is required."));
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_does_not_fit_is_not_sent() {
    let number = field("Hours", &json!({"type": "number"}), &json!({}));
    let reader = with(json!({"resolution": resolution(), "hours": number})).await;

    let gone = finish(&reader, &[("resolution", "2"), ("hours", "1")]).await;
    let blank = finish(&reader, &[("resolution", "1"), ("hours", " ")]).await;
    let word = finish(&reader, &[("resolution", "1"), ("hours", "NaN")]).await;

    let asked = |error: Result<Status, PortError>| error.expect_err("asks").to_string();
    assert_eq!(asked(gone), "Jira needs more for this: Resolution.");
    assert_eq!(asked(blank), "Jira needs more for this: Hours.");
    assert_eq!(word, refused("Hours has to be a number, such as 2.5."));
    assert_eq!(reader.changes(), Vec::<Value>::new());
}
