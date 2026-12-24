//! Changes of the fields of a story.

use serde_json::json;

use super::*;
use crate::domain::{
    Changed, ESTIMATE, FormKind, OpenStory, SavedChange, StoryChange, StoryValues, TEXT, TITLE,
};

pub(super) const PATH: &str = "/rest/api/3/issue/PAY-1";

pub(super) fn paragraph(text: &str) -> Value {
    json!({"type": "paragraph", "attrs": {"localId": format!("id-{text}")},
           "content": [{"type": "text", "text": text}]})
}

pub(super) fn document(blocks: &[Value]) -> Value {
    json!({"type": "doc", "version": 1, "content": blocks})
}

/// Paragraphs with these texts.
pub(super) fn plain(texts: &[&str]) -> Value {
    let blocks: Vec<Value> = texts.iter().map(|text| paragraph(text)).collect();
    document(&blocks)
}

/// PAY-1 has a value in each field, and three paragraphs.
pub(super) fn filled() -> Data {
    let mut data = Data::scrum();
    data.set(1, TITLE, json!("Pay by card"));
    data.set(1, TEXT, plain(&["One", "Two", "Three"]));
    data.set(1, "labels", json!(["cards", "web"]));
    data.set(1, "priority", json!({"id": "3", "name": "Medium"}));
    data.set(1, "customfield_10016", json!(3.0));
    let alex = json!({"accountId": "alex-1", "displayName": "Alex"});
    data.set(1, "assignee", alex);
    data.set(1, "parent", json!({"id": "9", "key": "PAY-9"}));
    data
}

pub(super) async fn reader(data: Data) -> (Reader, OpenStory) {
    let reader = Reader::once(data).await.0;
    let story = reader.jira.open_story(&key(1)).await.expect("a story");
    (reader, story)
}

/// What the user makes of these fields.
pub(super) fn change(story: &OpenStory, after: &[(&str, Value)]) -> StoryChange {
    let after: StoryValues = after
        .iter()
        .map(|(id, value)| ((*id).to_string(), value.clone()))
        .collect();
    let before = after
        .keys()
        .map(|id| (id.clone(), story.base.get(id).clone()));
    StoryChange {
        id: story.id.clone(),
        key: story.key.clone(),
        before: before.collect(),
        after,
        replaces: StoryValues::new(),
        drops: Vec::new(),
        exact: false,
        mark: None,
    }
}

pub(super) fn text(text: &str) -> (&'static str, Value) {
    (TEXT, json!(text))
}

impl Reader {
    pub(super) async fn edit(&self, change: &StoryChange) -> Changed {
        self.jira.edit_story(change).await.expect("an answer")
    }

    pub(super) async fn save(&self, change: &StoryChange) -> SavedChange {
        match self.edit(change).await {
            Changed::Saved(saved) => *saved,
            other => panic!("not saved: {other:?}"),
        }
    }

    pub(super) fn field(&self, id: &str) -> Value {
        self.fake.edit(|data| data.issue(1).fields[id].clone())
    }

    /// The paragraphs that Jira has.
    pub(super) fn texts(&self) -> Vec<String> {
        let document = self.field(TEXT);
        let blocks = document["content"].as_array().into_iter().flatten();
        let text = |block: &Value| block["content"][0]["text"].as_str().map(String::from);
        blocks.filter_map(text).collect()
    }
}

#[tokio::test(start_paused = true)]
async fn a_story_opens_with_all_fields_and_what_can_be_changed() {
    let (_, story) = reader(filled()).await;

    assert_eq!((&story.key, &story.id), (&key(1), &id(1)));
    assert_eq!((&*story.project, &*story.kind), ("PAY", "Story"));
    assert_eq!(story.url, "https://example.atlassian.net/browse/PAY-1");
    assert_eq!(story.base.text(), "One\n\nTwo\n\nThree\n");
    let expected = [
        (TITLE, json!("Pay by card")),
        (TEXT, plain(&["One", "Two", "Three"])),
        ("labels", json!(["cards", "web"])),
        ("parent", json!({"key": "PAY-9"})),
        ("priority", json!({"id": "3"})),
        ("assignee", json!({"accountId": "alex-1"})),
        (ESTIMATE, json!(3.0)),
    ];
    let expected: StoryValues = expected.map(|(id, value)| (id.to_string(), value)).into();
    assert_eq!(*story.base.values(), expected);
    let ids: Vec<&str> = story.fields.iter().map(|x| &*x.id).collect();
    assert_eq!(ids, ["labels", "parent", "priority", "assignee"]);
    let shown: Vec<String> = story
        .fields
        .iter()
        .map(|field| field.shown(story.base.get(&field.id)))
        .collect();
    assert_eq!(shown, ["cards web", "PAY-9", "Medium", "Alex"]);
    assert!(story.locked.is_empty(), "{:?}", story.locked);
}

