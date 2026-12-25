//! Editing a story that Jira has, in the form that new stories have too.

use crossterm::event::KeyCode;
use cruisectl::domain::{
    EditPart, EditStage, ItemRef, JiraAccount, Notice, StoryAnswer, StoryInput, StoryKey,
    StoryPage, StoryRequest, UnsavedEdit,
};
use cruisectl::protocol::ToUi;
use cruisectl::ui::app::Effect;

use super::new_story_support::*;
use super::support::*;

pub const KEY: &str = "PAY-142";
const WHY: &str = "This project's edit screen in Jira doesn't have this field.";
const URL: &str = "https://example.atlassian.net/browse/PAY-142";

pub fn key() -> StoryKey {
    StoryKey(KEY.into())
}

pub fn edit_page(locked: &[&str], is_changed: bool) -> StoryPage {
    let page = page();
    let locked = locked.iter().map(|id| ((*id).to_string(), WHY.to_string()));
    StoryPage {
        input: StoryInput {
            title: "Retry failed webhooks".into(),
            estimate: Some(5.0),
            fields: [("priority".to_string(), serde_json::json!({"id": "low"}))].into(),
            ..page.input
        },
        edit: Some(EditPart {
            key: key(),
            url: URL.into(),
            locked: locked.collect(),
            held_back: Vec::new(),
            is_changed,
            may_arrive: false,
        }),
        ..page
    }
}

/// The account of these forms.
pub fn account() -> JiraAccount {
    JiraAccount {
        site: "example.atlassian.net".into(),
        email: "alex@example.com".into(),
        board: 1,
    }
}

/// The details of the story with its form over them.
pub fn form_of(page: StoryPage) -> Ui {
    let mut data = snapshot();
    data.account = Some(account());
    let mut ui = Ui::showing(data);
    ui.command(":backlog");
    ui.keys(&format!("/{KEY}"));
    ui.key(ENTER);
    let (ask, request) = asked(&ui.keys("e"));
    assert_eq!(request, StoryRequest::Edit { key: key() });
    assert!(ui.shows("Reading PAY-142 from Jira..."), "{}", ui.text());
    answer(&mut ui, ask, StoryAnswer::Page(Box::new(page)));
    ui
}

pub fn edited_form() -> Ui {
    form_of(edit_page(&[], false))
}

pub fn with_edit(stage: EditStage) -> cruisectl::domain::Snapshot {
    let mut data = snapshot();
    let story = data.stories.iter().find(|story| story.key == key());
    data.edits = vec![UnsavedEdit {
        story: story.expect("on the board").id.clone(),
        key: key(),
        title: "Retry".into(),
        stage,
        is_on_disk: true,
    }];
    data
}

/// The engine shows a change before it says that it is saved.
pub fn change_shown(ui: &mut Ui, stage: EditStage) {
    let mut data = with_edit(stage);
    data.account = Some(account());
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
}

#[test]
fn the_form_looks_right_in_every_window() {
    for size in SIZES {
        let mut ui = form_of(edit_page(&["priority"], false));
        ui.size = size;
        let name = format!("edit_story_{}x{}", size.0, size.1);
        insta::assert_snapshot!(name, ui.text());
        ui.key(TAB);
        ui.key(TAB);
        ui.key(TAB);
        let name = format!("edit_story_locked_{}x{}", size.0, size.1);
        insta::assert_snapshot!(name, ui.text());
    }
}

#[test]
fn every_screen_with_stories_can_edit_them() {
    for screen in [":board", ":backlog", ":work"] {
        let mut ui = Ui::demo();
        ui.command(screen);
        let mut effects = Vec::new();
        for _ in 0..30 {
            effects = ui.keys("e");
            if !effects.is_empty() {
                break;
            }
            ui.keys("j");
        }
        let (_, request) = asked(&effects);
        assert!(matches!(request, StoryRequest::Edit { .. }), "{screen}");
    }
    let mut ui = Ui::demo();
    ui.command(":backlog");
    ui.key(ENTER);
    let (_, request) = asked(&ui.keys("e"));
    assert!(matches!(request, StoryRequest::Edit { .. }), "{request:?}");
}

