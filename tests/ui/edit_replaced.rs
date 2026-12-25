//! A text of somebody else that a change replaced. The engine keeps it until the
//! user has read it, so nothing else may close the question with it.

use crossterm::event::KeyCode;
use cruisectl::domain::{
    EditStage, JiraAccount, Notice, StoryAnswer, StoryKey, StoryRequest, quoted,
};
use cruisectl::protocol::{ActionOutcome, ToEngine, ToUi};
use cruisectl::ui::app::Effect;

use super::edit_story::{KEY, change_shown, edit_page, edited_form, form_of, key};
use super::new_story_support::*;
use super::support::*;

const OTHER: &str = "PAY-139";
const LATE: &str = "An older change can still arrive in Jira, or has by now. Look there first.";
const NOT_HERE: &str = "Edit the story in its own account to see it.";

/// A change on its way to Jira.
fn sent() -> (Ui, u64) {
    let mut ui = edited_form();
    ui.keys("!");
    let (ask, _) = asked(&ui.ctrl('s'));
    (ui, ask)
}

fn replaced(text: &str) -> StoryAnswer {
    StoryAnswer::Replaced(Notice::new(quoted(text)))
}

fn partly(text: &str) -> StoryAnswer {
    let mut page = edit_page(&[], true);
    page.notes = vec!["Not saved: “Estimate”. Lena.".into()];
    StoryAnswer::Partly {
        page: Box::new(page),
        replaced: Some(Notice::new(quoted(text))),
    }
}

fn long() -> String {
    (0..60).map(|i| format!("Line {i}\n")).collect()
}

fn requests(effects: &[Effect]) -> Vec<&StoryRequest> {
    let requests = effects.iter().filter_map(|effect| match effect {
        Effect::Send(ToEngine::NewStory { request, .. }) => Some(&**request),
        _ => None,
    });
    requests.collect()
}

fn is_shown(effects: &[Effect]) -> bool {
    let mut requests = requests(effects).into_iter();
    requests.any(|request| matches!(request, StoryRequest::Shown { .. }))
}

fn edits(effects: &[Effect], name: &str) -> bool {
    let key = StoryKey(name.into());
    requests(effects).contains(&&StoryRequest::Edit { key })
}

/// The number of an undo on its way.
fn undo_on_its_way(ui: &mut Ui) -> u64 {
    ui.app.on_message(can_undo(0, "the edit of PAY-139"));
    match ui.keys("u")[..] {
        [Effect::Send(ToEngine::Act { id, .. })] => id,
        ref other => panic!("an undo, not {other:?}"),
    }
}

fn undone(id: u64, name: &str, text: &str) -> ToUi {
    let key = StoryKey(name.into());
    let notice = Notice::new(quoted(text));
    outcome(id, ActionOutcome::Replaced { key, notice })
}

#[test]
fn a_no_right_after_it_came_closes_nothing() {
    for answer_ in [replaced("Theirs"), partly("Theirs")] {
        for no in [KeyCode::Esc, KeyCode::Char('n')] {
            let (mut ui, ask) = sent();
            answer(&mut ui, ask, answer_.clone());
            assert_eq!(ui.key_after(399, no), []);
            assert!(ui.shows("│ Theirs"), "{}", ui.text());
            assert!(is_shown(&ui.key_after(400, no)));
            assert!(!ui.shows("│ Theirs"), "{}", ui.text());
        }
    }
}

/// The question comes over a form in which the user types.
#[test]
fn a_letter_for_another_form_closes_nothing() {
    let (mut ui, ask) = sent();
    ui.key(KeyCode::Esc);
    ui.key(KeyCode::Esc);
    let (next, _) = asked(&ui.keys("w"));
    answer(&mut ui, next, StoryAnswer::Page(Box::new(page())));
    ui.keys("Shops wa");
    answer(&mut ui, ask, replaced("Theirs"));
    assert_eq!(ui.key_after(1, KeyCode::Char('n')), []);
    assert!(ui.shows("│ Theirs"), "{}", ui.text());
}

