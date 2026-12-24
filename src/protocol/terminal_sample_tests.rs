//! One value of every message about running programs.

use std::collections::BTreeMap;

use uuid::Uuid;

use crate::protocol::{Input, Signal, ToEngine, ToUi};
use crate::terminal::{
    Button, Changes, Colors, Held, Key, KeyName, MouseAction, MouseInput, Page, Rgb, Screen, Size,
    View,
};

const SIZE: Size = Size {
    columns: 40,
    rows: 4,
};
const SESSION: Uuid = Uuid::from_u128(2);

/// Fails to compile when a variant is added. Then add it to the sample too.
const _: fn(Input, Signal) = |input, signal| {
    match input {
        Input::Key(_) | Input::Paste { .. } | Input::Mouse(_) | Input::Focus(_) => {}
    }
    match signal {
        Signal::Bell | Signal::Attention(_) | Signal::Copy(_) | Signal::CopyTooLong => {}
    }
};

pub fn to_engine() -> Vec<ToEngine> {
    let session = SESSION;
    let mouse = MouseInput {
        action: MouseAction::Press(Button::Left),
        column: 3,
        row: 2,
        held: Held::default(),
    };
    let paste = Input::Paste {
        number: 3,
        text: "make".into(),
        confirmed: true,
    };
    let inputs = [
        Input::Key(Key::new(KeyName::Enter)),
        paste,
        Input::Mouse(mouse),
        Input::Focus(true),
    ];
    let mut messages = vec![
        ToEngine::StartShell {
            ask: 1,
            folder: "/home/alex/pay".into(),
            size: SIZE,
        },
        ToEngine::StopSession { session },
        ToEngine::Open {
            session,
            size: SIZE,
        },
        ToEngine::Close { session },
        ToEngine::ResetTerminal { session },
        ToEngine::Resize {
            session,
            size: SIZE,
        },
        ToEngine::History {
            session,
            before: 9,
            count: 200,
        },
        ToEngine::Colors(Colors {
            foreground: Some(Rgb(1, 2, 3)),
            indexed: BTreeMap::from([(1, Rgb(4, 5, 6))]),
            ..Colors::default()
        }),
    ];
    messages.extend(inputs.map(|input| ToEngine::Input { session, input }));
    messages
}

/// A screen with a link and colors, and a line above it.
fn screen() -> Screen {
    let mut screen = Screen::new(SIZE, 10);
    let text = "one\r\n\r\n\r\n\r\n\x1b[1;31mred\x1b[0m \x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\\x1b]2;title\x07";
    screen.feed(text.as_bytes());
    screen
}

pub fn to_ui() -> Vec<ToUi> {
    let session = SESSION;
    let mut screen = screen();
    let changes: Changes = screen.view().changes_since(&View::default());
    let page: Page = screen.history(1, 10);
    let signals = [
        Signal::Bell,
        Signal::Attention("Done.".into()),
        Signal::Copy("text".into()),
        Signal::CopyTooLong,
    ];
    let mut messages = vec![
        ToUi::Started {
            ask: 1,
            session: Ok(session),
        },
        ToUi::Started {
            ask: 1,
            session: Err("No.".into()),
        },
        ToUi::View {
            session,
            whole: true,
            changes: Box::new(changes),
        },
        ToUi::History {
            session,
            before: 1,
            page,
        },
        ToUi::SessionEnded { session },
        ToUi::Refused {
            session,
            why: "No.".into(),
        },
        ToUi::AskPaste { session, number: 3 },
    ];
    messages.extend(signals.map(|signal| ToUi::Signal { session, signal }));
    messages
}
