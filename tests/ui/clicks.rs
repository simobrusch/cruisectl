//! Clicking on what the frame around the screens offers.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
use cruisectl::domain::{Action, JiraAccount, Snapshot};
use cruisectl::protocol::{ActionOutcome, ToEngine, ToUi};
use cruisectl::ui::app::Effect;

use super::detail_support::{detail, hints, show, story};
use super::lists::{cursor_row, open, with_log};
use super::support::*;

pub const SIZES: [(u16, u16); 2] = [(80, 24), (160, 45)];

/// What the header offers, such as `L Card right`. A `…` stands for more.
pub fn offers(ui: &Ui) -> Vec<String> {
    let parts = hints(ui);
    let parts = parts.split("   ").map(str::trim);
    let parts = parts.filter(|part| !part.is_empty() && *part != "…");
    parts.map(String::from).collect()
}

/// Presses the keys at the start of an offer.
pub fn press(ui: &mut Ui, offer: &str) -> Vec<Effect> {
    let (keys, rest) = offer.split_once(' ').expect("a key and a text");
    let event = |code| KeyEvent::from(code);
    let events = match keys {
        "Enter" => vec![event(ENTER)],
        "Esc" => vec![event(ESC)],
        "Tab" => vec![event(TAB)],
        "Ctrl+w" => {
            let ctrl_w = KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL);
            let side = rest.chars().next().expect("a second key");
            vec![ctrl_w, event(KeyCode::Char(side))]
        }
        "@name" => vec![event(KeyCode::Char('@'))],
        _ => {
            let keys = keys.chars();
            keys.map(|c| event(KeyCode::Char(c))).collect()
        }
    };
    let later = now() + std::time::Duration::from_secs(1);
    let press = |event| {
        ui.buffer();
        ui.app.on_key(event, later)
    };
    events.into_iter().flat_map(press).collect()
}

/// Compares every offer with its key.
fn check(name: &str, make: impl Fn() -> Ui, size: (u16, u16)) {
    let new = || {
        let mut ui = make();
        ui.size = size;
        ui
    };
    let offers = offers(&new());
    assert!(offers.len() > 1, "{name}: {offers:?}");
    for offer in offers {
        let (mut clicked, mut pressed) = (new(), new());
        let before = clicked.text();

        let effects = clicked.click(&offer);

        assert_eq!(effects, press(&mut pressed, &offer), "{name}: {offer}");
        assert_eq!(clicked.text(), pressed.text(), "{name}: {offer}");
        let is_same = effects.is_empty() && clicked.text() == before;
        assert!(!is_same, "{name}: {offer} does nothing");
    }
}

#[test]
fn every_action_in_the_header_can_be_clicked() {
    for size in SIZES {
        for command in [
            ":work",
            ":board",
            ":backlog",
            ":pipelines",
            ":agents",
            ":log",
        ] {
            // The second item, so that all directions are possible.
            let make = || {
                let mut ui = open(command, with_log(snapshot()));
                ui.keys("j");
                ui
            };
            check(command, make, size);
            let filtered = || {
                let mut ui = open(command, with_log(snapshot()));
                ui.command("/a");
                ui
            };
            check(&format!("{command} with a filter"), filtered, size);
            let typing = || {
                let mut ui = open(command, with_log(snapshot()));
                ui.keys("/a");
                ui
            };
            check(&format!("{command} with the prompt"), typing, size);
        }
        for tab in ["1", "2", "3", "4", "5", "6"] {
            let make = || {
                let mut ui = detail(snapshot(), story(142));
                ui.keys(tab);
                ui
            };
            check(&format!("tab {tab}"), make, size);
        }
        let typing = || {
            let mut ui = Ui::demo();
            ui.keys(":bo");
            ui
        };
        check("the prompt", typing, size);
        let stopped = || {
            let mut ui = Ui::demo();
            ui.app.on_disconnect();
            ui
        };
        check("without an engine", stopped, size);
    }
}

/// The help scrolls only in a small window.
#[test]
fn the_keys_of_the_help_can_be_clicked() {
    let make = || {
        let mut ui = Ui::demo();
        ui.keys("?j");
        ui
    };
    check("the help", make, (80, 24));
}

