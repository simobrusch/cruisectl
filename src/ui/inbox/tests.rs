use crossterm::event::{Event, KeyCode, KeyEvent};
use jiff::Timestamp;
use uuid::Uuid;

use super::*;
use crate::protocol::Signal;
use crate::terminal::{Changes, Screen, Size, View};

const A: Uuid = Uuid::from_u128(1);
const B: Uuid = Uuid::from_u128(2);

fn view(session: Uuid, whole: bool, changes: Changes) -> Input {
    let changes = Box::new(changes);
    Input::Message(ToUi::View {
        session,
        whole,
        changes,
    })
}

fn titled(session: Uuid, title: &str) -> Input {
    let title = Some(title.to_string());
    let changes = Changes {
        title,
        ..Changes::default()
    };
    view(session, false, changes)
}

fn signal(session: Uuid, signal: Signal) -> Input {
    Input::Message(ToUi::Signal { session, signal })
}

fn key(c: char) -> Input {
    let event = Event::Key(KeyEvent::from(KeyCode::Char(c)));
    Input::Terminal(event, Timestamp::UNIX_EPOCH)
}

/// What comes out if these wait together.
fn left(inputs: impl IntoIterator<Item = Input>) -> Vec<String> {
    let (sender, receiver) = channel();
    for input in inputs {
        sender.send(input).expect("somebody receives");
    }
    let name = |input| match input {
        Input::Message(ToUi::View { changes, .. }) => changes.title.unwrap_or_default(),
        Input::Message(ToUi::Signal { signal, .. }) => match signal {
            Signal::Attention(text) | Signal::Copy(text) => text,
            other => format!("{other:?}"),
        },
        Input::Message(ToUi::SessionEnded { .. }) => "end".into(),
        Input::Terminal(Event::Key(key), _) => key.code.to_string(),
        other => format!("{other:?}"),
    };
    receiver.try_iter().map(name).collect()
}

#[test]
fn a_flood_leaves_one_view_that_shows_everything() {
    let size = Size {
        columns: 40,
        rows: 10,
    };
    let mut screen = Screen::new(size, 100);
    let (sender, receiver) = channel();
    let mut last = View::default();
    for number in 0..5_000 {
        screen.feed(format!("row {number}\r\n").as_bytes());
        let next = screen.view().clone();
        let input = view(A, number == 0, next.changes_since(&last));
        sender.send(input).expect("somebody receives");
        last = next;
    }

    let waiting: Vec<_> = receiver.try_iter().collect();
    let [
        Input::Message(ToUi::View {
            whole: true,
            changes,
            ..
        }),
    ] = &waiting[..]
    else {
        panic!("{} wait", waiting.len());
    };
    let mut shown = View::default();
    changes.clone().apply(&mut shown);
    assert_eq!(shown, last);
}

#[test]
fn each_session_keeps_its_newest_view_and_signals() {
    let text = |text: &str| Signal::Attention(text.into());
    let inputs = (0..100).flat_map(|n| {
        [
            titled(A, &format!("a{n}")),
            signal(A, Signal::Bell),
            titled(B, &format!("b{n}")),
            signal(A, text(&format!("text {n}"))),
            signal(B, text(&format!("other {n}"))),
        ]
    });
    assert_eq!(left(inputs), ["a99", "Bell", "b99", "text 99", "other 99"]);
}

#[test]
fn answers_and_ends_keep_their_place() {
    let end = || Input::Message(ToUi::SessionEnded { session: A });
    let inputs = [titled(A, "one"), end(), titled(A, "two"), end()];
    assert_eq!(left(inputs), ["one", "end", "two", "end"]);

    let inputs = [titled(A, "one"), Input::Disconnected, titled(A, "two")];
    assert_eq!(left(inputs), ["one", "Disconnected", "two"]);
}

#[test]
fn a_whole_view_needs_no_older_one() {
    let changes = Changes {
        title: Some("whole".into()),
        ..Changes::default()
    };
    assert_eq!(left([titled(A, "one"), view(A, true, changes)]), ["whole"]);
}

#[test]
fn the_user_never_waits_for_the_engine_and_no_key_is_lost() {
    let keys = (0..500).map(|n| if n % 2 == 0 { 'a' } else { 'b' });
    let inputs = keys.clone().flat_map(|c| [titled(A, "view"), key(c)]);
    let mut expected: Vec<_> = keys.map(String::from).collect();
    expected.push("view".into());
    assert_eq!(left(inputs), expected);
}

#[test]
fn both_ends_notice_when_the_other_one_is_gone() {
    let (sender, receiver) = channel();
    let other = sender.clone();
    drop(sender);
    let empty = receiver.recv_timeout(Duration::ZERO);
    assert_eq!(empty.expect_err("nothing"), RecvTimeoutError::Timeout);
    other.send(key('a')).expect("somebody receives");
    drop(other);
    let limit = Duration::from_secs(10);
    assert!(receiver.recv_timeout(limit).is_ok(), "the last one arrives");
    let end = receiver.recv_timeout(limit).expect_err("nobody sends");
    assert_eq!(end, RecvTimeoutError::Disconnected);

    let (sender, receiver) = channel();
    drop(receiver);
    assert!(sender.send(key('a')).is_err());
}

#[test]
fn whoever_waits_wakes_up() {
    let (sender, receiver) = channel();
    let waits = std::thread::spawn(move || receiver.recv_timeout(Duration::from_secs(60)));
    sender.send(key('a')).expect("somebody receives");
    assert!(waits.join().expect("no panic").is_ok());
}
