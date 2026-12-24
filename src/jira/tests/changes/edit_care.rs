//! Changes of a story at the same moment as others, and lost answers.

use serde_json::json;

use super::edit::{change, filled, plain, reader, text};
use super::*;
use crate::domain::{Changed, ESTIMATE, Landed, Replaced, TEXT, TITLE};

#[tokio::test(start_paused = true)]
async fn a_change_in_the_gap_is_reported() {
    let (reader, story) = reader(filled()).await;
    reader.fake.edit(|data| {
        // After our look at the story, but before our change.
        data.writes.just_before = Some(|data| {
            data.lena_writes(1, TEXT, plain(&["One", "Lost?", "Three"]));
            data.lena_writes(1, "labels", json!(["cards", "web", "lena"]));
        });
    });
    let mine = [text("One\n\nTwo of mine\n\nThree"), ("labels", json!([]))];
    let saved = reader.save(&change(&story, &mine)).await;

    let replaced = Replaced {
        field: TEXT.into(),
        who: "Lena".into(),
        text: "One\n\nLost?\n\nThree".into(),
    };
    assert_eq!(saved.replaced, [replaced]);
    // Labels are added and removed one by one, so hers is still there.
    assert_eq!(reader.field("labels"), json!(["lena"]));
}

#[tokio::test(start_paused = true)]
async fn an_ordinary_change_has_nothing_to_report() {
    let mut data = filled();
    data.lena_writes(1, TITLE, json!("Before that"));
    let (reader, story) = reader(data).await;
    reader.fake.edit(|data| {
        data.writes.just_before = Some(|data| data.lena_writes(1, "priority", Value::Null));
        data.writes.meanwhile = Some(|data| data.lena_writes(1, TITLE, json!("Later")));
    });
    let mine = change(&story, &[(TITLE, json!("Mine"))]);
    let saved = reader.save(&mine).await;
    assert_eq!(saved.replaced, []);
    assert!(!saved.is_unchecked);
    assert_eq!(saved.now[TITLE], "Mine");
}

#[tokio::test(start_paused = true)]
async fn a_history_that_can_t_be_read_is_said() {
    let (reader, story) = reader(filled()).await;
    reader.fake.edit(|data| {
        data.writes.meanwhile = Some(|data| data.issue(1).older_history += 3);
    });
    let mine = change(&story, &[(TITLE, json!("Mine"))]);
    assert!(reader.save(&mine).await.is_unchecked);
}

#[tokio::test(start_paused = true)]
async fn another_value_in_the_same_field_asks() {
    let (reader, story) = reader(filled()).await;
    reader.fake.edit(|data| {
        data.lena_writes(1, "priority", json!({"id": "4", "name": "Low"}));
        data.lena_writes(1, TITLE, json!("Title of Lena"));
    });
    let mine = change(&story, &[("priority", json!({"id": "2"}))]);
    let Changed::Conflict(conflicts) = reader.edit(&mine).await else {
        panic!("nobody was asked");
    };
    assert_eq!(conflicts.len(), 1);
    let conflict = &conflicts[0];
    assert_eq!((&*conflict.field, &*conflict.theirs), ("priority", "Low"));
    assert!(conflict.text.is_none() && reader.changes().is_empty());

    let mut sure = mine.clone();
    sure.replaces = [("priority".to_string(), conflict.now.clone())].into();
    reader.save(&sure).await;
    assert_eq!(reader.field("priority")["id"], "2");
    // Nobody touched this one here.
    assert_eq!(reader.field(TITLE), json!("Title of Lena"));
}

#[tokio::test(start_paused = true)]
async fn labels_of_others_stay() {
    let (reader, story) = reader(filled()).await;
    reader
        .fake
        .edit(|data| data.lena_writes(1, "labels", json!(["web", "lena"])));
    let mine = change(&story, &[("labels", json!(["cards", "mine"]))]);
    reader.save(&mine).await;
    assert_eq!(reader.field("labels"), json!(["lena", "mine"]));
}