#[test]
fn it_can_be_reached_with_the_mouse_alone() {
    let mut ui = Ui::demo();
    ui.size = (160, 45);
    ui.command(":backlog");
    let (_, request) = asked(&ui.click("e Edit"));
    assert!(matches!(request, StoryRequest::Edit { .. }), "{request:?}");

    let mut ui = Ui::demo();
    ui.size = (160, 45);
    ui.command(":backlog");
    ui.right_click(KEY);
    let (_, request) = asked(&ui.click("Edit"));
    assert_eq!(request, StoryRequest::Edit { key: key() });
}

#[test]
fn a_save_says_which_story_it_is_for() {
    let mut ui = edited_form();
    ui.keys(" soon");
    let StoryRequest::Keep { typing, input, .. } = asked(&tick(&mut ui, 1)).1 else {
        panic!("a save")
    };
    assert_eq!(typing.edits, Some(key()));
    assert_eq!(input.title, "Retry failed webhooks soon");
    assert_eq!(input.fields["priority"]["id"], "low");

    let (ask, request) = asked(&ui.click("Ctrl+s Save"));
    let StoryRequest::Send { typing, .. } = request else {
        panic!("sent")
    };
    assert_eq!(typing.edits, Some(key()));
    answer(&mut ui, ask, StoryAnswer::Done("Saved PAY-142.".into()));
    assert!(ui.shows("Saved PAY-142."), "{}", ui.text());
    assert!(!ui.shows("Ctrl+s"));
}

#[test]
fn a_locked_field_shows_why_and_leads_to_the_browser() {
    let mut ui = form_of(edit_page(&["summary", "description"], false));
    assert!(ui.shows("Retry failed webhooks (locked)"), "{}", ui.text());
    assert!(ui.shows("This project's edit screen"), "{}", ui.text());
    ui.keys("xyz");
    ui.app.on_paste("more");
    assert_eq!(tick(&mut ui, 1), []);

    ui.key(TAB);
    assert!(ui.shows("Enter Browser"), "{}", ui.text());
    let opens =
        |effects: Vec<Effect>| matches!(&effects[..], [Effect::Browse(page)] if page.contains(KEY));
    assert!(opens(ui.key(ENTER)));
    // The first click shows why, and the second one opens the page.
    ui.key(TAB);
    assert_eq!(ui.click("Description"), []);
    assert!(opens(ui.click("Description")));
}

#[test]
fn a_question_shows_both_versions_and_a_yes_sends_it_again() {
    let mut ui = edited_form();
    ui.keys("!");
    let (ask, _) = asked(&ui.ctrl('s'));
    let text = "In Jira now: Theirs\nYours: Mine\nReplace this with yours?";
    answer(&mut ui, ask, StoryAnswer::NeedsConfirmation(text.into()));
    assert!(ui.shows("In Jira now: Theirs"), "{}", ui.text());
    let (_, request) = asked(&ui.keys("y"));
    assert!(
        matches!(
            request,
            StoryRequest::Send {
                confirmed: true,
                ..
            }
        ),
        "{request:?}"
    );

    let mut ui = edited_form();
    ui.keys("!");
    let (ask, _) = asked(&ui.ctrl('s'));
    answer(&mut ui, ask, StoryAnswer::NeedsConfirmation(text.into()));
    assert_eq!(ui.keys("n"), []);
    assert!(ui.shows("Retry failed webhooks!"), "{}", ui.text());
}

#[test]
fn a_change_that_was_replaced_is_shown_and_can_be_put_back() {
    let mut ui = edited_form();
    ui.keys("!");
    let (ask, _) = asked(&ui.ctrl('s'));
    let text = "PAY-142 is saved. But somebody saved this too:\n“Title” by Lena:\nTheirs";
    answer(
        &mut ui,
        ask,
        StoryAnswer::Replaced(Notice::new(text.into())),
    );
    assert!(ui.shows("“Title” by Lena:"), "{}", ui.text());
    let effects = ui.keys("y");
    assert_eq!(effects.len(), 2, "first what was shown: {effects:?}");
    assert_eq!(asked(&effects[1..]).1, StoryRequest::Edit { key: key() });
}