#[test]
fn a_no_waits_for_the_end_of_the_text() {
    let (mut ui, ask) = sent();
    answer(&mut ui, ask, replaced(&long()));
    assert!(ui.shows("Line 0") && !ui.shows("Line 59"), "{}", ui.text());
    assert!(!ui.shows("n No"), "{}", ui.text());
    for no in [KeyCode::Char('n'), KeyCode::Esc] {
        assert_eq!(ui.key_after(2000, no), []);
    }
    for _ in 0..70 {
        ui.keys("j");
    }
    assert!(ui.shows("Line 59"), "{}", ui.text());
    assert!(is_shown(&ui.click("No")));
}

/// Any other question can be left at once: a no there changes nothing.
#[test]
fn a_no_to_another_question_counts_at_once() {
    let (mut ui, ask) = sent();
    answer(&mut ui, ask, StoryAnswer::NeedsConfirmation(long()));
    assert!(ui.shows("n No"), "{}", ui.text());
    ui.key_after(0, KeyCode::Esc);
    assert!(!ui.shows("Line 0"), "{}", ui.text());
}

#[test]
fn a_yes_edits_the_story_of_its_own_question() {
    for first in ["n", "y"] {
        let (mut ui, ask) = sent();
        ui.key(KeyCode::Esc);
        ui.key(KeyCode::Esc);
        let id = undo_on_its_way(&mut ui);
        answer(&mut ui, ask, replaced("In 142"));
        ui.app.on_message(undone(id, OTHER, "In 139"));
        assert!(ui.shows("│ In 139"), "{}", ui.text());
        assert_eq!(edits(&ui.keys(first), OTHER), first == "y");
        if first == "y" {
            // The form of the other story is in front.
            ui.key(KeyCode::Esc);
        }
        assert!(ui.shows("│ In 142"), "{first}: {}", ui.text());
        assert!(edits(&ui.keys("y"), KEY), "{first}");
    }
}

/// A new story in which the user types while a change of another one is on its way.
fn new_story_meanwhile(text: &str) -> (Ui, u64) {
    let (mut ui, ask) = sent();
    ui.key(KeyCode::Esc);
    let (next, _) = asked(&ui.keys("w"));
    answer(&mut ui, next, StoryAnswer::Page(Box::new(page())));
    ui.keys(text);
    (ui, ask)
}

#[test]
fn a_yes_saves_the_words_of_the_form_below_and_closes_it() {
    let (mut ui, ask) = new_story_meanwhile("S");
    // The engine hasn't answered this save yet.
    asked(&tick(&mut ui, 0));
    ui.keys("hops want");
    answer(&mut ui, ask, replaced("Theirs"));
    let effects = ui.keys("y");
    let sent = requests(&effects);
    let [
        StoryRequest::Shown { .. },
        StoryRequest::Keep { input, .. },
        StoryRequest::Edit { key },
    ] = sent[..]
    else {
        panic!("{sent:?}")
    };
    assert_eq!((input.title.as_str(), key.0.as_str()), ("Shops want", KEY));
    kept_and_shown(&mut ui, asked(&effects[1..2]).0);
    assert!(ui.shows("Kept as a draft"), "{}", ui.text());
    ui.key(KeyCode::Esc);
    assert!(!ui.shows("Shops want"), "{}", ui.text());
}

#[test]
fn a_story_on_its_way_is_not_called_a_draft() {
    let (mut ui, ask) = new_story_meanwhile("Shops");
    ui.click("Priority");
    ui.double_click("High");
    let (create, _) = asked(&ui.ctrl('s'));
    answer(&mut ui, ask, replaced("Theirs"));
    let effects = ui.keys("y");
    let sent = requests(&effects);
    assert!(
        matches!(
            sent[..],
            [StoryRequest::Shown { .. }, StoryRequest::Edit { .. }]
        ),
        "{sent:?}"
    );
    assert!(!ui.shows("Kept"), "{}", ui.text());
    answer(
        &mut ui,
        create,
        StoryAnswer::Done("Created PAY-170.".into()),
    );
    assert!(ui.shows("Created PAY-170."), "{}", ui.text());
}

