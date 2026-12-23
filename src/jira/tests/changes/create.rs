//! New stories.

use std::collections::BTreeMap;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use uuid::Uuid;

use super::*;
use crate::domain::{Choice, FormKind, NewStory, StoryForm};
use crate::jira::fake::create::field;

const CREATE: &str = "/rest/api/3/issue";
const KINDS: &str = "/rest/api/3/issue/createmeta/PAY/issuetypes";

fn story() -> NewStory {
    NewStory {
        project: "PAY".into(),
        kind: "Story".into(),
        title: "Pay by card".into(),
        text: "## Why\n\nCustomers *ask* for it.".into(),
        fields: BTreeMap::new(),
        estimate: None,
        mark: Uuid::from_u128(7),
    }
}

fn long() -> Value {
    json!({"type": "string", "custom": "com.atlassian.jira.plugin.system.customfieldtypes:textarea"})
}

fn select() -> Value {
    json!({"type": "option", "custom": "com.atlassian.jira.plugin.system.customfieldtypes:select"})
}

fn cascading() -> Value {
    json!({"type": "option-with-child"})
}

async fn wanting(fields: Vec<Value>) -> Reader {
    let mut data = Data::scrum();
    for field in fields {
        data.want(field);
    }
    Reader::once(data).await.0
}

impl Reader {
    async fn story_form(&self) -> StoryForm {
        let form = self.jira.form(None, None).await;
        form.expect("a form")
    }

    fn creations(&self) -> usize {
        let seen = self.fake.seen().into_iter();
        let is_it = |x: &Seen| x.method == "POST" && x.url.path() == CREATE;
        seen.filter(is_it).count()
    }

    fn now(&self) -> Timestamp {
        self.fake.edit(|data| data.clock.now())
    }
}

#[tokio::test(start_paused = true)]
async fn the_form_names_the_work_types_and_only_what_has_to_be_filled_in() {
    let mut with_default = field("customfield_3", "Risk", true, &select());
    with_default["hasDefaultValue"] = json!(true);
    let mut team = field("customfield_1", "Team", true, &select());
    team["allowedValues"] = json!([
        {"id": "1", "value": "Cards"}, {"id": "2", "value": "Old", "disabled": true},
    ]);
    let optional = field("customfield_2", "Notes", false, &long());
    let reader = wanting(vec![team, optional, with_default]).await;

    let form = reader.story_form().await;

    assert_eq!((&*form.project, &*form.kind), ("PAY", "Story"));
    assert_eq!(form.kinds, ["Bug", "Story"]);
    assert_eq!(form.cannot, [] as [&str; 0]);
    assert!(form.has_estimate);
    let names: Vec<_> = form
        .fields
        .iter()
        .map(|x| (&*x.name, x.is_required))
        .collect();
    assert_eq!(
        names,
        [("Labels", false), ("Parent", false), ("Team", true)]
    );
    let cards = Choice {
        via: "1".into(),
        label: "Cards".into(),
    };
    assert_eq!(form.fields[2].kind, FormKind::One(vec![cards]));

    let bug = reader.jira.form(Some("PAY"), Some("Bug")).await;
    assert_eq!(bug.expect("a form").kind, "Bug");
}

#[tokio::test(start_paused = true)]
async fn an_unsupported_required_field_is_named_first() {
    let odd = field("customfield_9", "Region", true, &cascading());
    let reader = wanting(vec![odd]).await;

    let form = reader.story_form().await;
    let result = reader.jira.create(&story()).await;

    let text = "Jira wants Region for a Story, which cruisectl can't fill in. \
                Create it in your browser instead.";
    assert_eq!(form.cannot, ["Region"]);
    assert_eq!(form.refusal().as_deref(), Some(text));
    assert_eq!(result, refused(text));
    assert_eq!(reader.creations(), 0);
}

#[tokio::test(start_paused = true)]
async fn jiras_own_text_for_a_description_becomes_markdown() {
    let reader = wanting(Vec::new()).await;
    reader.fake.edit(|data| {
        let fields = data.forms.fields.get_mut("10001").expect("the form");
        let is_it = |x: &&mut Value| x["fieldId"] == "description";
        let description = fields.iter_mut().find(is_it).expect("a description");
        description["hasDefaultValue"] = json!(true);
        description["defaultValue"] = crate::jira::adf::from_markdown("## Goal\n\nWhat for?");
    });

    let text = reader.story_form().await.text;

    assert_eq!(text.as_deref().map(str::trim), Some("## Goal\n\nWhat for?"));
}