#[test]
fn the_names_of_the_screens_open_them() {
    for size in SIZES {
        let mut ui = Ui::demo();
        ui.size = size;
        for (name, command) in [
            ("Board", ":board"),
            ("Agents", ":agents"),
            ("My work", ":work"),
        ] {
            ui.click(name);
            let mut other = Ui::demo();
            other.size = size;
            other.command(command);
            assert_eq!(ui.text(), other.text(), "{name}");
        }
        // Also over the detail view and the help, and while something is typed.
        ui.key(ENTER);
        ui.click("Backlog");
        assert!(ui.shows("Sprint 42  active"), "{}", ui.text());
        ui.keys("?");
        ui.click("My work");
        assert!(ui.shows("Needs you"), "{}", ui.text());
        ui.keys(":boa");
        ui.click("Backlog");
        assert!(ui.shows("Sprint 42  active"), "{}", ui.text());
        assert_eq!(ui.bottom().trim(), "");
    }
}

pub fn without(name: &str) -> Snapshot {
    let mut data = snapshot();
    data.stories.retain(|story| story.key.0 != name);
    data
}

/// The new data has something else where the pointer is.
#[test]
fn a_click_on_an_old_frame_does_nothing() {
    let mut ui = open(":backlog", snapshot());
    ui.size = (80, 45);
    let before = cursor_row(&ui);
    let [target, below] = ["PAY-151", "PAY-148"].map(|name| ui.place_of(name));
    assert_eq!(target.1 + 1, below.1, "one below the other\n{}", ui.text());

    show(&mut ui, without("PAY-151"));
    assert_eq!(ui.blind_mouse(LEFT, target, 1000), []);

    assert_eq!(ui.place_of("PAY-148"), target, "it moved up");
    assert_eq!(cursor_row(&ui), before);

    // Now the user has seen it there.
    ui.mouse(LEFT, target);
    assert!(cursor_row(&ui).contains("PAY-148"), "{}", ui.text());
}

#[test]
fn a_click_finds_what_was_meant_in_newer_data() {
    let mut ui = open(":backlog", snapshot());
    ui.size = (80, 45);
    let target = ui.place_of("PAY-151");

    show(&mut ui, without("PAY-158"));
    ui.blind_mouse(LEFT, target, 1000);

    assert!(cursor_row(&ui).contains("PAY-151"), "{}", ui.text());
}

/// The card is another one, or it is in another column now.
#[test]
fn an_action_for_an_old_card_does_nothing() {
    let start = || {
        let mut ui = open(":board", snapshot());
        ui.size = (160, 45);
        ui
    };
    let current = {
        let mut ui = start();
        let effects = ui.click("L Card right");
        let [Effect::Send(ToEngine::Act { action, .. })] = &effects[..] else {
            panic!("a move, not {effects:?}")
        };
        let Action::MoveStory { key, .. } = action else {
            panic!("a move, not {action:?}")
        };
        key.clone()
    };
    let moved = {
        let mut data = snapshot();
        let mut stories = data.stories.iter_mut();
        let story = stories.find(|story| story.key == current);
        story.expect("a story").status = status("In progress");
        data
    };
    for newer in [without(&current.0), moved] {
        let mut ui = start();
        let place = ui.place_of("L Card right");
        show(&mut ui, newer);

        assert_eq!(ui.blind_mouse(LEFT, place, 1000), []);

        assert_eq!(ui.mouse(LEFT, ui.place_of("L Card right")).len(), 1);
    }
}

/// The same key is another story there.
#[test]
fn a_click_never_reaches_another_account() {
    let owned = |site: &str| {
        let mut data = real_snapshot();
        data.account = Some(JiraAccount {
            site: site.into(),
            email: "alex@shop.example".into(),
            board: 7,
        });
        data
    };
    let mut ui = open(":backlog", owned("one.example"));
    let (before, place) = (cursor_row(&ui), ui.place_of("PAY-139"));

    show(&mut ui, owned("two.example"));
    ui.blind_mouse(LEFT, place, 1000);

    assert_eq!(cursor_row(&ui), before);
}

