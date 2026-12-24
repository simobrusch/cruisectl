//! What a deed has made can be opened.

use super::*;
use crate::domain::fixtures::pr as pr_of;
use crate::domain::{MadeItem, Pr, PrId};

fn opened() -> ActionOutcome {
    ActionOutcome::Made {
        text: "Opened shop/pay#99.".into(),
        item: Some(MadeItem::Pr(new_pr().id)),
        is_whole: true,
    }
}

fn new_pr() -> Pr {
    Pr {
        id: PrId { number: 99, ..pr() },
        title: "A new one".into(),
        ..pr_of(99)
    }
}

fn with_new_pr() -> ToUi {
    let snapshot = Snapshot {
        prs: vec![new_pr()],
        ..data(alex())
    };
    ToUi::Snapshot(Box::new(snapshot))
}

fn is_open(ui: &mut Ui) -> bool {
    ui.text();
    ui.app.detail.is_some()
}

#[test]
fn what_was_made_opens_once_it_is_known() {
    let mut ui = Ui::sent("Thanks");
    ui.answer(opened());
    ui.shows("Opened shop/pay#99.");
    assert!(!is_open(&mut ui));

    ui.gets(with_new_pr());

    assert!(is_open(&mut ui));
}

#[test]
fn nothing_opens_by_itself_after_another_key() {
    let mut ui = Ui::sent("Thanks");
    ui.answer(opened());
    ui.key(KeyCode::Down);

    ui.gets(with_new_pr());

    assert!(!is_open(&mut ui));
}

#[test]
fn a_click_on_the_message_opens_what_was_made() {
    let mut ui = Ui::sent("Thanks");
    ui.answer(opened());
    ui.click("Opened shop/pay#99.");
    ui.shows("It isn't in the lists yet.");

    let mut ui = Ui::sent("Thanks");
    ui.gets(with_new_pr());
    ui.key(KeyCode::Down);
    ui.answer(ActionOutcome::Made {
        text: "Commented on shop/pay#99.".into(),
        item: Some(MadeItem::Comment {
            pr: new_pr().id,
            id: crate::domain::RemarkId("IC_1".into()),
        }),
        is_whole: true,
    });
    assert!(!is_open(&mut ui), "the user knows what they commented on");
    ui.click("Commented on shop/pay#99.");
    assert!(is_open(&mut ui));
}

/// It must not take keys away that are for the program.
#[test]
fn what_was_made_covers_a_terminal_only_after_a_click() {
    let mut ui = Ui::empty();
    ui.gets(with_new_pr());
    ui.app.start_shell("/home/alex/pay".into());
    let item = Some(MadeItem::Pr(new_pr().id));
    ui.app.tell_made("Opened shop/pay#99.", item, true);

    ui.gets(with_new_pr());

    assert!(ui.app.panes.open().is_some());
    assert!(!is_open(&mut ui));
    ui.click("Opened shop/pay#99.");
    assert!(ui.app.panes.open().is_none());
    assert!(is_open(&mut ui));
}

/// The first of two worked, but not all that the user wanted.
#[test]
fn half_of_an_errand_reads_as_a_failure() {
    let mut ui = Ui::sent("Thanks");
    ui.answer(ActionOutcome::Made {
        text: "Merged shop/pay#87. But this didn't work: delete the branch.".into(),
        item: None,
        is_whole: false,
    });
    ui.shows("But this didn't work: delete the branch.");
    assert!(!ui.text().contains("text=<"), "the first one is done");
    // A failure stays until it was seen.
    let news = ui.app.messages.show().expect("a message");
    assert!(news.failed);
}