#[tokio::test(start_paused = true)]
async fn a_story_is_created_with_its_mark_and_can_be_found_by_it() {
    let reader = wanting(vec![field("customfield_2", "Notes", true, &long())]).await;
    let mut story = story();
    story.fields.insert("customfield_2".into(), json!("One"));
    story.fields.insert("labels".into(), json!(["cards"]));
    let since = reader.now();

    let created = reader.jira.create(&story).await.expect("created");

    assert_eq!((&*created.id.0, &*created.key.0), ("10005", "PAY-5"));
    assert_eq!(created.left_out, [] as [&str; 0]);
    let [body] = &reader.changes()[..] else {
        panic!("one request")
    };
    let fields = &body["fields"];
    assert_eq!(fields["project"], json!({"key": "PAY"}));
    assert_eq!(fields["issuetype"], json!({"id": "10001"}));
    assert_eq!(fields["summary"], "Pay by card");
    assert_eq!(
        fields["description"],
        crate::jira::adf::from_markdown(&story.text)
    );
    assert_eq!(fields["customfield_2"]["type"], "doc");
    assert_eq!(fields["labels"], json!(["cards"]));
    let mark = json!([{"key": "cruisectl.draft", "value": {"id": story.mark}}]);
    assert_eq!(body["properties"], mark);

    let marks = [Uuid::from_u128(1), story.mark];
    let found = reader.jira.find_created("PAY", &marks, since).await;
    assert_eq!(found, Ok(Some((story.mark, created))));
    let other = reader.jira.find_created("PAY", &marks[..1], since).await;
    assert_eq!(other, Ok(None));
}