#[tokio::test(start_paused = true)]
async fn only_changed_fields_are_sent() {
    let (reader, story) = reader(filled()).await;

    let saved = reader
        .save(&change(&story, &[(TITLE, json!("Pay by credit card"))]))
        .await;
    assert_eq!(saved.now[TITLE], "Pay by credit card");
    assert_eq!(saved.before[TITLE], "Pay by card");
    let expected = json!({"fields": {"summary": "Pay by credit card"}});
    assert_eq!(reader.changes(), [expected]);
    let seen = reader.fake.seen();
    let sent = seen.iter().find(|x| x.method == "PUT").expect("a change");
    assert_eq!(sent.url.path(), PATH);
    assert_eq!(sent.url.query(), Some("returnIssue=true"));

    let labels = change(&story, &[("labels", json!(["cards", "shop"]))]);
    reader.save(&labels).await;
    let expected = json!({"update": {"labels": [{"add": "shop"}, {"remove": "web"}]}});
    assert_eq!(reader.changes()[1], expected);
    assert_eq!(reader.field("labels"), json!(["cards", "shop"]));
}

#[tokio::test(start_paused = true)]
async fn every_field_can_be_changed_and_emptied() {
    let (reader, story) = reader(filled()).await;

    let all = [
        ("parent", json!({"key": "PAY-8"})),
        ("priority", json!({"id": "2"})),
        ("assignee", json!({"accountId": "lena-2"})),
        (ESTIMATE, json!(5.5)),
        text("New"),
    ];
    let saved = reader.save(&change(&story, &all)).await;
    assert_eq!(saved.differs, Vec::<String>::new());
    assert_eq!(saved.now["assignee"], json!({"accountId": "lena-2"}));
    assert_eq!(reader.field("customfield_10016"), json!(5.5));
    assert_eq!(reader.texts(), ["New"]);

    let story = reader.jira.open_story(&key(1)).await.expect("a story");
    let none = ["parent", "priority", "assignee", ESTIMATE].map(|id| (id, Value::Null));
    let none = [&none[..], &[text("")], &[("labels", json!([]))]].concat();
    reader.save(&change(&story, &none)).await;
    for id in ["parent", "priority", "assignee", "customfield_10016", TEXT] {
        assert_eq!(reader.field(id), Value::Null, "{id}");
    }
    assert_eq!(reader.field("labels"), json!([]));
    let body = &reader.changes()[1];
    let removal = json!([{"set": {"none": true}}]);
    assert_eq!(body["update"]["parent"], removal);
}

#[tokio::test(start_paused = true)]
async fn a_story_without_a_description_gets_one() {
    let mut data = filled();
    data.set(1, TEXT, Value::Null);
    let (reader, story) = reader(data).await;
    assert_eq!(story.base.text(), "");

    reader
        .save(&change(&story, &[text("## Why\n\nMoney")]))
        .await;
    assert_eq!(reader.field(TEXT)["content"][0]["type"], "heading");
}

#[tokio::test(start_paused = true)]
async fn what_the_edit_screen_lacks_is_locked_with_the_reason() {
    let mut data = filled();
    data.hide("priority");
    let (_, story) = reader(data).await;
    let locked: Vec<&String> = story.locked.keys().collect();
    assert_eq!(locked, ["priority"]);
    assert_eq!(
        story.locked["priority"],
        "This project's edit screen in Jira doesn't have this field."
    );
    // Its value is still there to read.
    let priority = story.fields.iter().find(|x| x.id == "priority");
    let priority = priority.expect("the field");
    assert_eq!(priority.name, "Priority");
    assert_eq!(priority.shown(story.base.get("priority")), "Medium");

    let mut data = filled();
    data.denied.push("EDIT_ISSUES");
    let (_, story) = reader_of(data).await;
    assert_eq!(story.locked.len(), 7);
    let why = "Your Jira account may not edit this story.";
    assert!(story.locked.values().all(|text| text == why));
}

