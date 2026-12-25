//! Writing a new story.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use cruisectl::domain::{JiraAccount, Sprint, StoryAnswer, StoryInput, StoryRequest, UnsavedStage};
use cruisectl::protocol::{ToEngine, ToUi};
use cruisectl::ui::app::Effect;
use cruisectl::ui::editor::Edited;
use jiff::SignedDuration;
use uuid::Uuid;

use super::new_story_support::*;
use super::support::*;

/// Fills in what is required.
fn filled() -> Ui {
    let mut ui = form();
    ui.keys("Pay by card");
    for _ in 0..3 {
        ui.key(TAB);
    }
    ui.key(TAB);
    assert!(ui.shows("Enter Choose"), "{}", ui.text());
    ui.key(ENTER);
    ui.keys("1");
    ui
}

#[test]
fn the_form_looks_right_in_every_window() {
    for size in SIZES {
        let mut ui = form();
        ui.size = size;
        ui.keys("Pay by invoice today");
        insta::assert_snapshot!(format!("new_story_{}x{}", size.0, size.1), ui.text());
        ui.key(TAB);
        ui.key(TAB);
        ui.key(TAB);
        ui.key(ENTER);
        let name = format!("new_story_choice_{}x{}", size.0, size.1);
        insta::assert_snapshot!(name, ui.text());
    }
}

#[test]
fn similar_titles_are_shown() {
    let mut ui = form();
    let known = snapshot().stories[0].clone();
    assert!(!ui.shows("Similar"), "{}", ui.text());

    ui.keys(&known.title.to_lowercase());

    let similar = format!("│ Similar: {} {}", known.key, known.title);
    assert!(ui.shows(&similar), "{similar} isn't in\n{}", ui.text());
    // It only informs.
    assert_eq!(typed(&tick(&mut ui, 1)).title, known.title.to_lowercase());
}

/// A title of a colleague can't pass for a hint of ours.
#[test]
fn each_row_of_a_similar_title_has_a_bar() {
    let title = format!("{}Your story is saved.", "Pay ".repeat(30));
    let mut data = snapshot();
    data.stories[0].title.clone_from(&title);
    let mut ui = form();
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    ui.keys(&"Pay ".repeat(30));
    ui.keys("Your story is saved");
    let shown = ui.text();
    let rows: Vec<&str> = shown.lines().filter(|x| x.contains("Pay Pay")).collect();
    let rows: Vec<&&str> = rows.iter().filter(|x| !x.contains("Title")).collect();
    assert!(rows.len() > 1, "{shown}");
    assert!(rows.iter().all(|row| row.contains("│ │ ")), "{shown}");
}

#[test]
fn what_is_typed_is_saved_step_by_step() {
    let mut ui = form();
    assert_eq!(tick(&mut ui, 0), []);
    ui.keys("P");
    let first = tick(&mut ui, 1);
    assert_eq!(typed(&first).title, "P");
    ui.keys("ay");
    // The last one is still on its way.
    assert_eq!(tick(&mut ui, 2), []);

    let remarks = vec!["Still empty: Why.".to_string()];
    let new = Uuid::from_u128(8);
    answer(
        &mut ui,
        asked(&first).0,
        StoryAnswer::Kept {
            id: new,
            remarks,
            moved: None,
        },
    );

    assert!(ui.shows("Still empty: Why."));
    match asked(&tick(&mut ui, 3)).1 {
        StoryRequest::Keep { id, input, .. } => assert_eq!((id, &*input.title), (new, "Pay")),
        other => panic!("a save, not {other:?}"),
    }
    assert_eq!(tick(&mut ui, 4), []);
}

#[test]
fn the_form_sends_all_that_was_filled_in() {
    let mut ui = filled();
    let (_, request) = asked(&ui.ctrl('s'));

    let StoryRequest::Send {
        id,
        input,
        agreed,
        confirmed,
        ..
    } = request
    else {
        panic!("a story")
    };
    assert_eq!((id, agreed, confirmed), (ID, false, false));
    assert_eq!((&*input.title, &*input.text), ("Pay by card", TEXT));
    assert_eq!(input.fields["priority"]["id"], "high");
    // Until the engine answers, nothing changes.
    assert_eq!(ui.keys("xyz"), []);
    show(&mut ui, &[(7, None, UnsavedStage::Saving)]);
    assert!(!ui.shows("Ctrl+s Create"), "{}", ui.text());
    ui.keys("G");
    assert!(ui.shows("not saved …"), "{}", ui.text());
}