#[tokio::test(start_paused = true)]
async fn the_search_goes_back_to_the_first_try_and_reads_all_pages() {
    let reader = wanting(Vec::new()).await;
    for number in [7, 10, 11, 12] {
        let mark = Uuid::from_u128(number);
        let story = NewStory { mark, ..story() };
        reader.jira.create(&story).await.expect("created");
    }
    reader.fake.edit(|data| {
        data.page = 1;
        data.clock.sleep(Duration::from_secs(3 * 60 * 60));
    });
    // The query is relative, since only Jira knows its time zone.
    let hours_ago = |hours| Timestamp::now() - SignedDuration::from_hours(hours);
    let find = async |since| {
        reader
            .jira
            .find_created("PAY", &[story().mark], since)
            .await
    };

    let found = find(hours_ago(3)).await.expect("an answer");

    assert_eq!(found.expect("a story").1.key, key(5));
    assert_eq!(find(hours_ago(1)).await, Ok(None));
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_is_unknown_and_nothing_is_sent_again() {
    for loss in [Loss::BeforeIt, Loss::AfterIt] {
        let reader = wanting(Vec::new()).await;
        reader.fake.edit(|data| data.writes.loss = Some(loss));

        let result = reader.jira.create(&story()).await;

        assert!(matches!(result, Err(PortError::NoAnswer(_))), "{result:?}");
        assert_eq!(reader.creations(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_without_a_key_is_unknown() {
    let reader = wanting(Vec::new()).await;
    let odd = Reply::json(201, &json!({"self": "x"}));
    reader.fake.edit(|data| data.once(CREATE, odd));

    let result = reader.jira.create(&story()).await;

    assert!(matches!(result, Err(PortError::Other(_))), "{result:?}");
}

#[tokio::test(start_paused = true)]
async fn what_the_work_type_lacks_stays_behind_but_never_the_text() {
    let reader = wanting(Vec::new()).await;
    let without = |data: &mut Data, id: &str| {
        let fields = data.forms.fields.get_mut("10001").expect("the form");
        fields.retain(|x| x["fieldId"] != id);
    };
    reader.fake.edit(|data| without(data, "labels"));
    let mut story = story();
    story.fields.insert("labels".into(), json!(["cards"]));

    let created = reader.jira.create(&story).await.expect("created");
    assert_eq!(created.left_out, ["labels"]);

    reader.fake.edit(|data| without(data, "description"));
    let result = reader.jira.create(&story).await;
    let text = "A Story has no description in Jira, so its text can't be saved there. \
                Pick another work type, or remove the text.";
    assert_eq!(result, refused(text));
    assert_eq!(reader.creations(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_required_field_without_a_value_stops_the_story() {
    let reader = wanting(vec![field(
        "customfield_1",
        "Points",
        true,
        &json!({"type": "number"}),
    )])
    .await;

    let result = reader.jira.create(&story()).await;

    assert_eq!(
        result,
        refused("Jira wants Points for a Story. Fill it in first.")
    );
    assert_eq!(reader.creations(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_required_reporter_is_the_user_and_other_people_can_be_chosen() {
    let person = json!({"type": "user"});
    let reader = wanting(vec![
        field("reporter", "Reporter", true, &person),
        field("customfield_8", "Tester", true, &person),
    ])
    .await;
    let people = json!([
        {"accountId": "lena-2", "displayName": "Lena", "active": true, "accountType": "atlassian"},
        {"accountId": "bot-1", "displayName": "Bot", "active": true, "accountType": "app"},
    ]);
    let path = "/rest/api/3/user/assignable/search";
    reader.fake.on(
        "GET",
        crate::jira::fake::SITE,
        path,
        Reply::json(200, &people),
    );

    let form = reader.story_form().await;
    let tester = form.fields.last().expect("a field");
    assert_eq!(form.fields.iter().filter(|x| x.is_required).count(), 1);
    assert_eq!(tester.options().expect("people").len(), 1);
    let mut story = story();
    let lena = tester.value("lena-2").expect("a value").expect("a value");
    story.fields.insert("customfield_8".into(), lena);

    reader.jira.create(&story).await.expect("created");

    let fields = &reader.changes()[0]["fields"];
    assert_eq!(fields["reporter"], json!({"accountId": "alex-1"}));
    assert_eq!(fields["customfield_8"], json!({"accountId": "lena-2"}));
}

#[tokio::test(start_paused = true)]
async fn nobody_creates_where_jira_offers_no_work_types() {
    let reader = wanting(Vec::new()).await;
    reader.fake.edit(|data| data.forms.kinds.clear());

    let form = reader.jira.form(None, None).await;

    let text = "Jira offers no work types in PAY. Your account may not create stories there. \
                Ask a Jira administrator.";
    assert_eq!(form, refused(text));
}

#[tokio::test(start_paused = true)]
async fn an_unknown_work_type_is_refused() {
    let reader = wanting(Vec::new()).await;
    let gone = NewStory {
        kind: "Idea".into(),
        ..story()
    };

    let result = reader.jira.create(&gone).await;

    let text = "PAY has no work type Idea any more. Pick another one.";
    assert_eq!(result, refused(text));
}

#[tokio::test(start_paused = true)]
async fn a_new_story_gets_its_estimate_and_its_sprint() {
    let reader = wanting(Vec::new()).await;
    let created = reader.jira.create(&story()).await.expect("created");
    // The board learns of it a moment later.
    let early = reader.jira.estimate(&created.id, 2.5).await;
    let text = "Issue 'PAY-5' does not exist on the board 'PAY board'";
    assert_eq!(early, Err(PortError::NotYet(text.into())));
    let change = to_sprint([5], None, Some(2));
    let early = reader.jira.set_sprint(&change).await.expect("an answer");
    assert_eq!(early[0].why, text);
    tokio::time::sleep(Duration::from_secs(2)).await;

    assert_eq!(reader.jira.estimate(&created.id, 5.0).await, Ok(()));
    assert_eq!(reader.jira.set_sprint(&change).await, Ok(vec![]));

    assert_eq!(reader.changes()[1], json!({"value": "2.5"}));
    assert_eq!(reader.changes()[3], json!({"value": "5"}));
    assert_eq!(reader.really(Some(2)), ["PAY-3", "PAY-5"]);
}

/// The clock of the timer stands still while the computer sleeps.
#[tokio::test(start_paused = true)]
async fn a_story_that_waited_too_long_is_not_sent() {
    let reader = wanting(Vec::new()).await;
    reader.fake.edit(|data| {
        let kinds = Reply::json(200, &json!({"issueTypes": data.forms.kinds}));
        data.once(KINDS, kinds.after(Duration::from_millis(50)));
    });
    let sleep = async {
        tokio::time::sleep(Duration::from_millis(10)).await;
        reader.clock.sleep(Duration::from_secs(300));
    };

    let story = story();
    let (result, ()) = tokio::join!(reader.jira.create(&story), sleep);

    assert!(matches!(result, Err(PortError::NotSent(_))), "{result:?}");
    assert_eq!(reader.creations(), 0);
}

/// The board says which field that is.
#[tokio::test(start_paused = true)]
async fn the_estimate_goes_with_the_story_if_the_form_has_its_field() {
    let points = |id| {
        field(
            id,
            "Story point estimate",
            false,
            &json!({"type": "number"}),
        )
    };
    let estimated = NewStory {
        estimate: Some(2.5),
        ..story()
    };
    let reader = wanting(vec![points("customfield_10016"), points("customfield_7")]).await;

    let created = reader.jira.create(&estimated).await.expect("created");

    assert!(created.has_estimate);
    let sent = &reader.changes()[0]["fields"];
    assert_eq!(sent["customfield_10016"], json!(2.5));
    assert_eq!(sent.get("customfield_7"), None);

    // Another field with that name is no reason to guess.
    let reader = wanting(vec![points("customfield_7")]).await;
    let created = reader.jira.create(&estimated).await.expect("created");
    assert!(!created.has_estimate);
    assert_eq!(reader.changes()[0]["fields"].get("customfield_7"), None);
}
