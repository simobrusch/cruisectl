//! Texts that aren't on GitHub yet are offered where they were written.

use super::*;
use crate::domain::fixtures::pr_id;
use crate::domain::{Answered, Deed, KeptText, RemarkId};
use crate::protocol::DraftRequest;

pub(super) fn kept(id: u128, text: &str) -> KeptText {
    KeptText {
        notes: Vec::new(),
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

pub(super) fn open(ui: &mut Ui) {
    ui.app
        .show_form(Box::new(Probe::default()), Some(alex().id));
    ui.text();
}

fn drops(id: u128) -> Effect {
    Effect::Send(ToEngine::Draft {
        ask: 1,
        request: DraftRequest::DropText(Uuid::from_u128(id).into()),
    })
}

/// The text that the engine is told to keep.
fn keeps(effects: &[Effect]) -> Option<(TextRef, Deed)> {
    match effects {
        [
            Effect::Send(ToEngine::Draft {
                request: DraftRequest::KeepText { text, me, deed },
                ..
            }),
        ] => {
            assert_eq!(*me, Some(alex().id));
            Some((text.clone(), (**deed).clone()))
        }
        _ => None,
    }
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
    assert_eq!(text_of(&sent), Some(Uuid::from_u128(7).into()));
}

/// A reason stays here, so it isn't missing there.
#[test]
fn a_kept_reason_has_nothing_to_do_with_github() {
    let reason = KeptText {
        notes: Vec::new(),
        deed: Deed::Answer {
            pr: pr_id(1),
            remark: RemarkId("IC_1".into()),
            answer: Answered::Rejected("Half a rea".into()),
            edited: None,
        },
        ..kept(7, "")
    };
    with(vec![reason.clone()]).shows("One of your texts is kept.");
    with(vec![reason, kept(8, "Hello")]).shows("2 of your texts are kept.");
}

/// Another window can have the old one.
#[test]
fn a_changed_text_gets_another_name_and_the_same_one_keeps_it() {
    let mut ui = Ui::new();
    ui.types("Thanks");
    let mut tries = || {
        let sent = text_of(&ui.press_with_text(KeyCode::Enter.into()));
        let id = ui.app.last_id;
        let outcome = ActionOutcome::Failed("Nothing was changed.".into());
        ui.gets(ToUi::Outcome { id, outcome });
        ui.text();
        sent.expect("a text")
    };
    let first = tries();
    assert_eq!(tries(), first);
    assert!(first.instead.is_empty());
    ui.types("!");
    let second = text_of(&ui.press_with_text(KeyCode::Enter.into())).expect("a text");
    assert_ne!(second.id, first.id);
    assert_eq!(second.instead, [first.id]);
}

#[test]
fn a_kept_text_goes_only_after_a_yes() {
    let mut ui = with(vec![kept(7, "Hello")]);
    open(&mut ui);
    assert_eq!(ui.key(KeyCode::Esc), []);
    ui.shows("Throw your text away?");
    // The engine has it as it is.
    assert_eq!(ui.key(KeyCode::Char('n')), []);
    assert!(!ui.text().contains("text=<"));

    open(&mut ui);
    ui.shows("text=<Hello>");
    ui.key(KeyCode::Esc);
    assert_eq!(ui.click("Yes"), [drops(7)]);
    assert!(!ui.text().contains("text=<"));
}

#[test]
fn a_no_keeps_the_text_as_it_is_now() {
    for by_key in [true, false] {
        let mut ui = with(vec![kept(7, "Hello")]);
        open(&mut ui);
        ui.types("!");
        ui.key(KeyCode::Esc);
        ui.shows("Throw your text away?");

        let effects = if by_key {
            ui.key(KeyCode::Char('n'))
        } else {
            ui.click("No")
        };

        let (text, deed) = keeps(&effects).expect("a text");
        assert_eq!(deed, comment("Hello!"));
        assert_ne!(text.id, Uuid::from_u128(7));
        assert_eq!(text.instead, [Uuid::from_u128(7)]);
        assert!(!ui.text().contains("text=<"));
    }
}

#[test]
fn a_text_that_was_never_sent_goes_only_after_a_yes_too() {
    let mut ui = Ui::new();
    ui.types("Hi");
    assert_eq!(ui.key(KeyCode::Esc), []);
    ui.shows("Throw your text away?");
    let kept = keeps(&ui.key(KeyCode::Esc)).expect("a text");
    assert_eq!(kept.1, comment("Hi"));

    let mut ui = Ui::new();
    ui.types("Hi");
    ui.key(KeyCode::Esc);
    ui.key(KeyCode::Char('y'));
    assert!(!ui.text().contains("text=<"));

    for blank in ["", "  "] {
        let mut ui = Ui::new();
        ui.types(blank);
        assert_eq!(ui.key(KeyCode::Esc), []);
        assert!(!ui.text().contains("Throw your text away?"));
        assert!(!ui.text().contains("text=<"));
    }
}

/// It would be nowhere.
#[test]
fn without_an_engine_a_no_leaves_the_form_open() {
    let mut ui = Ui::new();
    ui.types("Hi");
    ui.app.on_disconnect();
    ui.key(KeyCode::Esc);
    ui.shows("Throw your text away?");

    assert_eq!(ui.key(KeyCode::Char('n')), []);

    ui.shows("text=<Hi>");
}

/// Two forms with one text would become two comments.
#[test]
fn a_text_that_is_put_aside_is_not_offered_to_another_form() {
    let mut ui = Ui::sent("Thanks");
    ui.answer(question());
    let sent = ui.press_with_text(KeyCode::Char('y').into());
    let id = text_of(&sent).expect("a text").id;
    ui.key(KeyCode::Esc);
    let text = KeptText {
        notes: Vec::new(),
        id,
        ..kept(1, "Thanks")
    };
    let snapshot = Snapshot {
        texts: vec![text],
        ..data(alex())
    };
    ui.gets(ToUi::Snapshot(Box::new(snapshot)));

    open(&mut ui);

    ui.shows("text=<>");
}

/// What is missing in it can still be there.
#[test]
fn a_cut_snapshot_says_nothing_about_the_texts() {
    let mut ui = Ui::empty();
    let cut = Snapshot {
        is_cut: true,
        ..data(alex())
    };
    ui.gets(ToUi::Snapshot(Box::new(cut)));
    let whole = Snapshot {
        texts: vec![kept(7, "Hello")],
        ..data(alex())
    };
    ui.gets(ToUi::Snapshot(Box::new(whole)));

    ui.shows("One of your texts may not be on GitHub.");
}
