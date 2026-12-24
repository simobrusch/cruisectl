//! Texts that aren't on GitHub yet are offered where they were written.

use super::*;
use crate::domain::{DeedId, Doubt, KeptText};
use crate::protocol::DraftRequest;

fn kept(id: u128, text: &str) -> KeptText {
    KeptText {
        id: Uuid::from_u128(id),
        me: Some(alex().id),
        deed: comment(text),
        at: Timestamp::UNIX_EPOCH,
    }
}

fn with(texts: Vec<KeptText>) -> Ui {
    let mut ui = Ui::empty();
    let snapshot = Snapshot {
        texts,
        ..data(alex())
    };
    ui.gets(ToUi::Snapshot(Box::new(snapshot)));
    ui.text();
    ui
}

fn open(ui: &mut Ui) {
    ui.app
        .show_form(Box::new(Probe::default()), Some(alex().id));
    ui.text();
}

fn drops(id: u128) -> Effect {
    Effect::Send(ToEngine::Draft {
        ask: 1,
        request: DraftRequest::DropText(Uuid::from_u128(id)),
    })
}

#[test]
fn a_kept_text_is_offered_where_it_was_written() {
    let mut ui = with(vec![kept(7, "Hello"), kept(8, "Older")]);
    ui.shows("2 of your texts may not be on GitHub.");
    open(&mut ui);
    ui.shows("text=<Hello>");
    ui.shows("Your last text is back.");

    // It stays the same text, so that no second one is kept.
    let sent = ui.press_with_text(KeyCode::Enter.into());
    assert_eq!(text_of(&sent), Some(Uuid::from_u128(7)));
}

#[test]
fn a_new_text_keeps_its_name_from_try_to_try() {
    let mut ui = Ui::new();
    ui.types("Thanks");
    let first = text_of(&ui.press_with_text(KeyCode::Enter.into()));
    assert!(first.is_some());
    ui.answer(ActionOutcome::Failed("Nothing was changed.".into()));
    ui.types("!");
    let second = text_of(&ui.press_with_text(KeyCode::Enter.into()));
    assert_eq!(second, first);
}

#[test]
fn a_kept_text_goes_only_after_a_yes() {
    let mut ui = with(vec![kept(7, "Hello")]);
    open(&mut ui);
    assert_eq!(ui.key(KeyCode::Esc), []);
    ui.shows("Throw your text away?");
    assert_eq!(ui.key(KeyCode::Char('n')), []);
    assert!(!ui.text().contains("text=<"));

    open(&mut ui);
    ui.shows("text=<Hello>");
    ui.key(KeyCode::Esc);
    assert_eq!(ui.click("Yes"), [drops(7)]);
    assert!(!ui.text().contains("text=<"));
}

/// GitHub has it, but can still refuse it.
#[test]
fn a_text_that_github_only_took_comes_back_if_it_was_not_done() {
    let doubt = Doubt {
        id: DeedId::of(Some(&alex().id), &comment("Thanks")),
        at: Timestamp::UNIX_EPOCH,
        what: "GitHub: comment".into(),
        target: "shop/pay#87".into(),
        is_taken: true,
    };
    for is_done in [false, true] {
        let mut ui = Ui::sent("Thanks");
        ui.answer(question());
        let sent = ui.press_with_text(KeyCode::Char('y').into());
        let id = text_of(&sent).expect("a text");
        ui.answer(ActionOutcome::Taken("GitHub took this.".into()));
        assert!(!ui.text().contains("text=<"));
        ui.shows("GitHub took this.");
        let mut shows = |doubts: Vec<Doubt>, texts: Vec<KeptText>| {
            let snapshot = Snapshot {
                doubts,
                texts,
                ..data(alex())
            };
            ui.gets(ToUi::Snapshot(Box::new(snapshot)));
            ui.text().contains("text=<Thanks>")
        };
        assert!(!shows(vec![doubt.clone()], Vec::new()));
        let text = KeptText {
            id,
            ..kept(1, "Thanks")
        };
        let texts = if is_done { Vec::new() } else { vec![text] };

        assert_eq!(shows(Vec::new(), texts), !is_done);
    }
}
