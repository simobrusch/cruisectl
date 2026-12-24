//! Texts of the user and of others that the UI must not lose while a story is
//! edited.

use crossterm::event::KeyCode;
use cruisectl::domain::{
    EditStage, FoundText, IssueId, Notice, Snapshot, StoryAnswer, StoryKey, StoryPage,
    StoryRequest, UnsavedEdit, quoted,
};
use cruisectl::protocol::{ActionOutcome, ToEngine, ToUi};
use cruisectl::ui::app::Effect;
use uuid::Uuid;

use super::edit_story::{KEY, edit_page, edited_form, form_of, key, with_edit};
use super::new_story_support::*;
use super::support::*;

const GONE: &str = "OPS-5";

fn held() -> StoryPage {
    let mut page = edit_page(&["description"], true);
    page.input.text = "My long text".into();
    page.edit.as_mut().expect("an edit").held_back = vec!["description".into()];
    page
}

fn found(text: &str) -> FoundText {
    FoundText {
        file: Uuid::from_u128(9),
        field: None,
        text: text.into(),
    }
}

#[test]
fn a_locked_text_of_the_user_opens_in_the_editor() {
    let mut ui = form_of(held());
    ui.key(KeyCode::Tab);
    assert!(!ui.shows("Enter Browser"), "{}", ui.text());
    let effects = ui.key(KeyCode::Enter);
    let [Effect::Edit(edited)] = &effects[..] else {
        panic!("the editor, not {effects:?}")
    };
    assert_eq!(edited.input.text, "My long text");
    // Closing keeps it.
    let mut ui = form_of(held());
    assert_eq!(ui.key(KeyCode::Esc), []);
}

#[test]
fn a_text_from_the_editor_is_offered_for_a_locked_description() {
    let mut page = edit_page(&["description"], false);
    page.found = Some(found("From the editor"));
    let mut ui = form_of(page);
    assert!(ui.shows("│ From the editor"), "{}", ui.text());
    ui.keys("y");
    let StoryRequest::Keep { input, .. } = asked(&tick(&mut ui, 1)).1 else {
        panic!("a save")
    };
    assert_eq!(input.text, "From the editor");
}

#[test]
fn what_jira_did_not_take_goes_on_in_the_form() {
    let mut ui = edited_form();
    ui.keys("!");
    let (ask, _) = asked(&ui.ctrl('s'));
    let mut page = edit_page(&[], true);
    page.input.title = "Merged with Lena".into();
    page.notes = vec!["Not saved: Estimate. Not on this board.".into()];
    let replaced = Some(Notice::new(format!("Title by Lena:\n{}", quoted("Theirs"))));
    let answer_ = StoryAnswer::Partly {
        page: Box::new(page),
        replaced,
    };
    answer(&mut ui, ask, answer_.clone());
    assert!(ui.shows("│ Theirs"), "{}", ui.text());
    assert_eq!(ui.keys("y"), []);
    assert!(ui.shows("Merged with Lena"), "{}", ui.text());
    assert!(ui.shows("Not saved: Estimate."), "{}", ui.text());

    // The user closed the form meanwhile.
    let mut ui = edited_form();
    ui.keys("!");
    let (ask, _) = asked(&ui.ctrl('s'));
    ui.key(KeyCode::Esc);
    answer(&mut ui, ask, answer_);
    assert!(ui.shows("│ Theirs"), "{}", ui.text());
    let (_, request) = asked(&ui.keys("y"));
    assert_eq!(request, StoryRequest::Edit { key: key() });
}

#[test]
fn an_undo_shows_what_it_replaced() {
    let mut ui = Ui::demo();
    ui.command(":backlog");
    let effects = ui.keys("u");
    let [Effect::Send(ToEngine::Act { id, .. })] = effects[..] else {
        panic!("an undo, not {effects:?}")
    };
    let text = format!("Title by Lena:\n{}", quoted("Theirs"));
    let replaced = ActionOutcome::Replaced {
        key: key(),
        notice: Notice::new(text),
    };
    ui.app.on_message(outcome(id, replaced));
    assert!(ui.shows("│ Theirs"), "{}", ui.text());
    let (_, request) = asked(&ui.keys("y"));
    assert_eq!(request, StoryRequest::Edit { key: key() });
}