/// It would ask about the wrong form then.
#[test]
fn a_question_about_a_form_goes_with_it() {
    let (mut ui, ask) = new_story_meanwhile("Shops");
    ui.ctrl('x');
    assert!(ui.shows("Throw this story away?"), "{}", ui.text());
    answer(&mut ui, ask, replaced("Theirs"));
    assert!(edits(&ui.keys("y"), KEY));
    ui.key(KeyCode::Esc);
    assert!(!ui.shows("Throw this story away?"), "{}", ui.text());
}

fn change_the_account(ui: &mut Ui) {
    let mut data = snapshot();
    data.account = Some(JiraAccount {
        site: "other.atlassian.net".into(),
        email: "alex@example.com".into(),
        board: 1,
    });
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
}

/// Nothing of the old account is shown, and its keys mean other stories now.
#[test]
fn what_was_replaced_in_another_account_stays_there() {
    for is_closed in [false, true] {
        for answer_ in [replaced("Theirs"), partly("Theirs")] {
            let (mut ui, ask) = sent();
            if is_closed {
                ui.key(KeyCode::Esc);
            }
            change_the_account(&mut ui);
            answer(&mut ui, ask, answer_);
            assert!(!ui.shows("Theirs"), "{}", ui.text());
            if ui.shows("(1 more)") {
                assert!(ui.shows("Not saved"), "{}", ui.text());
                ui.keys("j");
            }
            assert!(ui.shows(NOT_HERE), "{}", ui.text());
            let effects = ui.keys("y");
            assert!(!is_shown(&effects) && !edits(&effects, KEY), "{effects:?}");
        }
    }

    let mut ui = Ui::demo();
    let id = undo_on_its_way(&mut ui);
    change_the_account(&mut ui);
    ui.app.on_message(undone(id, KEY, "Theirs"));
    assert!(!ui.shows("Theirs"), "{}", ui.text());
    assert!(ui.shows(NOT_HERE), "{}", ui.text());
    assert!(!is_shown(&ui.keys("y")));
}

/// Nothing was typed, but an older change can still arrive.
#[test]
fn closing_never_says_that_an_older_change_is_not_in_jira() {
    let mut page = edit_page(&[], true);
    page.edit.as_mut().expect("an edit").may_arrive = true;
    let mut ui = form_of(page);
    change_shown(&mut ui, EditStage::Writing);
    assert_eq!(ui.key(KeyCode::Esc), []);
    assert!(!ui.shows("isn't changed in Jira yet"), "{}", ui.text());
    let text = format!("An older change of {} can still arrive", key().0);
    assert!(ui.shows(&text), "{}", ui.text());
}

/// The usual case after a lost answer, with the words of the engine.
#[test]
fn a_late_change_is_told_in_a_small_window() {
    let mut page = edit_page(&[], true);
    page.edit.as_mut().expect("an edit").may_arrive = true;
    page.notes = [
        "Jira's answer got lost. It doesn't have your change of: “Title”. Save again to send \
         what is missing.",
        "These changes are from before and aren't in Jira yet.",
        LATE,
    ]
    .map(String::from)
    .into();
    let mut ui = form_of(page);
    ui.size = (80, 24);
    assert!(ui.shows(LATE), "{}", ui.text());
    ui.ctrl('x');
    assert!(ui.shows("Throw your change away?"), "{}", ui.text());
    assert!(!ui.shows("stays as it is"), "{}", ui.text());
    assert!(ui.shows("An older one of PAY-142 can"), "{}", ui.text());
}
