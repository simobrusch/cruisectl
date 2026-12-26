//! From the key to the browser and back to the message, without an engine.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use crossterm::event::{Event, KeyCode, KeyEvent};
use jiff::Timestamp;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Cell;
use tempfile::TempDir;

use super::*;
use crate::domain::samples::key;
use crate::domain::{Snapshot, fixtures};
use crate::protocol::PROTOCOL;
use crate::ui::app::App;
use crate::ui::client;
use crate::ui::inbox::{Receiver, channel};
use crate::ui::keymap::KeyMap;
use crate::ui::terminal::handle;

const PAGE: &str = "https://shop.example/browse/PAY-1";

/// A program that notes what it should open and ends like this.
fn opener(folder: &TempDir, status: u8) -> PathBuf {
    let program = folder.path().join("opener");
    let seen = folder.path().join("seen");
    let script = format!(
        "#!/bin/sh\nprintf '%s,' \"$#\" \"$1\" > '{}'\nexit {status}\n",
        seen.display()
    );
    fs::write(&program, script).expect("write");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("should run");
    program
}

/// The app with a story open, and a link that opens pages with this program.
fn open_story(program: PathBuf) -> (App, Link, Receiver) {
    let (sender, inputs) = channel();
    let (orders, _) = unbounded_channel();
    let (_, ended) = mpsc::channel();
    let link = Link {
        orders,
        inputs: sender,
        ended,
        browser: Browser::with(program),
    };
    let mut app = App::new(KeyMap::default()).with_site(Some("shop.example".into()));
    app.on_message(ToUi::Welcome {
        protocol: PROTOCOL,
        version: env!("CARGO_PKG_VERSION").into(),
        busy: 0,
    });
    app.on_message(ToUi::Snapshot(Box::new(Snapshot {
        demo: false,
        stories: crate::domain::samples::stories(),
        synced_at: Some(Timestamp::UNIX_EPOCH),
        ..fixtures::snapshot()
    })));
    for code in [':', 'b', 'a', 'c', 'k', 'l', 'o', 'g'] {
        press(&mut app, KeyCode::Char(code));
    }
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Enter);
    (app, link, inputs)
}

fn press(app: &mut App, code: KeyCode) -> Vec<Effect> {
    screen(app);
    let event = Input::Terminal(Event::Key(KeyEvent::from(code)), Timestamp::now());
    handle(app, event).expect("should work")
}

fn screen(app: &App) -> String {
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test terminal");
    let frame = terminal.draw(|frame| app.draw(frame, Timestamp::UNIX_EPOCH));
    let cells = frame.expect("draw").buffer.content.iter();
    cells.map(Cell::symbol).collect()
}

#[test]
fn an_opener_that_fails_leads_to_a_message_with_the_address() {
    let folder = tempfile::tempdir().expect("temp dir");
    let (mut app, link, inputs) = open_story(opener(&folder, 1));
    assert!(screen(&app).contains(&key().0), "{}", screen(&app));

    for effect in press(&mut app, KeyCode::Char('o')) {
        link.on_effect(effect);
    }

    let input = inputs.recv_timeout(Duration::from_secs(10));
    let input = input.expect("the link should say that it failed");
    handle(&mut app, input).expect("should work");
    for text in ["No browser could be started", PAGE] {
        assert!(screen(&app).contains(text), "{}", screen(&app));
    }
    let seen = fs::read_to_string(folder.path().join("seen")).expect("it ran");
    assert_eq!(seen, format!("1,{PAGE},"), "one argument, and no shell");
}

#[test]
fn an_opener_that_works_is_nothing_to_talk_about() {
    let folder = tempfile::tempdir().expect("temp dir");
    let (mut app, link, inputs) = open_story(opener(&folder, 0));

    for effect in press(&mut app, KeyCode::Char('o')) {
        link.on_effect(effect);
    }
    // Then only the thread can still say something.
    drop(link);

    let limit = Duration::from_secs(10);
    let end = inputs.recv_timeout(limit).expect_err("nothing to say");
    assert_eq!(end, mpsc::RecvTimeoutError::Disconnected);
    assert!(folder.path().join("seen").exists());
}

/// Agents may go on by themselves then, which the user has to hear.
#[test]
fn an_engine_that_was_started_here_is_reported_as_started() {
    for runs_already in [false, true] {
        let folder = tempfile::tempdir().expect("temp dir");
        let paths = client::tests::paths(&folder);
        let started = folder.path().join("started");
        let program = folder.path().join("program");
        let script = format!("#!/bin/sh\n: > '{}'\n", started.display());
        fs::write(&program, script).expect("write");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("should run");
        if runs_already {
            fs::write(&started, "").expect("write");
        }
        let (is_ready, ready) = mpsc::channel();
        let (end, ended) = tokio::sync::oneshot::channel::<()>();
        let of_engine = paths.clone();
        let engine = thread::spawn(move || {
            let runtime = Builder::new_current_thread().enable_all().build();
            runtime.expect("runtime").block_on(async {
                is_ready.send(()).expect("send");
                while !started.exists() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let (listener, lock) = client::tests::listen(&of_engine);
                is_ready.send(()).expect("send");
                let welcome = client::tests::framed(&client::tests::welcome()).await;
                let stream = client::tests::answer(&listener, &welcome).await;
                let _ = ended.await;
                drop((stream, lock));
            });
        });
        ready.recv().expect("runs");
        if runs_already {
            ready.recv().expect("listens");
        }

        let (sender, inputs) = channel();
        let find = Box::new(move || Ok(program.clone()));
        let link = Link::open_with(find, &paths, false, sender, || ()).expect("should open");

        let first = inputs.recv_timeout(Duration::from_secs(10));
        let is_told = matches!(first, Ok(Input::StartedEngine));
        assert_eq!(is_told, !runs_already);
        end.send(()).expect("send");
        link.close();
        engine.join().expect("engine");
    }
}

#[test]
fn why_a_restart_failed_fits_into_a_line() {
    let log = || "The end of its log in /logs:\nmany\nlines".to_string();
    let told = |error| not_restarted(&LinkError::Client(error));

    let failed = told(ClientError::DidNotStart(log()));
    assert!(matches!(failed, Input::NotRestarted(why) if why == SEE_WHY));
    let late = told(ClientError::StillStarting(log()));
    assert!(matches!(late, Input::LateEngine));
    let other = "The engine does not answer. Try again in a moment.";
    assert!(matches!(told(ClientError::NoAnswer), Input::NotRestarted(why) if why == other));
}
