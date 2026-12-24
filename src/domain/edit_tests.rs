use super::*;
use crate::domain::{Choice, FormKind};

fn story() -> OpenStory {
    let options = [("2", "High"), ("3", "Low")].map(|(via, label)| Choice {
        via: via.into(),
        label: label.into(),
    });
    let field = |id: &str, name: &str, kind| FormField {
        id: id.into(),
        name: name.into(),
        kind,
        is_required: false,
    };
    let values = [
        (TITLE, json!("Pay by card")),
        (TEXT, json!({"type": "doc"})),
        (ESTIMATE, json!(0.1)),
        ("labels", json!([])),
        ("priority", json!({"id": "2"})),
    ];
    OpenStory {
        id: IssueId("1".into()),
        key: StoryKey("PAY-1".into()),
        project: "PAY".into(),
        kind: "Story".into(),
        url: String::new(),
        values: values.map(|(id, value)| (id.to_string(), value)).into(),
        text: "Why".into(),
        fields: vec![
            field("labels", "Labels", FormKind::Labels),
            field("priority", "Priority", FormKind::One(options.into())),
        ],
        locked: BTreeMap::new(),
    }
}

#[test]
fn what_nobody_touched_is_no_change() {
    let story = story();
    let input = story.input();
    assert_eq!((input.estimate, &*input.title), (Some(0.1), "Pay by card"));
    let (before, after) = story.changes(&input);
    assert!(before.is_empty() && after.is_empty(), "{after:?}");
}

#[test]
fn each_changed_field_has_its_old_and_its_new_value() {
    let story = story();
    let mut input = story.input();
    input.title = " Pay by credit card ".into();
    input.text = "Because".into();
    input.estimate = None;
    input.fields = [("labels".to_string(), json!(["new"]))].into();

    let (before, after) = story.changes(&input);
    let expected = [
        (TITLE, json!("Pay by credit card")),
        (TEXT, json!("Because")),
        (ESTIMATE, Value::Null),
        ("labels", json!(["new"])),
        ("priority", Value::Null),
    ];
    let expected: StoryValues = expected.map(|(id, value)| (id.to_string(), value)).into();
    assert_eq!(after, expected);
    assert_eq!(before, story.values);

    let mut locked = story.clone();
    locked.locked = [(TEXT.to_string(), "No.".to_string())].into();
    assert!(!locked.changes(&input).1.contains_key(TEXT));
}

#[test]
fn values_have_names() {
    let story = story();
    assert_eq!(story.shown("priority", &json!({"id": "3"})), "Low");
    assert_eq!(story.shown("priority", &Value::Null), "nothing");
    assert_eq!(story.shown(ESTIMATE, &json!(2.5)), "2.5");
    assert_eq!(story.shown(TITLE, &json!("New")), "New");
    assert_eq!(story.shown("labels", &json!([])), "nothing");
    let names = [TITLE, TEXT, ESTIMATE, "priority", "other"].map(|id| story.name_of(id));
    let expected = ["Title", "Description", "Estimate", "Priority", "other"];
    assert_eq!(names, expected);
}