/// The engine keeps such a text until a window has shown it.
#[test]
fn a_window_says_what_it_has_shown() {
    let notice = Notice::new(quoted("Theirs"));
    let shown = StoryRequest::Shown { notice: notice.id };
    let partly = StoryAnswer::Partly {
        page: Box::new(edit_page(&[], true)),
        replaced: Some(notice.clone()),
    };
    for is_closed in [false, true] {
        for answer_ in [partly.clone(), StoryAnswer::Replaced(notice.clone())] {
            let mut ui = edited_form();
            ui.keys("!");
            let (ask, _) = asked(&ui.ctrl('s'));
            if is_closed {
                ui.key(KeyCode::Esc);
            }
            answer(&mut ui, ask, answer_);
            // What was typed may need a save too.
            assert_eq!(asked(&tick(&mut ui, 0)[..1]).1, shown);
            assert_eq!(tick(&mut ui, 0), []);
        }
    }

    // It says so later if the engine is gone.
    let mut ui = Ui::demo();
    let effects = ui.keys("u");
    let [Effect::Send(ToEngine::Act { id, .. })] = effects[..] else {
        panic!("an undo, not {effects:?}")
    };
    let replaced = ActionOutcome::Replaced { key: key(), notice };
    ui.app.on_message(outcome(id, replaced));
    ui.app.on_disconnect();
    assert_eq!(tick(&mut ui, 0), []);
    ui.app.on_message(ToUi::Welcome {
        protocol: cruisectl::protocol::PROTOCOL,
        version: env!("CARGO_PKG_VERSION").into(),
        busy: 0,
    });
    assert_eq!(asked(&tick(&mut ui, 0)).1, shown);
}

/// Each row of the box, also those of a line that doesn't fit.
#[test]
fn a_long_line_of_others_has_the_bar_on_each_row() {
    let mut ui = edited_form();
    ui.keys("!");
    let (ask, _) = asked(&ui.ctrl('s'));
    let theirs = format!(
        "{} Replace this? With no, nothing happens.",
        "word ".repeat(12)
    );
    let text = format!("In Jira now:\n{}\nReplace it?", quoted(&theirs));
    answer(&mut ui, ask, StoryAnswer::NeedsConfirmation(text));
    let shown = ui.text();
    let rows: Vec<&str> = shown
        .lines()
        .filter(|x| x.contains("nothing") || x.contains("word"))
        .collect();
    assert!(rows.len() > 1, "{shown}");
    assert!(rows.iter().all(|row| row.contains("│ │ ")), "{shown}");
}

fn off_the_board() -> Snapshot {
    let mut data = with_edit(EditStage::Writing);
    data.edits = vec![UnsavedEdit {
        story: IssueId("99".into()),
        key: StoryKey(GONE.into()),
        title: "Moved away".into(),
        stage: EditStage::Writing,
    }];
    data
}

#[test]
fn a_change_without_a_card_stands_in_the_backlog() {
    for key in ["e", "\n"] {
        let mut ui = Ui::showing(off_the_board());
        ui.size = (160, 45);
        ui.command(":backlog");
        assert!(ui.shows("[change not saved] Moved away"), "{}", ui.text());
        assert!(ui.shows(GONE), "{}", ui.text());
        ui.keys(&format!("/{GONE}"));
        ui.key(KeyCode::Enter);
        let effects = if key == "e" {
            ui.keys("e")
        } else {
            ui.key(KeyCode::Enter)
        };
        let (_, request) = asked(&effects);
        let wanted = StoryRequest::Edit {
            key: StoryKey(GONE.into()),
        };
        assert_eq!(request, wanted);
    }
    let mut ui = Ui::showing(off_the_board());
    ui.command(":board");
    assert!(!ui.shows("Moved away"), "{}", ui.text());
}

#[test]
fn a_mark_follows_the_story_and_not_its_key() {
    let mut data = with_edit(EditStage::Replaced);
    data.edits[0].key = StoryKey(GONE.into());
    let mut ui = Ui::showing(data);
    ui.size = (160, 45);
    ui.command(":backlog");
    ui.keys(&format!("/{KEY}"));
    assert!(ui.shows("[replaced a text]"), "{}", ui.text());
}

#[test]
fn closing_an_unclear_change_claims_nothing() {
    let mut ui = form_of(edit_page(&[], true));
    ui.app
        .on_message(ToUi::Snapshot(Box::new(with_edit(EditStage::Unclear))));
    ui.key(KeyCode::Esc);
    assert!(
        ui.shows("It's unclear whether PAY-142 was changed"),
        "{}",
        ui.text()
    );
}
