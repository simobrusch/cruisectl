use super::*;
use crate::paths::{Folders, Profile};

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

/// The window creates it, and the engine looks for left texts all the time.
#[test]
fn a_new_file_is_never_taken_for_one_that_was_left() {
    let home = tempfile::tempdir().expect("temp dir");
    let folder = |name: &str| home.path().join(name);
    let folders = Folders {
        config: folder("config"),
        data: folder("data"),
        runtime: None,
        temp: folder("temp"),
    };
    let engine = EditorFiles::new(&Paths::in_folders(&folders, 501, &Profile::demo()));
    let window = EditorFiles {
        meanwhile: Some(|files| {
            let left = files.left();
            assert_eq!((left.texts, left.unreadable), (vec![], vec![]));
        }),
        ..engine.clone()
    };
    let about = about(None, &StoryInput::default());

    let file = window.lend(&about, "Words").expect("a file");
    assert_eq!(engine.left().texts, []);
    drop(file);

    let left = engine.left();
    assert_eq!(left.unreadable, Vec::<PathBuf>::new());
    let [text] = left.texts.try_into().expect("one text");
    assert_eq!((text.about, text.text.as_str()), (about, "Words"));
}
