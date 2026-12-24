//! What an open program still has to say before it goes.

use super::*;
use crate::domain::Deed;

const ASKS: &str = "Your text is still on its way. Quit anyway?";

/// The user has said yes and then closed the form.
fn on_its_way() -> Ui {
    let mut ui = Ui::sent("Thanks");
    ui.answer(question());
    ui.key(KeyCode::Char('y'));
    ui.key(KeyCode::Esc);
    ui
}

fn quit(ui: &mut Ui) -> Vec<Effect> {
    ui.types(":quit");
    ui.key(KeyCode::Enter)
}

#[test]
fn quitting_asks_while_a_text_is_on_its_way() {
    let mut ui = on_its_way();
    assert_eq!(quit(&mut ui), []);
    ui.shows(ASKS);
    assert_eq!(ui.key(KeyCode::Char('n')), []);

    assert_eq!(quit(&mut ui), []);
    assert_eq!(ui.click("Yes"), [Effect::Quit]);
}

#[test]
fn quitting_asks_nothing_once_the_text_is_there() {
    let mut ui = on_its_way();
    ui.answer(ActionOutcome::Made {
        text: "Commented on shop/pay#87.".into(),
        item: None,
        is_whole: true,
    });
    assert_eq!(quit(&mut ui), [Effect::Quit]);
}

/// It goes on without the window, and the engine tells how it ended.
#[test]
fn quitting_asks_nothing_about_a_deed_without_a_text() {
    let mut ui = Ui::new();
    ui.key(KeyCode::Esc);
    let cancel = Deed::Cancel {
        repo: pr().repo,
        run: 7,
        attempt: 1,
        force: false,
    };
    ui.app.send_new(Some(alex().id), cancel.into());
    ui.answer(ActionOutcome::NeedsConfirmation("Cancel this run?".into()));
    assert_eq!(ui.click("Yes").len(), 1);

    assert_eq!(quit(&mut ui), [Effect::Quit]);
}

#[test]
fn quitting_asks_nothing_about_an_empty_form_that_was_put_aside() {
    let mut ui = Ui::sent(" ");
    ui.key(KeyCode::Esc);
    assert_eq!(ui.app.aside.len(), 1);

    assert_eq!(quit(&mut ui), [Effect::Quit]);
}

/// Before the yes, the text is nowhere but here.
#[test]
fn quitting_asks_while_a_text_is_put_aside() {
    let mut ui = Ui::sent("Thanks");
    ui.key(KeyCode::Esc);
    assert_eq!(quit(&mut ui), []);
    ui.shows(ASKS);
}

/// Without room for a question, a second try has to do.
#[test]
fn a_window_without_room_quits_only_the_second_time() {
    let mut ui = on_its_way();
    let mut small = Terminal::new(TestBackend::new(40, 5)).expect("test terminal");
    small
        .draw(|frame| ui.app.draw(frame, ui.now))
        .expect("draw");
    let mut quits = || {
        for c in ":quit".chars() {
            ui.app.on_key(KeyCode::Char(c).into(), ui.now);
        }
        let effects = ui.app.on_key(KeyCode::Enter.into(), ui.now);
        let frame = small.draw(|frame| ui.app.draw(frame, ui.now));
        let shown = format!("{:?}", frame.expect("draw").buffer);
        (effects, shown)
    };

    let (effects, shown) = quits();
    assert_eq!(effects, []);
    assert!(shown.contains("Type :q again to quit"), "{shown}");
    assert_eq!(quits().0, [Effect::Quit]);
}

/// It is nowhere but in the open form.
#[test]
fn a_window_without_room_warns_of_an_open_text_too() {
    for (text, is_warned) in [("Hi", true), (" ", false)] {
        let mut ui = Ui::new();
        ui.types(text);
        let mut small = Terminal::new(TestBackend::new(40, 5)).expect("test terminal");
        small
            .draw(|frame| ui.app.draw(frame, ui.now))
            .expect("draw");
        for c in ":quit".chars() {
            ui.app.on_key(KeyCode::Char(c).into(), ui.now);
        }
        let effects = ui.app.on_key(KeyCode::Enter.into(), ui.now);
        assert_eq!(effects.is_empty(), is_warned, "{text:?}");
    }
}

#[test]
fn a_lost_engine_says_that_nobody_knows() {
    let mut ui = Ui::sent("Thanks");
    ui.answer(question());
    ui.key(KeyCode::Char('y'));

    ui.app.on_disconnect();

    ui.shows("Nobody knows yet whether this worked. Look at it on GitHub before you");
    ui.shows("text=<Thanks>");
}

#[test]
fn a_form_that_was_put_aside_comes_back_when_the_engine_goes() {
    let mut ui = on_its_way();
    assert!(!ui.text().contains("text=<"));

    ui.app.on_disconnect();

    ui.shows("text=<Thanks>");
    ui.types("!");
    ui.shows("text=<Thanks!>");
}
