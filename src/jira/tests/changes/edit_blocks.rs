//! Changes of a description that a colleague changes too.

use serde_json::json;

use super::edit::{change, document, filled, paragraph, plain, reader, text};
use super::*;
use crate::domain::{Changed, Conflict, TEXT};

#[tokio::test(start_paused = true)]
async fn a_colleagues_text_is_never_lost() {
    let (reader, story) = reader(filled()).await;
    let theirs = plain(&["One", "Two of Lena", "Three", "Four"]);
    let their_text = theirs.clone();
    reader
        .fake
        .edit(move |data| data.lena_writes(1, TEXT, their_text));

    let mine = change(&story, &[text("One\n\nTwo of mine\n\nThree")]);
    let answer = reader.edit(&mine).await;
    assert!(matches!(answer, Changed::Conflict(_)), "{answer:?}");
    // Nothing was sent, so all of it is still there.
    assert!(reader.changes().is_empty());
    assert_eq!(reader.field(TEXT), theirs);

    // Even if the user wants to replace it, only the block in question goes.
    let Changed::Conflict(conflicts) = answer else {
        unreachable!()
    };
    let mut sure = mine.clone();
    sure.replaces = [(TEXT.to_string(), conflicts[0].now.clone())].into();
    reader.save(&sure).await;
    assert_eq!(reader.texts(), ["One", "Two of mine", "Three", "Four"]);
}

#[tokio::test(start_paused = true)]
async fn different_blocks_merge() {
    let (reader, story) = reader(filled()).await;
    let theirs = plain(&["One of Lena", "Two", "Three"]);
    reader
        .fake
        .edit(move |data| data.lena_writes(1, TEXT, theirs));

    // The block next to it.
    let mine = change(&story, &[text("One\n\nTwo of mine\n\nThree\n\nFour")]);
    let saved = reader.save(&mine).await;

    assert!(saved.is_merged);
    assert_eq!(
        reader.texts(),
        ["One of Lena", "Two of mine", "Three", "Four"]
    );
    // What the change replaced for an undo is the text of Lena.
    assert_eq!(saved.before[TEXT], plain(&["One of Lena", "Two", "Three"]));
}

#[tokio::test(start_paused = true)]
async fn the_same_block_asks() {
    let (reader, story) = reader(filled()).await;
    let theirs = plain(&["One", "Two of Lena", "Three"]);
    let their_text = theirs.clone();
    reader
        .fake
        .edit(move |data| data.lena_writes(1, TEXT, their_text));

    let mine = change(&story, &[text("One\n\nTwo of mine\n\nThree")]);
    let conflict = Conflict {
        field: TEXT.into(),
        now: theirs,
        theirs: "Two of Lena".into(),
        text: Some(("Two".into(), "Two of mine".into())),
    };
    assert_eq!(reader.edit(&mine).await, Changed::Conflict(vec![conflict]));

    // A yes is only about what the user saw.
    let newer = plain(&["One", "Two of Lena, again", "Three"]);
    let mut sure = mine.clone();
    sure.replaces = [(TEXT.to_string(), reader.field(TEXT))].into();
    reader
        .fake
        .edit(move |data| data.lena_writes(1, TEXT, newer));
    let Changed::Conflict(conflicts) = reader.edit(&sure).await else {
        panic!("nobody was asked");
    };
    assert_eq!(conflicts[0].theirs, "Two of Lena, again");
    assert!(reader.changes().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_removed_block_that_somebody_changed_asks_too() {
    let (reader, story) = reader(filled()).await;
    let theirs = plain(&["One", "Two of Lena", "Three"]);
    reader
        .fake
        .edit(move |data| data.lena_writes(1, TEXT, theirs));
    let answer = reader.edit(&change(&story, &[text("One\n\nThree")])).await;
    let Changed::Conflict(conflicts) = answer else {
        panic!("nobody was asked");
    };
    assert_eq!(conflicts[0].text, Some(("Two".into(), String::new())));
}

#[tokio::test(start_paused = true)]
async fn new_ids_of_jira_are_no_change_of_a_colleague() {
    let (reader, story) = reader(filled()).await;
    let mut same = plain(&["One", "Two", "Three"]);
    for block in same["content"].as_array_mut().expect("blocks") {
        block["attrs"]["localId"] = json!("another");
    }
    reader
        .fake
        .edit(move |data| data.lena_writes(1, TEXT, same));

    let saved = reader
        .save(&change(&story, &[text("One\n\nTwo of mine\n\nThree")]))
        .await;
    assert!(!saved.is_merged);
    assert_eq!(reader.texts(), ["One", "Two of mine", "Three"]);
}

#[tokio::test(start_paused = true)]
async fn the_same_change_by_both_needs_no_question() {
    let (reader, story) = reader(filled()).await;
    let theirs = plain(&["One", "Two, better", "Three"]);
    reader
        .fake
        .edit(move |data| data.lena_writes(1, TEXT, theirs));
    let mine = change(&story, &[text("One\n\nTwo, better\n\nThree")]);
    reader.save(&mine).await;
    // Jira has it already.
    assert!(reader.changes().is_empty());
}

fn picture() -> Value {
    json!({"type": "mediaSingle", "attrs": {"layout": "center"}, "content": [
        {"type": "media", "attrs": {"type": "file", "id": "f-1", "collection": "", "alt": "Plan"}},
    ]})
}

#[tokio::test(start_paused = true)]
async fn a_missing_picture_is_confirmed_first() {
    let mut data = filled();
    data.set(1, TEXT, document(&[paragraph("One"), picture()]));
    let (reader, story) = reader(data).await;
    let shown = story
        .base
        .text()
        .lines()
        .last()
        .expect("a placeholder")
        .to_string();
    assert!(shown.starts_with("{{"), "{shown}");

    let mut mine = change(&story, &[text("One of mine")]);
    assert_eq!(
        reader.edit(&mine).await,
        Changed::Drops(vec![shown.clone()])
    );
    assert!(reader.changes().is_empty());
    assert_eq!(reader.field(TEXT)["content"][1], picture());

    mine.drops = vec![shown.clone()];
    reader.save(&mine).await;
    assert_eq!(reader.texts(), ["One of mine"]);

    // Where the picture stays, all of it stays.
    let mut data = filled();
    data.set(1, TEXT, document(&[paragraph("One"), picture()]));
    reader.fake.hold(data);
    let kept = change(&story, &[text(&format!("New\n\n{shown}"))]);
    reader.save(&kept).await;
    let stored = &reader.field(TEXT)["content"][1];
    assert_eq!(stored["content"], picture()["content"]);
}

#[tokio::test(start_paused = true)]
async fn a_made_up_placeholder_is_refused() {
    let mut data = filled();
    data.set(1, TEXT, document(&[paragraph("One"), picture()]));
    let (reader, story) = reader(data).await;
    let shown = story.base.text().replace("One", "Two");
    let twice = format!("{shown}\n\n{}", story.base.text());
    let answer = reader
        .jira
        .edit_story(&change(&story, &[text(&twice)]))
        .await;
    let Err(PortError::Refused(why)) = answer else {
        panic!("sent");
    };
    assert!(why.starts_with("More than once:"), "{why}");
    assert!(reader.changes().is_empty());
}