#[test]
fn closing_keeps_a_change_but_drops_a_story_that_was_only_looked_at() {
    let mut ui = edited_form();
    let (_, request) = asked(&ui.key(ESC));
    assert!(matches!(request, StoryRequest::Drop { .. }), "{request:?}");

    let mut ui = edited_form();
    ui.keys("!");
    let (ask, request) = asked(&ui.key(ESC));
    assert!(matches!(request, StoryRequest::Keep { .. }), "{request:?}");
    change_shown(&mut ui, EditStage::Writing);
    kept(&mut ui, ask);
    assert!(
        ui.shows("Kept, but PAY-142 isn't changed in Jira yet"),
        "{}",
        ui.text()
    );

    // Nothing was typed in this window, but there is something from before.
    let mut ui = form_of(edit_page(&[], true));
    change_shown(&mut ui, EditStage::Writing);
    assert_eq!(ui.key(ESC), []);
    assert!(ui.shows("Kept, but PAY-142"), "{}", ui.text());
}

#[test]
fn a_change_goes_only_after_a_yes() {
    let mut ui = edited_form();
    ui.keys("!");
    assert_eq!(ui.click("Throw away"), []);
    assert!(ui.shows("PAY-142 stays as it is in Jira"), "{}", ui.text());
    let (_, request) = asked(&ui.keys("y"));
    assert!(matches!(request, StoryRequest::Drop { .. }), "{request:?}");
}

#[test]
fn a_lost_engine_never_says_that_the_change_failed() {
    let mut ui = edited_form();
    ui.keys("!");
    ui.ctrl('s');
    ui.app.on_message(ToUi::Bye);
    assert!(
        ui.shows("unclear whether the change was saved"),
        "{}",
        ui.text()
    );
    assert!(ui.shows("Retry failed webhooks!"));
}

#[test]
fn an_unsaved_change_is_a_word_on_every_screen() {
    for (stage, word) in [
        (EditStage::Writing, "change not saved"),
        (EditStage::Saving, "saving a change"),
        (EditStage::Unclear, "change unclear"),
    ] {
        let mut ui = Ui::showing(with_edit(stage));
        ui.size = (160, 45);
        for screen in [":board", ":backlog"] {
            ui.command(screen);
            assert!(ui.shows(word), "{screen}: {}", ui.text());
        }
        ui.keys(&format!("/{KEY}"));
        ui.key(ENTER);
        ui.key(ENTER);
        assert!(ui.shows(&format!("{word} · ")), "{}", ui.text());
    }
}

#[test]
fn what_is_no_story_can_t_be_edited() {
    let mut ui = Ui::demo();
    let data = snapshot();
    ui.command(":work");
    let work = cruisectl::domain::work_list(&data);
    let is_pr = |item: &ItemRef| !matches!(item, ItemRef::Story(_));
    assert!(work.needs_you.iter().any(|one| is_pr(&one.item)));
    let mut said = false;
    for _ in 0..30 {
        ui.key(KeyCode::Char('e'));
        said |= ui.shows("Only stories can be edited.");
        ui.key(ESC);
        ui.keys("j");
    }
    assert!(said);
}

#[test]
fn a_text_from_the_editor_stays_after_a_no() {
    let mut page = edit_page(&[], false);
    page.found = Some(cruisectl::domain::FoundText {
        file: uuid::Uuid::from_u128(9),
        field: None,
        text: "From the editor".into(),
    });
    let mut ui = form_of(page);
    assert!(ui.shows("From the editor"), "{}", ui.text());
    ui.keys("n");
    // The engine shows it as a change. A drop would delete it.
    change_shown(&mut ui, EditStage::Writing);
    assert_eq!(ui.key(ESC), []);
    assert!(ui.shows("Kept, but PAY-142"), "{}", ui.text());
}

#[test]
fn the_way_to_edit_is_named_at_80_columns() {
    let mut ui = Ui::demo();
    ui.size = (80, 24);
    ui.command(":backlog");
    ui.keys(&format!("/{KEY}"));
    ui.key(ENTER);
    ui.key(ENTER);
    let hints = super::detail_support::hints(&ui);
    assert!(hints.contains("e Edit"), "{hints}");
    assert!(hints.contains("o Browser"), "{hints}");
    assert!(hints.contains("Type a command"), "{hints}");
}