#[test]
fn questions_come_before_the_story_goes() {
    let mut ui = filled();
    let (ask, _) = asked(&ui.ctrl('s'));
    let problems = vec!["Still empty: Why.".to_string()];
    answer(&mut ui, ask, StoryAnswer::NeedsAgreement(problems));
    assert!(ui.shows("Create the story anyway?"));
    let (ask, request) = asked(&ui.keys("y"));
    let is_agreed = |request| match request {
        StoryRequest::Send {
            agreed, confirmed, ..
        } => (agreed, confirmed),
        other => panic!("a story, not {other:?}"),
    };
    assert_eq!(is_agreed(request), (true, false));

    let question = "Create this story in Sprint 42? The whole team sees this.";
    answer(
        &mut ui,
        ask,
        StoryAnswer::NeedsConfirmation(question.into()),
    );
    assert!(ui.shows("Create this story in Sprint 42?"));
    let (ask, request) = asked(&ui.keys("y"));
    assert_eq!(is_agreed(request), (true, true));

    answer(
        &mut ui,
        ask,
        StoryAnswer::NeedsConfirmation(question.into()),
    );
    assert_eq!(ui.keys("n"), []);
    assert!(ui.shows("Pay by card"));
}

#[test]
fn a_refusal_leaves_the_text_on_the_screen() {
    let mut ui = filled();
    let (ask, _) = asked(&ui.ctrl('s'));
    let why = "Jira doesn't take this title.".to_string();
    answer(&mut ui, ask, StoryAnswer::NotSent { id: ID, why });

    assert!(ui.shows("Jira doesn't take this title."));
    let again = ui.ctrl('s');
    assert_eq!(typed(&again).title, "Pay by card");

    // The form was closed by its card, and only then came the refusal.
    show(&mut ui, &[(7, None, UnsavedStage::Saving)]);
    let why = "Not this one either.".to_string();
    let refused = UnsavedStage::Refused(why.clone());
    show(&mut ui, &[(7, None, refused)]);
    answer(
        &mut ui,
        asked(&again).0,
        StoryAnswer::NotSent { id: ID, why },
    );
    let text = "Not created: Not this one either. (Pay by card)";
    assert_eq!(ui.bottom().trim(), text);
}

#[test]
fn what_is_missing_or_wrong_is_said_before_anything_is_sent() {
    let mut ui = form();
    assert_eq!(ui.ctrl('s'), []);
    assert!(ui.shows("The story needs a title."));
    ui.keys("Pay by card");
    assert!(!ui.shows("The story needs a title."));
    assert_eq!(ui.ctrl('s'), []);
    assert!(ui.shows("Jira wants Priority for a Story. Fill it in first."));
    // The cursor is there now.
    ui.key(ENTER);
    ui.keys("2");
    ui.key(TAB);
    ui.keys("soon");
    assert!(ui.shows("Due date has to be a date, such as 2026-12-31."));
    assert_eq!(ui.ctrl('s'), []);
    for _ in 0.."soon".len() {
        ui.key(BACKSPACE);
    }
    assert_eq!(typed(&ui.ctrl('s')).fields.len(), 1);
}

#[test]
fn a_field_that_cant_be_filled_in_is_named_first() {
    let mut cannot = page();
    cannot.form.cannot = vec!["Region".into()];
    let mut ui = form_with(cannot);

    assert!(ui.shows("Jira wants Region for a Story, which cruisectl can't fill in."));
    assert_eq!(ui.ctrl('s'), []);
}

/// The text goes to the engine before the editor starts, and stays as it is
/// whatever happens to the editor.
#[test]
fn the_editor_that_fails_loses_nothing() {
    let mut ui = form();
    ui.keys("Pay by card");
    ui.key(TAB);
    let effects = ui.key(ENTER);
    let [Effect::Send(_), Effect::Edit(about)] = &effects[..] else {
        panic!("a save and the editor, not {effects:?}")
    };
    assert_eq!((&*about.input.text, about.draft), (TEXT, ID));
    assert_eq!(typed(&effects[..1]).title, "Pay by card");

    let scene = ui.app.scene();
    let why = "vi ended with an error, so the text is as before.";
    ui.app.on_edited(Edited::failed(why.into()));

    assert_ne!(ui.app.scene(), scene, "everything is drawn anew");
    assert!(ui.shows("vi ended with an error"));
    assert!(ui.shows("Pay by card"));
    let effects = ui.key(ENTER);
    assert!(matches!(&effects[..], [Effect::Edit(about)] if about.input.text == TEXT));
    ui.app.on_edited(edited("Another text\n"));
    ui.key(ESC);
    // The first save is still on its way, and the engine takes one by one.
    assert!(!ui.shows("Ctrl+s Create"));
}

