use serde_json::json;

use super::super::template::Sources;
use super::*;

fn draft(text: &str) -> Draft {
    let sources = Sources {
        jira: Some(text),
        ..Sources::default()
    };
    let (template, _) = Template::load("Story", &sources);
    Draft::new("PAY", "Story", &template)
}

#[test]
fn a_draft_starts_with_the_template() {
    let template = Template {
        title_prefix: "[Billing] ".into(),
        labels: vec!["api".into()],
        epic: Some(crate::domain::StoryKey("PAY-7".into())),
        ..draft_template()
    };

    let draft = Draft::new("PAY", "Story", &template);

    assert_eq!((&*draft.project, &*draft.kind), ("PAY", "Story"));
    assert_eq!(draft.title, "[Billing] ");
    assert_eq!(draft.text, "## Who\n");
    assert_eq!(draft.sections, template.sections);
    assert_eq!(draft.fields["labels"], json!(["api"]));
    assert_eq!(draft.fields["parent"], json!({"key": "PAY-7"}));
    assert_eq!(draft.stage, DraftStage::Writing);
}

fn draft_template() -> Template {
    let sources = Sources {
        jira: Some("## Who\n"),
        ..Sources::default()
    };
    Template::load("Story", &sources).0
}

#[test]
fn fields_without_a_value_are_left_out() {
    assert!(draft("a").fields.is_empty());
}

#[test]
fn every_draft_has_its_own_id_and_mark() {
    let (a, b) = (draft("a"), draft("a"));

    assert!(a.id != b.id && a.mark != b.mark && a.id != a.mark);
}

#[test]
fn hints_are_never_sent() {
    let draft = draft("## Who\n<!-- a person -->\nA buyer <!-- or two -->\n<!-- open\n## Why");

    let [problem] = draft.problems().try_into().expect("one problem");
    assert_eq!((problem.line, problem.must_change), (4, false));
    assert_eq!(draft.text_to_send(), Err(problem));
    assert!(!draft.can_be_sent());
    let confirmed = draft.confirmed();
    assert!(confirmed.can_be_sent());
    assert_eq!(
        confirmed.text_to_send().expect("ready"),
        "## Who\n\nA buyer\n"
    );
    // It counts for this text only.
    let text = format!("{} and more", draft.text);
    assert!(!Draft { text, ..confirmed }.can_be_sent());
    assert!(draft.text.contains("a person"), "they are shown");
}

#[test]
fn empty_sections_are_those_of_the_template() {
    let started = draft("## Who\n<!-- a person -->\n## Why\n- [ ]\n");
    assert_eq!(started.empty_sections(), ["Who", "Why"]);

    let text = started.text.replace("a person -->", "-->\nA buyer");
    let written = Draft { text, ..started };

    assert_eq!(written.empty_sections(), ["Why"]);
}

#[test]
fn a_draft_with_an_unknown_result_cannot_be_sent() {
    for (stage, can) in [
        (DraftStage::Writing, true),
        (DraftStage::Sent, false),
        (DraftStage::Refused("no".into()), true),
        (DraftStage::Missing, true),
    ] {
        let draft = Draft {
            stage,
            ..draft("a")
        };
        assert_eq!(draft.can_be_sent(), can, "{:?}", draft.stage);
    }
}

#[test]
fn what_was_typed_during_a_save_stays() {
    let draft = draft("a");
    let saved = Saved {
        id: Uuid::new_v4(),
        mark: Uuid::new_v4(),
        revision: Uuid::new_v4(),
        stage: DraftStage::Writing,
        tries: Vec::new(),
        content: draft.content(),
        first_sent: false,
        copied: Some(CopyReason::Removed),
    };
    let typed = Draft {
        text: "ab".into(),
        ..draft
    };

    let after = typed.after(&saved);

    assert_eq!((after.id, after.mark), (saved.id, saved.mark));
    assert!(!after.is_unchanged());
    assert_eq!(after.last.expect("a save").revision, saved.revision);
    assert_eq!((&*after.text, after.stage), ("ab", DraftStage::Writing));
}

#[test]
fn a_text_that_cannot_be_read_for_sure_is_not_sent() {
    let nested = ["<!".repeat(20), "<!-- a -->".into(), "-- b -->".repeat(20)].concat();
    let draft = Draft {
        text: nested,
        ..draft("a")
    };

    let problem = draft.text_to_send().expect_err("is not ready");

    assert_eq!(draft.problems(), [problem]);
    assert!(draft.problems()[0].must_change);
    assert!(!draft.confirmed().can_be_sent());
}
