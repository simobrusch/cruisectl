//! Notes that a form keeps with the engine.

use super::*;
use crate::protocol::DraftRequest;

#[test]
fn a_form_gets_the_answer_about_its_notes() {
    let mut ui = Ui::new();
    let ctrl_d = KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL);
    let asks = |ask| {
        let request = DraftRequest::Read(pr());
        [Effect::Send(ToEngine::Draft { ask, request })]
    };
    assert_eq!(ui.press(ctrl_d), asks(1));

    ui.gets(ToUi::Draft {
        ask: 2,
        answer: Ok(None),
    });
    ui.shows("drafts=0");
    ui.gets(ToUi::Draft {
        ask: 1,
        answer: Ok(None),
    });
    ui.shows("drafts=1");

    assert_eq!(ui.press(ctrl_d), asks(2));
    ui.gets(ToUi::Draft {
        ask: 2,
        answer: Err("Your notes aren't saved.".into()),
    });
    ui.shows("Your notes aren't saved.");
    ui.shows("drafts=2");
}
