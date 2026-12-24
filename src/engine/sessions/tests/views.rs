//! What clients get to see, and which of them decides about the size.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::sleep;
use uuid::Uuid;

use super::support::*;
use crate::protocol::{Input, Signal, ToUi};
use crate::terminal::{Colors, KeyName, Rgb, Size};

/// Shows its size at the start and whenever it changes.
const SHOWS_SIZE: &str = "while :; do now=$(stty size); \
    [ \"$now\" = \"$last\" ] || echo \"$now\"; last=$now; sleep 0.02; done";

fn columns(columns: u16) -> Size {
    Size { columns, ..SIZE }
}

#[tokio::test]
async fn a_client_sees_what_the_program_shows_and_types_into_it() {
    let world = World::new();
    let session = world
        .start("read -r name; echo \"Hello $name\"; sleep 60")
        .await;
    let mut looker = world.look_at(&session, SIZE);

    looker.enter("Sam").await;

    looker.until("Hello Sam").await;
    assert_eq!(looker.shown.size, SIZE);
}

#[tokio::test]
async fn the_client_that_was_typed_in_last_decides_about_the_size() {
    let world = World::new();
    let session = world.start(SHOWS_SIZE).await;
    let mut first = world.look_at(&session, columns(90));
    first.until("24 90").await;
    let mut second = world.look_at(&session, columns(100));

    second.press(KeyName::Enter).await;
    second.until("24 100").await;
    first.until("24 100").await;
    assert_eq!(first.shown.size, columns(100));

    // A size of the other one counts once it is typed in.
    let resized = first
        .terminals
        .resize(first.session, &first.client, columns(95));
    resized.expect("should resize");
    first.press(KeyName::Enter).await;
    first.until("24 95").await;

    let closed = first.terminals.close(first.session, &first.client);
    closed.expect("should close");
    second.until("24 100").await;
}

#[tokio::test]
async fn whoever_comes_later_sees_the_whole_screen_at_once() {
    let world = World::new();
    let session = world.start("echo one; echo two; sleep 60").await;
    let mut first = world.look_at(&session, SIZE);
    first.until("two").await;

    let mut second = world.look_at(&session, SIZE);
    let message = second.next().await;

    assert!(
        matches!(message, ToUi::View { whole: true, .. }),
        "{message:?}"
    );
    assert!(second.text().starts_with("one"), "{}", second.text());
    assert!(second.text().contains("two"));
}

#[tokio::test]
async fn an_update_without_an_end_is_shown_after_a_moment() {
    let world = World::new();
    let script = "echo before; sleep 0.2; printf '\\033[?2026hafter'; sleep 60";
    let session = world.start(script).await;
    let mut looker = world.look_at(&session, SIZE);
    looker.until("before").await;

    looker.until("after").await;
}

#[tokio::test]
async fn bells_and_texts_to_copy_reach_the_clients() {
    let world = World::new();
    let script =
        "read -r x; printf '\\007'; read -r x; printf '\\033]52;c;dGV4dA==\\007'; sleep 60";
    let session = world.start(script).await;
    let mut first = world.look_at(&session, SIZE);
    let mut second = world.look_at(&session, SIZE);

    second.press(KeyName::Enter).await;
    assert_eq!(first.signal().await, Signal::Bell);
    assert_eq!(second.signal().await, Signal::Bell);

    second.press(KeyName::Enter).await;
    assert_eq!(second.signal().await, Signal::Copy("text".into()));
    // Only the one that was typed in may touch its clipboard.
    second.enter("").await;
    sleep(Duration::from_millis(100)).await;
    while let Some(message) = first.client.desk.take() {
        assert!(!matches!(message, ToUi::Signal { .. }), "{message:?}");
    }
}

#[tokio::test]
async fn the_program_gets_the_colors_of_the_client() {
    let world = World::new();
    let script =
        "stty raw -echo; printf '\\033]11;?\\007'; head -c 23 | tr -d '\\033\\007'; sleep 60";
    let session = world.start(&format!("read -r x; {script}")).await;
    let mut looker = Looker::new(&world, session.id);
    looker.client.colors = Arc::new(Colors {
        background: Some(Rgb(0x12, 0x34, 0x56)),
        ..Colors::default()
    });
    let client = looker.client.clone();
    let opened = world.terminals.open(session.id, client, SIZE);
    opened.expect("should open");

    looker.press(KeyName::Enter).await;

    looker.until("rgb:1212/3434/5656").await;
}

#[tokio::test]
async fn new_colors_of_the_client_reach_a_session_that_is_open() {
    let world = World::new();
    let ask = "printf '\\033]11;?\\007'; head -c 23 | tr -d '\\033\\007'";
    let script = format!("stty raw -echo; echo ready; head -c 1; {ask}; sleep 60");
    let session = world.start(&script).await;
    let mut looker = world.look_at(&session, SIZE);
    looker.until("ready").await;

    looker.client.colors = Arc::new(Colors {
        background: Some(Rgb(0x12, 0x34, 0x56)),
        ..Colors::default()
    });
    looker.terminals.set_colors(&looker.client);
    looker.press(KeyName::Enter).await;

    looker.until("rgb:1212/3434/5656").await;
}

#[tokio::test]
async fn only_a_client_that_has_it_open_can_type() {
    let world = World::new();
    let session = world.start("sleep 60").await;
    let stranger = Looker::new(&world, session.id);
    let looker = world.look_at(&session, SIZE);

    let focus = || Input::Focus(true);
    assert_eq!(
        stranger.send(focus()).await,
        Err("This session isn't open here.")
    );
    assert_eq!(looker.send(focus()).await, Ok(()));
    let closed = looker.terminals.close(session.id, &looker.client);
    assert_eq!(closed, Ok(()));
    assert_eq!(
        looker.send(focus()).await,
        Err("This session isn't open here.")
    );
    let unknown = Looker::new(&world, Uuid::nil());
    assert_eq!(
        unknown.send(focus()).await,
        Err("This session is not there any more.")
    );
}

/// The user sees and hears the program that has the keys.
#[tokio::test]
async fn a_bell_is_only_for_those_who_look_at_something_else() {
    let world = World::new();
    let script = "read -r x; printf '\\007\\033]9;ready\\007'; sleep 60";
    let session = world.start(script).await;
    let mut typing = world.look_at(&session, SIZE);
    let mut other = world.look_at(&session, SIZE);
    typing.send(Input::Focus(true)).await.expect("should send");

    typing.press(KeyName::Enter).await;

    let ready = Signal::Attention("ready".into());
    assert_eq!(typing.signal().await, ready);
    assert_eq!(other.signal().await, Signal::Bell);
    assert_eq!(other.signal().await, ready);
}

#[tokio::test]
async fn the_last_words_of_a_program_come_before_its_end() {
    let world = World::new();
    let script = "read -r x; printf '\\033]9;one\\007'; sleep 0.1; printf '\\033]9;two\\007'";
    let session = world.start(script).await;
    let mut looker = world.look_at(&session, SIZE);
    looker.press(KeyName::Enter).await;

    let mut last = None;
    loop {
        match looker.next().await {
            ToUi::Signal { signal, .. } => last = Some(signal),
            ToUi::SessionEnded { .. } => break,
            _ => {}
        }
    }
    assert_eq!(last, Some(Signal::Attention("two".into())));
}