#[test]
fn a_text_from_the_editor_is_saved_and_sent() {
    let mut ui = filled();
    ui.key(KeyCode::Up);
    ui.key(KeyCode::Up);
    ui.key(KeyCode::Up);
    let effects = ui.key(ENTER);
    assert!(matches!(&effects[..], [_, Effect::Edit(_)]), "{effects:?}");
    ui.app.on_edited(edited("Another text\n"));

    assert!(ui.shows("Another text"));
    assert_eq!(typed(&ui.ctrl('s')).text, "Another text\n");
}

#[test]
fn another_work_type_keeps_what_was_typed() {
    let mut ui = form();
    ui.keys("Pay by card");
    ui.key(KeyCode::Up);
    ui.key(ENTER);
    let (ask, request) = asked(&ui.keys("2"));
    let StoryRequest::Kind { input, kind, .. } = request else {
        panic!("another type")
    };
    assert_eq!((&*input.title, &*kind), ("Pay by card", "Bug"));

    let mut bug = page();
    bug.form.kind = "Bug".into();
    bug.input = StoryInput {
        kind: "Bug".into(),
        text: "## Steps".into(),
        ..input
    };
    answer(&mut ui, ask, StoryAnswer::Page(Box::new(bug)));
    assert!(ui.shows("Bug") && ui.shows("## Steps") && ui.shows("Pay by card"));
    assert_eq!(typed(&tick(&mut ui, 1)).kind, "Bug");
}

/// The engine has the words of a waiting form only in memory.
#[test]
fn closing_while_jira_answers_keeps_the_words() {
    let mut ui = form();
    ui.keys("Pay by card");
    ui.key(KeyCode::Up);
    ui.key(ENTER);
    ui.keys("2");

    let effects = ui.key(ESC);
    assert_eq!(typed(&effects).title, "Pay by card");
    kept_and_shown(&mut ui, asked(&effects).0);
    assert!(ui.bottom().trim_start().starts_with("Kept as a draft."));
}

#[test]
fn a_save_that_failed_is_tried_again() {
    let mut ui = form();
    ui.keys("Pay");
    let (ask, _) = asked(&tick(&mut ui, 1));
    let why = "The disk is full.".to_string();
    answer(&mut ui, ask, StoryAnswer::NotSent { id: ID, why });

    assert!(ui.shows("The disk is full."));
    assert_eq!(typed(&tick(&mut ui, 2)).title, "Pay");
}

#[test]
fn closing_keeps_a_draft_only_if_there_is_something_to_keep() {
    let mut ui = form();
    let (_, request) = asked(&ui.key(ESC));
    let seen = Some(vec![VERSION]);
    assert_eq!(
        request,
        StoryRequest::Drop {
            id: ID,
            seen,
            known: None,
            texts: Vec::new(),
        }
    );

    let mut ui = form();
    ui.keys("Pay");
    let effects = ui.key(ESC);
    assert_eq!(typed(&effects).title, "Pay");
    kept_and_shown(&mut ui, asked(&effects).0);
    assert!(ui.bottom().trim_start().starts_with("Kept as a draft."));

    let mut ui = form();
    ui.keys("Pay");
    assert_eq!(ui.ctrl('x'), []);
    assert!(ui.shows("Throw this story away?"));
    let (_, request) = asked(&ui.keys("y"));
    assert!(matches!(request, StoryRequest::Drop { id: ID, .. }));
    assert!(!ui.shows("Ctrl+s Create"));
}

#[test]
fn the_text_outlives_the_engine() {
    let mut ui = filled();
    ui.ctrl('s');
    ui.app.on_disconnect();

    assert!(ui.shows("Pay by card"));
    assert!(
        ui.bottom()
            .trim_start()
            .starts_with("It's unclear whether the story was created.")
    );
    assert_eq!(tick(&mut ui, 1), []);
    assert_eq!(ui.key(ESC), []);
    assert!(ui.shows("the last words aren't saved"), "{}", ui.text());
    assert_eq!(ui.ctrl('r'), [Effect::RestartEngine]);
    ui.app.on_message(same_version());
    assert_eq!(typed(&tick(&mut ui, 2)).title, "Pay by card");
}

#[test]
fn a_story_never_goes_to_another_account() {
    let mut ui = form();
    ui.keys("Pay");
    let mut data = snapshot();
    data.account = Some(JiraAccount {
        site: "other.example".into(),
        email: "lena@example.com".into(),
        board: 7,
    });
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));

    assert!(ui.shows("Ctrl+s Create"));
    match &tick(&mut ui, 1)[..] {
        [Effect::Send(ToEngine::NewStory { account, .. })] => assert_eq!(*account, None),
        other => panic!("a save, not {other:?}"),
    }
}