#[tokio::test(start_paused = true)]
async fn an_exact_change_mixes_with_nothing() {
    let (reader, story) = reader(filled()).await;
    let mut back = change(&story, &[("labels", json!([])), (TITLE, json!("Old"))]);
    back.exact = true;
    reader
        .fake
        .edit(|data| data.lena_writes(1, "labels", json!(["cards", "web", "lena"])));
    let Changed::Conflict(conflicts) = reader.edit(&back).await else {
        panic!("it was mixed");
    };
    assert_eq!(conflicts[0].field, "labels");
    assert!(reader.changes().is_empty());

    // A document goes back as it was, letter for letter.
    let old = plain(&["Old"]);
    let mut back = change(&story, &[(TEXT, old)]);
    back.exact = true;
    reader.save(&back).await;
    assert_eq!(reader.texts(), ["Old"]);
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_is_looked_up() {
    let mine = [
        text("One\n\nTwo of mine\n\nThree"),
        (TITLE, json!("Mine")),
        ("labels", json!(["cards", "mine"])),
        (ESTIMATE, json!(8.0)),
    ];
    for (loss, is_there) in [(Loss::BeforeIt, false), (Loss::AfterIt, true)] {
        let (reader, story) = reader(filled()).await;
        reader.fake.edit(|data| data.writes.loss = Some(loss));
        let mine = change(&story, &mine);
        let answer = reader.jira.edit_story(&mine).await;
        assert!(matches!(answer, Err(PortError::NoAnswer(_))), "{answer:?}");

        let landed = reader.jira.find_change(&mine).await.expect("an answer");
        let all = [TEXT, ESTIMATE, "labels", TITLE].map(String::from).to_vec();
        let (there, missing) = if is_there {
            (all, Vec::new())
        } else {
            (Vec::new(), all)
        };
        assert_eq!((landed.there, landed.missing), (there, missing));
        assert!(landed.other.is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn something_else_in_the_field_is_neither_there_nor_missing() {
    let (reader, story) = reader(filled()).await;
    let mine = [(TITLE, json!("Mine")), text("One\n\nTwo of mine\n\nThree")];
    let mine = change(&story, &mine);
    reader.fake.edit(|data| {
        data.lena_writes(1, TITLE, json!("Title of Lena"));
        data.lena_writes(1, TEXT, plain(&["One", "Two of Lena", "Three"]));
    });
    let landed = reader.jira.find_change(&mine).await.expect("an answer");
    let Landed { there, missing, .. } = &landed;
    assert!(there.is_empty() && missing.is_empty());
    assert_eq!(landed.other, [TEXT, TITLE]);
    assert_eq!(landed.now[TITLE], "Title of Lena");
}

#[tokio::test(start_paused = true)]
async fn a_story_that_is_gone_or_closed_to_the_user_is_told() {
    let (reader, story) = reader(filled()).await;
    let mine = change(&story, &[(TITLE, json!("Mine"))]);
    reader.fake.edit(|data| data.denied.push("EDIT_ISSUES"));
    let answer = reader.jira.edit_story(&mine).await;
    assert_eq!(
        answer,
        refused("You do not have permission to edit issues.")
    );

    reader.fake.edit(|data| data.remove(1));
    let gone = "PAY-1 isn't in Jira any more, or you may not see it now.";
    assert_eq!(reader.jira.edit_story(&mine).await, refused(gone));
    assert_eq!(
        reader.jira.find_change(&mine).await.err(),
        refused::<()>(gone).err()
    );
    assert_eq!(
        reader.jira.open_story(&key(1)).await.err(),
        refused::<()>(gone).err()
    );
}

#[tokio::test(start_paused = true)]
async fn another_story_with_the_same_key_is_left_alone() {
    let (reader, story) = reader(filled()).await;
    let mut mine = change(&story, &[(TITLE, json!("Mine"))]);
    mine.id = id(2);
    let answer = reader.jira.edit_story(&mine).await;
    assert_eq!(
        answer,
        refused("PAY-1 is another story in Jira now, so nothing was sent.")
    );
}

/// The history of a change that got there but whose answer didn't.
#[tokio::test(start_paused = true)]
async fn a_lost_answer_tells_what_the_change_replaced() {
    let (reader, story) = reader(filled()).await;
    let mark = reader.jira.history_mark(&story.key).await.expect("asked");
    reader.fake.edit(|data| {
        data.writes.just_before = Some(|data| data.lena_writes(1, TITLE, json!("Of Lena")));
        data.writes.loss = Some(Loss::AfterIt);
    });
    let mut mine = change(&story, &[(TITLE, json!("Mine"))]);
    assert!(reader.jira.edit_story(&mine).await.is_err());

    let landed = reader.jira.find_change(&mine).await.expect("an answer");
    assert!(landed.is_unchecked, "nobody knows how it was before");
    mine.mark = mark;
    let landed = reader.jira.find_change(&mine).await.expect("an answer");
    let texts: Vec<&str> = landed.replaced.iter().map(|x| x.text.as_str()).collect();
    assert_eq!((texts, landed.is_unchecked), (vec!["Of Lena"], false));
}

/// A project can name its fields in a way that nobody has seen yet.
#[tokio::test(start_paused = true)]
async fn an_unknown_name_in_the_history_is_unknown() {
    let (reader, story) = reader(filled()).await;
    reader.fake.edit(|data| {
        data.writes.just_before = Some(|data| data.lena_writes(1, TITLE, json!("Of Lena")));
        data.writes.meanwhile = Some(|data| {
            for entry in &mut data.issue(1).history {
                entry["items"][0]["field"] = json!("Zusammenfassung");
                entry["items"][0]["fieldId"] = json!("x");
            }
        });
    });
    let saved = reader
        .save(&change(&story, &[(TITLE, json!("Mine"))]))
        .await;
    assert!(saved.is_unchecked && saved.replaced.is_empty());
}

#[tokio::test(start_paused = true)]
async fn each_field_is_found_in_the_history() {
    let fields = [
        (TITLE, json!("Mine"), json!("Of Lena"), "Of Lena"),
        (
            "priority",
            json!({"id": "2"}),
            json!({"id": "4", "name": "Low"}),
            "Low",
        ),
        (
            "priority",
            Value::Null,
            json!({"id": "4", "name": "Low"}),
            "Low",
        ),
        (ESTIMATE, json!(8.0), json!(13.0), "13.0"),
        (ESTIMATE, Value::Null, json!(13.0), "13.0"),
        (
            "assignee",
            json!({"accountId": "alex-1"}),
            json!({"accountId": "lena-2", "displayName": "Lena"}),
            "Lena",
        ),
    ];
    for (id, mine, theirs, shown) in fields {
        let (reader, story) = reader(filled()).await;
        let mark = reader.jira.history_mark(&story.key).await.expect("asked");
        let mut mine = change(&story, &[(id, mine)]);
        mine.mark = mark;
        let name = if id == ESTIMATE {
            "customfield_10016"
        } else {
            id
        };
        // As if she had been first, and nobody had seen it.
        reader.fake.edit(|data| data.lena_writes(1, name, theirs));
        mine.replaces = story_now(&reader, &story.key).await;
        reader.save(&mine).await;
        let landed = reader.jira.find_change(&mine).await.expect("an answer");
        let texts: Vec<&str> = landed.replaced.iter().map(|x| x.text.as_str()).collect();
        assert_eq!((texts, landed.is_unchecked), (vec![shown], false), "{id}");
    }
}

async fn story_now(reader: &Reader, key: &StoryKey) -> crate::domain::StoryValues {
    let story = reader.jira.open_story(key).await.expect("a story");
    story.base.values().clone()
}