/// The name `reader` is taken in some tests.
async fn reader_of(data: Data) -> (Reader, OpenStory) {
    reader(data).await
}

#[tokio::test(start_paused = true)]
async fn a_sub_task_keeps_its_story() {
    let mut data = filled();
    data.set(1, "issuetype", json!({"name": "Sub-task", "subtask": true}));
    let (_, story) = reader(data).await;
    let why = "This is a sub-task. You can move it to another story in your browser.";
    assert_eq!(story.locked["parent"], why);
}

#[tokio::test(start_paused = true)]
async fn a_description_that_would_be_damaged_locks_only_itself() {
    let mut data = filled();
    let odd = json!({"type": "doc", "version": 1, "content": "One"});
    data.set(1, TEXT, odd);
    let (reader, story) = reader(data).await;
    let locked: Vec<&String> = story.locked.keys().collect();
    assert_eq!(locked, [TEXT]);
    let why = "This text isn't in the format that Jira uses for descriptions. Edit it in your \
               browser.";
    assert_eq!(story.locked[TEXT], why);
    // An empty text would look as if the story had none.
    assert_eq!(
        story.base.text(),
        "(This can only be shown in the browser.)"
    );
    reader
        .save(&change(&story, &[(TITLE, json!("Other"))]))
        .await;
    assert_eq!(reader.field(TITLE), json!("Other"));
}

#[tokio::test(start_paused = true)]
async fn an_estimate_without_a_place_on_the_screen_goes_through_the_board() {
    let mut data = filled();
    data.hide("customfield_10016");
    let (reader, story) = reader(data).await;
    assert!(story.locked.is_empty());

    let both = [(TITLE, json!("Other")), (ESTIMATE, json!(8.0))];
    let saved = reader.save(&change(&story, &both)).await;
    assert_eq!(saved.refused, []);
    assert_eq!(saved.now[ESTIMATE], json!(8.0));
    let changes = reader.changes();
    assert_eq!(changes[0], json!({"fields": {"summary": "Other"}}));
    assert_eq!(changes[1], json!({"value": "8"}));

    // Jira has no way to take it away there.
    let story = reader.jira.open_story(&key(1)).await.expect("a story");
    let none = change(&story, &[(ESTIMATE, Value::Null)]);
    let why = "The board can change this estimate, but not remove it. Do that in your browser.";
    assert_eq!(reader.jira.edit_story(&none).await, refused(why));
}

#[tokio::test(start_paused = true)]
async fn the_rest_is_saved_if_the_board_refuses_the_estimate() {
    let mut data = filled();
    data.hide("customfield_10016");
    let (reader, story) = reader(data).await;
    let path = "/rest/agile/1.0/issue/10001/estimation";
    let no = crate::jira::fake::Reply::error(400, "No.");
    reader.fake.edit(|data| data.once(path, no));

    let both = [(TITLE, json!("Other")), (ESTIMATE, json!(8.0))];
    let saved = reader.save(&change(&story, &both)).await;
    assert_eq!(saved.refused, [(ESTIMATE.into(), "No.".into())]);
    assert_eq!(saved.now[TITLE], "Other");
    assert!(!saved.now.contains_key(ESTIMATE));
}

#[tokio::test(start_paused = true)]
async fn the_kinds_of_the_fields_come_from_jira() {
    let (_, story) = reader(filled()).await;
    let kind = |id: &str| {
        let mut fields = story.fields.iter();
        &fields.find(|x| x.id == id).expect("the field").kind
    };
    assert_eq!(kind("labels"), &FormKind::Labels);
    assert_eq!(kind("parent"), &FormKind::Parent);
    let FormKind::Person(people) = kind("assignee") else {
        panic!("no people");
    };
    let names: Vec<&str> = people.iter().map(|x| &*x.label).collect();
    assert_eq!(names, ["Alex", "Lena"]);
}

#[tokio::test(start_paused = true)]
async fn somebody_who_can_t_be_picked_any_more_still_has_a_name() {
    let mut data = filled();
    let kim = json!({"accountId": "kim-3", "displayName": "Kim"});
    data.set(1, "assignee", kim);
    let (_, story) = reader(data).await;
    let field = story.fields.iter().find(|x| x.id == "assignee");
    let field = field.expect("the field");
    assert_eq!(field.shown(story.base.get("assignee")), "Kim");
}