#[test]
fn the_end_of_the_program_saves_the_last_words() {
    let mut ui = form();
    ui.keys("Pay");
    assert_eq!(typed(&ui.app.on_end()).title, "Pay");
}

#[test]
fn everything_in_the_form_can_be_clicked() {
    for size in SIZES {
        let mut ui = form();
        ui.size = size;
        ui.click("Title");
        ui.keys("Pay by card");
        ui.click("Priority");
        assert!(ui.shows("1  High"), "{}", ui.text());
        ui.double_click("High");
        assert!(!ui.shows("1  High"), "{}", ui.text());
        ui.click("Due date");
        ui.keys("2026-12-31");
        ui.click("by card");
        ui.keys("easily ");
        let effects = ui.click("Shops really");
        assert!(matches!(&effects[..], [_, Effect::Edit(_)]), "{effects:?}");
        ui.app.on_edited(edited(TEXT));
        let input = typed(&ui.click("Ctrl+s Create"));
        assert_eq!(input.title, "Pay easily by card");
        assert_eq!(input.fields.len(), 2);

        let mut ui = form();
        ui.size = size;
        ui.keys("Pay");
        ui.click("Ctrl+x Throw away");
        ui.click("n No");
        assert_eq!(typed(&ui.click("Esc Close")).title, "Pay");
    }
}

#[test]
fn a_pasted_text_goes_into_the_description() {
    let mut ui = form();
    ui.app.on_paste("Pay by\ncard");
    ui.key(TAB);
    ui.app.on_paste("One\r\nTwo");
    let input = typed(&tick(&mut ui, 1));
    assert_eq!(input.text, format!("{TEXT}One\nTwo"));
    assert!(input.title.starts_with("Pay by") && !input.title.contains('\n'));
}

#[test]
fn the_command_does_the_same_as_the_key() {
    let mut ui = Ui::demo();
    let (_, request) = asked(&ui.command(":new"));
    assert_eq!(request, StoryRequest::Start { sprint: None });
    // Whoever changes their mind closes it at once.
    assert_eq!(ui.key(ESC), []);
    assert!(!ui.shows("Asking Jira"));

    let mut ui = Ui::demo();
    let (ask, _) = asked(&ui.keys("w"));
    answer(&mut ui, ask, StoryAnswer::Failed("Jira is away.".into()));
    assert_eq!(ui.bottom().trim(), "Jira is away.");
}

/// Ctrl+S with another key than the control key alone is no command.
#[test]
fn letters_are_text() {
    let mut ui = form();
    ui.buffer();
    let shifted = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::SHIFT);
    ui.app.on_key(shifted, now() + SignedDuration::from_secs(1));
    ui.keys(":w?/");
    assert_eq!(typed(&tick(&mut ui, 1)).title, "Q:w?/");
}

#[test]
fn the_form_tells_sprints_with_the_same_name_apart() {
    let mut data = snapshot();
    let mut add = |id: u64, name: &str, active: bool| {
        let first = data.sprints[0].clone();
        data.sprints.push(Sprint {
            id,
            name: name.into(),
            active,
            ..first
        });
    };
    add(51, "Same", true);
    add(52, "Same", false);
    add(53, "Other", true);
    // It looks like the entry of the one before.
    add(54, "Other (active)", false);
    add(55, "Backlog", false);
    data.sprints.retain(|sprint| sprint.id > 50);
    let mut ui = Ui::showing(data);
    ui.command(":backlog");
    let (ask, _) = asked(&ui.keys("w"));
    answer(&mut ui, ask, StoryAnswer::Page(Box::new(page())));
    ui.click("Sprint  ");
    for entry in [
        "1  Backlog  ",
        "2  Same (active)  ID 51",
        "3  Same  ID 52",
        "4  Other (active)  ",
        "5  Other (active)  ID 54",
        "6  Backlog  ID 55",
    ] {
        assert!(ui.shows(entry), "{entry}\n{}", ui.text());
    }
    assert!(!ui.shows("ID 53"), "{}", ui.text());

    ui.keys("3");
    assert!(ui.shows("Same  ID 52"), "{}", ui.text());
    assert!(!ui.shows("ID 51"), "the list is closed: {}", ui.text());
    assert_eq!(typed(&tick(&mut ui, 1)).sprint, Some(52));
}
