//! Another login on GitHub while a form is open.

use super::*;

const ASKS: &str = "You are logged in to GitHub as Lena now.";

fn with_other_login() -> Ui {
    let mut ui = Ui::new();
    ui.types("Thanks");
    ui.gets(ToUi::Snapshot(Box::new(data(lena()))));
    ui.text();
    ui
}

fn sends_as_lena(id: u64) -> Vec<Effect> {
    vec![Effect::Send(ToEngine::Do {
        id,
        me: Some(lena().id),
        errand: Box::new(comment("Thanks").into()),
        consent: Consent::None,
    })]
}

#[test]
fn a_text_goes_out_with_another_login_only_after_a_yes() {
    let mut ui = with_other_login();
    assert_eq!(ui.key(KeyCode::Enter), []);
    ui.shows(ASKS);

    assert_eq!(ui.key(KeyCode::Char('n')), []);
    ui.shows("text=<Thanks>");
    assert_eq!(ui.key(KeyCode::Enter), []);
    ui.shows(ASKS);

    assert_eq!(ui.click("Yes"), sends_as_lena(1));
    ui.shows("text=<Thanks>");
    ui.shows("Waiting for GitHub.");
    // The engine asks its own question as ever.
    ui.answer(question());
    ui.shows("Comment on shop/pay#87?");
}

#[test]
fn a_login_that_changes_during_the_question_changes_nothing() {
    let mut ui = with_other_login();
    ui.key(KeyCode::Enter);
    ui.gets(ToUi::Snapshot(Box::new(data(alex()))));
    ui.text();

    // The answer was about Lena.
    assert_eq!(ui.key(KeyCode::Char('y')), []);

    ui.shows("The login changed again, so nothing was sent.");
    ui.shows("text=<Thanks>");
    assert_eq!(ui.key(KeyCode::Enter), sends(1, "Thanks", Consent::None));
}

#[test]
fn a_deed_of_the_old_login_comes_back_with_its_text() {
    let mut ui = Ui::sent("Thanks");
    ui.gets(ToUi::Snapshot(Box::new(data(lena()))));
    ui.answer(ActionOutcome::Failed(
        "Nothing was changed. You are logged in as somebody else.".into(),
    ));

    ui.shows("text=<Thanks>");
    assert_eq!(ui.key(KeyCode::Enter), []);
    ui.shows(ASKS);
    assert_eq!(ui.key(KeyCode::Char('y')), sends_as_lena(2));
}
