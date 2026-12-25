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

use super::edit_story::{KEY, account, edit_page, edited_form, form_of, key, with_edit};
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
    assert_eq!(typed(&ui.key(KeyCode::Esc)), held().input);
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
    page.notes = vec!["Not saved: “Estimate”. Not on this board.".into()];
    let replaced = Some(Notice::new(format!(
        "“Title” by Lena:\n{}",
        quoted("Theirs")
    )));
    let answer_ = StoryAnswer::Partly {
        page: Box::new(page),
        replaced,
    };
    answer(&mut ui, ask, answer_.clone());
    assert!(ui.shows("│ Theirs"), "{}", ui.text());
    assert!(matches!(asked(&ui.keys("y")).1, StoryRequest::Shown { .. }));
    assert!(ui.shows("Merged with Lena"), "{}", ui.text());
    assert!(ui.shows("Not saved: “Estimate”."), "{}", ui.text());

    // The user closed the form meanwhile.
    let mut ui = edited_form();
    ui.keys("!");
    let (ask, _) = asked(&ui.ctrl('s'));
    ui.key(KeyCode::Esc);
    answer(&mut ui, ask, answer_);
    assert!(ui.shows("│ Theirs"), "{}", ui.text());
    let effects = ui.keys("y");
    assert_eq!(effects.len(), 2, "first what was shown: {effects:?}");
    assert_eq!(asked(&effects[1..]).1, StoryRequest::Edit { key: key() });
}

#[test]
fn an_undo_shows_what_it_replaced() {
    let mut ui = Ui::demo();
    ui.command(":backlog");
    ui.app.on_message(can_undo(0, "the edit of PAY-142"));
    let effects = ui.keys("u");
    let [Effect::Send(ToEngine::Act { id, .. })] = effects[..] else {
        panic!("an undo, not {effects:?}")
    };
    let text = format!("“Title” by Lena:\n{}", quoted("Theirs"));
    let replaced = ActionOutcome::Replaced {
        key: key(),
        notice: Notice::new(text),
    };
    ui.app.on_message(outcome(id, replaced));
    assert!(ui.shows("│ Theirs"), "{}", ui.text());
    let effects = ui.keys("y");
    assert_eq!(effects.len(), 2, "first what was shown: {effects:?}");
    assert_eq!(asked(&effects[1..]).1, StoryRequest::Edit { key: key() });
}

fn is_shown(effects: &[Effect], notice: &Notice) -> bool {
    let shown = StoryRequest::Shown { notice: notice.id };
    let requests = effects.iter().filter_map(|effect| match effect {
        Effect::Send(ToEngine::NewStory { request, .. }) => Some(&**request),
        _ => None,
    });
    requests.filter(|request| **request == shown).count() == 1
}

/// Three ways to a window: the form goes on, it is over, or it was an undo.
fn told(notice: &Notice) -> Vec<Ui> {
    let partly = StoryAnswer::Partly {
        page: Box::new(edit_page(&[], true)),
        replaced: Some(notice.clone()),
    };
    let answers = [partly, StoryAnswer::Replaced(notice.clone())];
    let mut all: Vec<Ui> = answers
        .into_iter()
        .map(|answer_| {
            let mut ui = edited_form();
            ui.keys("!");
            let (ask, _) = asked(&ui.ctrl('s'));
            answer(&mut ui, ask, answer_);
            ui
        })
        .collect();
    let mut ui = Ui::demo();
    ui.app.on_message(can_undo(0, "the edit of PAY-142"));
    let effects = ui.keys("u");
    let [Effect::Send(ToEngine::Act { id, .. })] = effects[..] else {
        panic!("an undo, not {effects:?}")
    };
    let notice = notice.clone();
    let replaced = ActionOutcome::Replaced { key: key(), notice };
    ui.app.on_message(outcome(id, replaced));
    all.push(ui);
    all
}

/// The engine keeps such a text until the user has closed the question with it.
#[test]
fn a_window_says_what_it_has_shown() {
    let notice = Notice::new(quoted("Theirs"));
    for close in ["y", "n"] {
        for mut ui in told(&notice) {
            assert!(!is_shown(&tick(&mut ui, 0), &notice), "too early");
            assert!(ui.shows("│ Theirs"), "{}", ui.text());
            assert!(!is_shown(&tick(&mut ui, 1), &notice), "too early");
            assert!(is_shown(&ui.keys(close), &notice), "after {close}");
            assert!(!is_shown(&tick(&mut ui, 2), &notice), "twice");
        }
    }
}

/// The engine stops during a save: its answer and its end come close together.
#[test]
fn what_was_never_on_the_screen_isnt_confirmed() {
    let notice = Notice::new(quoted("Theirs"));
    for was_drawn in [false, true] {
        for mut ui in told(&notice) {
            if was_drawn {
                assert!(ui.shows("│ Theirs"), "{}", ui.text());
            }
            ui.app.on_message(ToUi::Bye);
            ui.app.on_disconnect();
            assert!(!is_shown(&tick(&mut ui, 0), &notice));
            ui.app.on_message(same_version());
            ui.app.on_message(ToUi::Snapshot(Box::new(snapshot())));
            assert!(!ui.shows("│ Theirs"), "{}", ui.text());
            assert!(!is_shown(&tick(&mut ui, 1), &notice), "nobody read it");
        }
    }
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
        is_on_disk: true,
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
    let mut data = with_edit(EditStage::Unclear);
    data.account = Some(account());
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    let (ask, _) = asked(&ui.key(KeyCode::Esc));
    kept(&mut ui, ask);
    assert!(
        ui.shows("It's unclear whether PAY-142 was changed"),
        "{}",
        ui.text()
    );
}
