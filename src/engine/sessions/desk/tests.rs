use std::time::Duration;

use tokio::time::timeout;

use super::*;
use crate::terminal::{Screen, Size};

const A: Uuid = Uuid::from_u128(1);
const B: Uuid = Uuid::from_u128(2);

fn view(text: &str) -> Arc<View> {
    let size = Size {
        columns: 40,
        rows: 4,
    };
    let mut screen = Screen::new(size, 0);
    screen.feed(text.as_bytes());
    Arc::new(screen.view())
}

fn desk(sessions: &[Uuid]) -> Desk {
    let desk = Desk::default();
    for session in sessions {
        desk.open(*session);
    }
    desk
}

fn show(desk: &Desk, session: Uuid, view: &Arc<View>) {
    desk.put(session, |mail| mail.view = Some(Arc::clone(view)));
}

/// Takes a view and applies it, as a client does.
fn apply(message: Option<ToUi>, shown: &mut View) {
    let Some(ToUi::View { whole, changes, .. }) = message else {
        panic!("not a view: {message:?}");
    };
    if whole {
        *shown = View::default();
    }
    changes.apply(shown);
}

#[test]
fn a_client_gets_the_newest_view_and_only_what_changed_for_it() {
    let desk = desk(&[A]);
    let mut shown = View::default();
    let (one, two, three) = (view("one"), view("one\r\ntwo"), view("one\r\nthree"));

    show(&desk, A, &one);
    apply(desk.take(), &mut shown);
    assert_eq!(shown, *one);

    // It is slow, so it never sees the one between.
    show(&desk, A, &two);
    show(&desk, A, &three);
    let message = desk.take();
    let Some(ToUi::View { whole, changes, .. }) = &message else {
        panic!("not a view: {message:?}");
    };
    assert!(!whole);
    assert_eq!(changes.rows.len(), 1);
    apply(message, &mut shown);
    assert_eq!(shown, *three);
    assert_eq!(desk.take(), None);
}

#[test]
fn the_same_view_is_not_sent_again() {
    let desk = desk(&[A]);
    show(&desk, A, &view("one"));
    assert!(desk.take().is_some());

    show(&desk, A, &view("one"));

    assert_eq!(desk.take(), None);
}

#[test]
fn who_opens_a_session_again_gets_a_whole_view() {
    let desk = desk(&[A]);
    let one = view("one");
    show(&desk, A, &one);
    desk.take();

    desk.close(A);
    show(&desk, A, &one);
    assert_eq!(desk.take(), None, "it is closed");
    desk.open(A);
    show(&desk, A, &one);

    let message = desk.take();
    assert!(
        matches!(message, Some(ToUi::View { whole: true, .. })),
        "{message:?}"
    );
}

#[test]
fn every_session_has_its_turn_and_the_end_comes_last() {
    let desk = desk(&[A, B]);
    desk.put(A, |mail| {
        mail.has_ended = true;
        mail.bell = true;
        mail.attention = Some("Done.".into());
        mail.copy = Some(Signal::CopyTooLong);
        mail.refused = Some("No.".into());
        mail.ask_paste = Some("a\nb".into());
        mail.view = Some(view("one"));
        mail.history = Some(History {
            from: 0,
            lines: 0,
            page: Page::default(),
        });
    });
    desk.put(B, |mail| mail.bell = true);

    let mut kinds = Vec::new();
    while let Some(message) = desk.take() {
        kinds.push(match message {
            ToUi::Refused { .. } => "refused",
            ToUi::AskPaste { .. } => "ask",
            ToUi::View { .. } => "view",
            ToUi::History { .. } => "history",
            ToUi::SessionEnded { .. } => "end",
            ToUi::Signal { session: B, .. } => "other",
            ToUi::Signal { signal, .. } => match signal {
                Signal::Bell => "bell",
                Signal::Attention(_) => "attention",
                Signal::Copy(_) | Signal::CopyTooLong => "copy",
            },
            other => panic!("{other:?}"),
        });
    }

    let expected = [
        "refused",
        "other",
        "ask",
        "view",
        "history",
        "bell",
        "attention",
        "copy",
        "end",
    ];
    assert_eq!(kinds, expected);
}

#[tokio::test(start_paused = true)]
async fn whoever_gives_up_waiting_loses_nothing() {
    let desk = desk(&[A]);
    let wait = Duration::from_millis(1);
    assert!(timeout(wait, desk.next()).await.is_err());

    desk.put(A, |mail| mail.bell = true);
    // Dropped before it was ever polled.
    drop(desk.next());

    let message = timeout(wait, desk.next()).await.expect("should be there");
    let expected = ToUi::Signal {
        session: A,
        signal: Signal::Bell,
    };
    assert_eq!(message, expected);
}

#[test]
fn of_many_refusals_only_the_last_one_waits() {
    let desk = Desk::default();
    for _ in 0..100 {
        desk.refuse(Uuid::nil(), "No.");
    }
    desk.refuse(Uuid::max(), "It has ended.");

    let refused = ToUi::Refused {
        session: Uuid::max(),
        why: "It has ended.".into(),
    };
    assert_eq!(desk.take(), Some(refused));
    assert_eq!(desk.take(), None);
}

#[test]
fn a_view_without_changes_holds_up_nothing_behind_it() {
    let desk = desk(&[A]);
    show(&desk, A, &view("one"));
    assert!(desk.take().is_some());

    show(&desk, A, &view("one"));
    desk.put(A, |mail| mail.bell = true);

    let bell = ToUi::Signal {
        session: A,
        signal: Signal::Bell,
    };
    assert_eq!(desk.take(), Some(bell));
    assert_eq!(desk.take(), None);
}
