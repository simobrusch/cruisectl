use super::*;

const FIELD: &str = "customfield_1";

fn about(field: Option<&str>, input: &StoryInput) -> EditedText {
    EditedText {
        draft: Uuid::new_v4(),
        account: None,
        edits: None,
        field: field.map(Into::into),
        input: input.clone(),
    }
}

#[test]
fn a_form_is_the_same_only_if_nothing_was_typed_anywhere() {
    let story = StoryInput {
        text: "Template".into(),
        ..StoryInput::default()
    };
    let titled = StoryInput {
        title: "Typed".into(),
        ..story.clone()
    };
    // Editors add an empty line at the end.
    assert!(about(None, &story).is_same_as("Template\n", &story));
    assert!(!about(None, &story).is_same_as("Template and more", &story));
    assert!(!about(None, &titled).is_same_as("Template", &story));
}

#[test]
fn an_empty_field_is_the_same_as_none() {
    let story = StoryInput::default();
    let mut empty = story.clone();
    empty.fields.insert(FIELD.into(), "".into());
    for story in [&story, &empty] {
        assert!(about(Some(FIELD), story).is_same_as("", story));
        assert!(!about(Some(FIELD), story).is_same_as("Typed", story));
    }
}
