//! What the user types, pastes and does with the mouse.

use super::support::*;
use crate::protocol::{Input, MAX_INPUT, ToUi};
use crate::terminal::{Button, Held, KeyName, MouseAction, MouseInput};

fn paste(text: &str, confirmed: bool) -> Input {
    Input::Paste {
        text: text.into(),
        confirmed,
    }
}

#[tokio::test]
async fn a_risky_paste_is_shown_before_it_is_sent() {
    let world = World::new();
    let session = world
        .start("while read -r x; do echo \"got $x\"; done")
        .await;
    let mut looker = world.look_at(&session, SIZE);

    looker
        .send(paste("one\ntwo\n", false))
        .await
        .expect("should send");
    let shown = looker
        .find(|message| match message {
            ToUi::AskPaste { shown, .. } => Some(shown),
            _ => None,
        })
        .await;
    assert_eq!(shown, "one\ntwo\n");
    assert!(!looker.text().contains("one"), "nothing was sent");

    looker
        .send(paste("one\ntwo\n", true))
        .await
        .expect("should send");
    looker.until("got one").await;
    looker.until("got two").await;
}

#[tokio::test]
async fn an_input_that_is_too_long_is_refused_as_a_whole() {
    let world = World::new();
    let session = world
        .start("while read -r x; do echo \"got $x\"; done")
        .await;
    let mut looker = world.look_at(&session, SIZE);

    let refused = looker.send(paste(&"x".repeat(MAX_INPUT + 1), true)).await;

    let expected = "Nothing was sent, because it is longer than 64 KiB.";
    assert_eq!(refused, Err(expected));
    looker.enter("short").await;
    looker.until("got short").await;
    assert!(!looker.text().contains("xx"));
}

#[tokio::test]
async fn a_program_that_does_not_read_gets_a_limited_amount() {
    let world = World::new();
    let session = world.start("stty raw; sleep 60").await;
    let mut looker = world.look_at(&session, SIZE);
    let text = "x".repeat(MAX_INPUT);

    // At most 1 MiB waits.
    for _ in 0..24 {
        looker.send(paste(&text, true)).await.expect("should send");
    }

    let refused = looker.refusal().await;
    assert!(refused.contains("isn't reading"), "{refused}");
}

#[tokio::test]
async fn the_mouse_and_the_focus_reach_a_program_that_wants_them() {
    let world = World::new();
    let script = "stty raw -echo; printf '\\033[?1000;1006;1004hready'; \
        head -c 12 | tr '\\033' '^'; sleep 60";
    let session = world.start(script).await;
    let mut looker = world.look_at(&session, SIZE);
    looker.until("ready").await;

    looker.send(Input::Focus(true)).await.expect("should send");
    let press = MouseInput {
        action: MouseAction::Press(Button::Left),
        column: 4,
        row: 2,
        held: Held::default(),
    };
    looker.send(Input::Mouse(press)).await.expect("should send");

    looker.until("^[I^[<0;5;3M").await;
    // Without an answer to a key that means nothing.
    looker.press(KeyName::Enter).await;
}