#[test]
fn a_message_that_offers_an_action_can_be_clicked() {
    let mut ui = Ui::demo();
    ui.app.on_disconnect();
    assert!(ui.bottom().contains("Press r to restart it."));
    assert_eq!(ui.click("The engine stopped"), [Effect::RestartEngine]);

    // The engine is there again, so the old message means nothing.
    let mut ui = Ui::demo();
    ui.app.on_disconnect();
    let place = ui.place_of("The engine stopped");
    ui.app.on_message(same_version());
    assert_eq!(ui.blind_mouse(LEFT, place, 1000), []);

    let mut ui = Ui::demo();
    ui.command(":nonsense");
    ui.click("Press ? for help");
    assert!(ui.shows("Commands"), "{}", ui.text());

    let mut ui = Ui::demo();
    ui.keys("q");
    assert_eq!(ui.click("Type :q to quit"), [Effect::Quit]);

    let mut ui = open(":pipelines", snapshot());
    ui.keys("l");
    ui.click("Use Ctrl+w l");
    assert!(ui.shows("Ctrl+w h"), "{}", ui.text());
}

#[test]
fn a_click_ends_a_message_as_a_key_does() {
    let mut ui = Ui::demo();
    ui.app.on_message(ToUi::Outcome {
        id: 1,
        outcome: ActionOutcome::Failed("no".into()),
    });
    ui.command(":nonsense");
    assert!(ui.shows("Unknown command"));

    ui.mouse(LEFT, (70, 20));

    assert_eq!(ui.bottom().trim(), "");
}

#[test]
fn a_click_puts_the_cursor_into_the_text() {
    let mut ui = Ui::demo();
    ui.keys("/a日本c");
    // On the second half of the second wide character.
    ui.mouse(LEFT, (1 + 1 + 1 + 2 + 1, 23));
    ui.keys("x");
    assert!(ui.bottom().starts_with(" /a日 x本"), "{:?}", ui.bottom());
    // Behind the end.
    ui.mouse(LEFT, (40, 23));
    ui.keys("y");
    assert!(ui.places_of("/a日x本cy").len() == 1, "{}", ui.text());

    // The text is another one now.
    let place = ui.place_of("a日");
    ui.blind_key(BACKSPACE);
    ui.blind_mouse(LEFT, place, 9000);
    ui.keys("z");
    assert_eq!(ui.places_of("/a日x本cz").len(), 1, "{}", ui.text());
}

#[test]
fn a_command_beside_the_prompt_can_be_clicked() {
    let mut ui = Ui::demo();
    ui.keys(":b");
    ui.click("board");
    assert!(ui.bottom().starts_with(" :board"), "{}", ui.bottom());
    assert!(ui.shows("To do  "), "it only fills it in");
}

#[test]
fn a_click_keeps_a_filter_that_is_typed() {
    let mut ui = open(":backlog", snapshot());
    ui.keys("/PAY-1");
    ui.click("PAY-151");
    assert!(cursor_row(&ui).contains("PAY-151"), "{}", ui.text());
    assert!(ui.shows("Filter: PAY-1"), "{}", ui.text());
    assert_eq!(ui.bottom().trim(), "", "the prompt is closed");
}

/// They cost no work, and never select anything.
#[test]
fn moving_dragging_and_letting_go_do_nothing() {
    let mut ui = open(":backlog", snapshot());
    let (before, place) = (ui.text(), ui.place_of("PAY-151"));
    for kind in [
        MouseEventKind::Moved,
        MouseEventKind::Drag(MouseButton::Left),
        MouseEventKind::Up(MouseButton::Left),
        MouseEventKind::Down(MouseButton::Middle),
        MouseEventKind::ScrollLeft,
    ] {
        assert_eq!(ui.mouse(kind, place), []);
        assert_eq!(ui.text(), before, "{kind:?}");
    }
}

#[test]
fn nothing_can_be_clicked_in_a_window_without_room() {
    let mut ui = Ui::demo();
    let place = ui.place_of("Board");
    ui.size = (79, 24);
    ui.buffer();
    ui.blind_mouse(LEFT, place, 1000);
    ui.size = (80, 24);
    assert!(ui.shows("Needs you"), "{}", ui.text());
}

/// The keys and the text of an offer.
pub fn split(offer: &str) -> (&str, &str) {
    let at = if offer.starts_with("Ctrl+w ") {
        8
    } else {
        offer.find(' ').expect("a gap")
    };
    (&offer[..at], offer[at..].trim())
}
